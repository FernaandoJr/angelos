#[cfg(test)]
use super::delivery::QueueTicket;
use super::{
    delivery::{queue_directory, queue_head},
    profile_usage::account_identity,
    *,
};

impl LiveSession {
    pub(super) fn verify_resume(rpc: &mut Rpc<'_>, thread: &str, cwd: &Path) -> io::Result<()> {
        let response = rpc.call(
            "thread/resume",
            json!({
                "threadId": thread,
                "cwd": crate::platform::terminal_directory(cwd),
            }),
        )?;
        if response["thread"]["id"].as_str() != Some(thread)
            || !thread_in_checkout(&response["thread"], cwd)
        {
            return Err(crate::i18n::io_message(
                io::ErrorKind::InvalidData,
                "conversationFolderChanged",
            ));
        }
        Ok(())
    }

    fn idle_binding(&self) -> io::Result<Option<fs::File>> {
        let binding = self.endpoint.binding_lock()?;
        let busy = self
            .relay_state
            .quota_fallback
            .turn_pending
            .load(Ordering::Acquire)
            || self.turn_status() == TurnStatus::Working
            || has_delegation(&self.endpoint)?;
        Ok((!busy).then_some(binding))
    }

    fn stop_forwarding(&self) -> io::Result<()> {
        self.endpoint.clear_binding()?;
        if let Some((stopped, _)) = &self.relay {
            stopped.store(true, Ordering::Release);
        }
        Ok(())
    }

    pub(crate) fn account_fallback_stopped(&self) -> bool {
        self.relay
            .as_ref()
            .is_some_and(|(stopped, _)| stopped.load(Ordering::Acquire))
    }

    pub(crate) fn stop_for_sign_in(&mut self) -> io::Result<bool> {
        let Some(_binding) = self.idle_binding()? else {
            return Ok(false);
        };
        if let Some(thread) = read_thread_id(&self.endpoint.active_thread_path())? {
            let mut rpc = Rpc::connect(&self.endpoint)?;
            if thread_is_active(&mut rpc, &thread)? {
                return Ok(false);
            }
        }
        self.stop_forwarding()?;
        Ok(true)
    }

    pub(crate) fn confirm_account_fallback(&self, email: &str) -> io::Result<()> {
        let thread = self
            .resume_thread
            .as_deref()
            .ok_or(io::ErrorKind::InvalidData)?;
        let cwd = self.cwd.as_deref().ok_or(io::ErrorKind::InvalidData)?;
        let home = self
            .registration
            .parent()
            .ok_or(io::ErrorKind::InvalidData)?;
        let checkpoint = checkpoint_path(home, self.endpoint.workspace_session);
        if read_thread_id(&checkpoint)?.is_some_and(|saved| saved != thread) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let mut rpc = Rpc::connect(&self.endpoint)?;
        if !account_identity(&mut rpc)?
            .is_some_and(|identity| identity.email.eq_ignore_ascii_case(email))
        {
            return Err(fallback_unavailable());
        }
        Self::verify_resume(&mut rpc, thread, cwd)?;
        accounts::write_atomic(&checkpoint, thread.as_bytes())
    }

    pub(crate) fn prepare_account_fallback(
        &mut self,
        destination: &Path,
        failure: &QuotaFailure,
        policy: Option<&crate::account_rotation::Policy>,
    ) -> io::Result<String> {
        let source = self
            .registration
            .parent()
            .ok_or_else(fallback_unavailable)?;
        let (destination_identity, snapshot) =
            with_profile_server(destination, Duration::from_secs(8), |rpc| {
                let identity = account_identity(rpc)?.ok_or_else(fallback_unavailable)?;
                let snapshot = rpc.call("account/rateLimits/read", Value::Null)?;
                Ok((identity, snapshot))
            })?;
        if !codex::reserve_meets_policy(&snapshot, crate::usage::now(), policy)? {
            return Err(fallback_unavailable());
        }

        // The MCP client may still be collecting the failed turn while the
        // visible relay has already reported the quota failure.
        let deadline = Instant::now() + Duration::from_secs(2);
        let binding = loop {
            if self.relay_state.completed_turn.load(Ordering::Acquire) != failure.completed_turn
                || self.turn_status() == TurnStatus::Working
            {
                return Err(fallback_unavailable());
            }
            if let Some(binding) = self.idle_binding()? {
                break binding;
            }
            if Instant::now() >= deadline {
                return Err(fallback_unavailable());
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let thread = failure.thread.as_str();
        if self.endpoint.active_thread()? != thread
            || self.relay_state.completed_turn.load(Ordering::Acquire) != failure.completed_turn
        {
            return Err(fallback_unavailable());
        }
        let mut rpc = Rpc::connect(&self.endpoint)?;
        let source_identity = account_identity(&mut rpc)?.ok_or_else(fallback_unavailable)?;
        if source_identity
            .email
            .eq_ignore_ascii_case(&destination_identity.email)
        {
            return Err(fallback_unavailable());
        }
        let result = rpc.call(
            "thread/read",
            json!({"threadId": thread, "includeTurns": false}),
        )?;
        let record = &result["thread"];
        if record["id"].as_str() != Some(thread)
            || !matches!(
                record["status"]["type"].as_str(),
                Some("idle" | "systemError")
            )
            || !self
                .cwd
                .as_deref()
                .is_some_and(|cwd| thread_in_checkout(record, cwd))
        {
            return Err(fallback_unavailable());
        }
        let path = record["path"]
            .as_str()
            .map(Path::new)
            .ok_or_else(fallback_unavailable)?;
        let expected_suffix = format!("-{thread}.jsonl");
        if !path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(&expected_suffix))
        {
            return Err(fallback_unavailable());
        }
        // Fence both the terminal relay and captured MCP destinations before stopping the writer.
        self.stop_forwarding()?;
        self.server.kill()?;
        self.server.wait()?;
        drop(binding);
        copy_account_rollout(source, destination, path)?;
        Ok(destination_identity.email)
    }
}

fn has_delegation(endpoint: &Endpoint) -> io::Result<bool> {
    match queue_head(&queue_directory(endpoint)) {
        Ok(head) => Ok(head.is_some()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[test]
fn handoff_waits_while_a_delegation_owns_its_queue_ticket() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let endpoint = Endpoint {
        address: String::new(),
        token_file: home.path().join("token"),
        tracked: true,
        checkout: None,
        workspace_session: None,
    };
    let directory = queue_directory(&endpoint);
    assert!(!has_delegation(&endpoint)?);
    fs::create_dir(&directory)?;
    let ticket = QueueTicket(directory.join("delegation"));
    fs::File::create(&ticket.0)?;
    assert!(has_delegation(&endpoint)?);
    drop(ticket);
    assert!(!has_delegation(&endpoint)?);
    Ok(())
}

fn fallback_unavailable() -> io::Error {
    crate::i18n::io_message(io::ErrorKind::Other, "projectChatFallbackUnavailable")
}

pub(super) fn is_quota_failure(turn: &Value) -> bool {
    turn["status"] == "failed" && turn["error"]["codexErrorInfo"] == "usageLimitExceeded"
}

#[test]
fn account_fallback_requires_a_confirmed_quota_failure() {
    assert!(is_quota_failure(
        &json!({"status": "failed", "error": {"codexErrorInfo": "usageLimitExceeded"}})
    ));
    assert!(!is_quota_failure(
        &json!({"status": "failed", "error": {"message": "usage limit exceeded"}})
    ));
    assert!(!is_quota_failure(
        &json!({"status": "failed", "error": {"codexErrorInfo": "unauthorized"}})
    ));
    assert!(!is_quota_failure(
        &json!({"status": "interrupted", "error": {"codexErrorInfo": "usageLimitExceeded"}})
    ));
}

#[test]
fn account_fallback_copies_one_rollout_and_refuses_to_overwrite_history() -> io::Result<()> {
    let homes = tempfile::tempdir()?;
    let source = homes.path().join("source");
    let destination = homes.path().join("destination");
    let relative = Path::new("sessions/2026/12/17/rollout.jsonl");
    let rollout = source.join(relative);
    fs::create_dir_all(rollout.parent().unwrap())?;
    fs::create_dir(&destination)?;
    fs::write(&rollout, "original")?;
    copy_account_rollout(&source, &destination, &rollout)?;
    copy_account_rollout(&source, &destination, &rollout)?;
    let copied = destination.join(relative);
    assert_eq!(fs::read_to_string(&copied)?, "original");
    fs::write(&copied, "changed!")?;
    assert_eq!(
        copy_account_rollout(&source, &destination, &rollout)
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read_to_string(copied)?, "changed!");
    assert_eq!(fs::read_to_string(rollout)?, "original");
    Ok(())
}

fn copy_account_rollout(source: &Path, destination: &Path, rollout: &Path) -> io::Result<()> {
    let sessions = source.join("sessions").canonicalize()?;
    let rollout = rollout.canonicalize()?;
    let relative = rollout.strip_prefix(sessions).map_err(io::Error::other)?;
    let root = destination.canonicalize()?;
    let target = root.join("sessions").join(relative);
    let parent = target.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut directory = root.clone();
    for part in parent
        .strip_prefix(&root)
        .map_err(io::Error::other)?
        .components()
    {
        directory.push(part);
        crate::platform::create_data_dir(&directory)?;
        if directory.canonicalize()? != directory {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    match fs::symlink_metadata(&target) {
        Ok(metadata) => return verify_existing_rollout(&rollout, &target, metadata),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut source = fs::File::open(rollout)?;
    let mut copy = tempfile::NamedTempFile::new_in(parent)?;
    io::copy(&mut source, copy.as_file_mut())?;
    copy.as_file().sync_all()?;
    if let Err(error) = copy.persist_noclobber(&target) {
        if error.error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error.error);
        }
        verify_existing_rollout(error.file.path(), &target, fs::symlink_metadata(&target)?)?;
    }
    Ok(())
}

fn verify_existing_rollout(source: &Path, target: &Path, metadata: fs::Metadata) -> io::Result<()> {
    use sha2::{Digest, Sha256};

    let hash = |path: &Path| -> io::Result<_> {
        let mut digest = Sha256::new();
        io::copy(&mut fs::File::open(path)?, &mut digest)?;
        Ok(digest.finalize())
    };
    if metadata.is_file()
        && metadata.len() == source.metadata()?.len()
        && hash(source)? == hash(target)?
    {
        Ok(())
    } else {
        Err(io::ErrorKind::AlreadyExists.into())
    }
}

fn browser_login_url(result: &Value) -> Option<&str> {
    let url = result["authUrl"].as_str()?;
    let uri = url.parse::<tungstenite::http::Uri>().ok()?;
    (result["type"] == "chatgpt"
        && uri.scheme_str() == Some("https")
        && uri
            .authority()
            .is_some_and(|authority| authority.as_str() == "auth.openai.com")
        && uri.path() == "/oauth/authorize")
        .then_some(url)
}

pub(crate) fn browser_sign_in(
    home: &Path,
    cancelled: &AtomicBool,
    open_browser: impl FnOnce(String) -> io::Result<()> + Send + 'static,
) -> io::Result<crate::usage::AccountIdentity> {
    let incomplete = || crate::i18n::io_message(io::ErrorKind::Other, "signInIncomplete");
    with_cancellable_profile_server(
        home,
        Duration::from_secs(180),
        Some(cancelled),
        move |rpc| {
            let result = rpc
                .call("account/login/start", json!({"type":"chatgpt"}))
                .map_err(|_| incomplete())?;
            let id = result["loginId"].as_str().ok_or_else(incomplete)?;
            let url = browser_login_url(&result).ok_or_else(incomplete)?;
            open_browser(url.to_owned())?;
            loop {
                let packet = rpc.read()?;
                if packet["method"] == "account/login/completed"
                    && packet["params"]["loginId"] == id
                {
                    if packet["params"]["success"] != true {
                        return Err(incomplete());
                    }
                    return account_identity(rpc)?.ok_or_else(|| {
                        crate::i18n::io_message(
                            io::ErrorKind::InvalidData,
                            "codexSignInIdentityMissing",
                        )
                    });
                }
            }
        },
    )
}

#[test]
fn browser_login_only_opens_the_codex_authorization_endpoint() {
    for (url, accepted) in [
        (
            "https://auth.openai.com/oauth/authorize?state=fixture",
            true,
        ),
        (
            "https://auth.openai.com.evil.invalid/oauth/authorize",
            false,
        ),
        (
            "https://auth.openai.com@evil.invalid/oauth/authorize",
            false,
        ),
        ("http://auth.openai.com/oauth/authorize", false),
        ("https://auth.openai.com/other", false),
    ] {
        assert_eq!(
            browser_login_url(&json!({"type":"chatgpt","authUrl":url})).is_some(),
            accepted
        );
    }
}

#[test]
#[ignore = "requires the native Codex CLI on PATH"]
fn native_browser_sign_in_returns_a_url_and_can_be_cancelled() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let cancelled = AtomicBool::new(false);
    let (browser, urls) = std::sync::mpsc::channel();
    std::thread::scope(|scope| -> io::Result<()> {
        let login = scope.spawn(|| {
            browser_sign_in(home.path(), &cancelled, move |url| {
                browser
                    .send(url)
                    .map_err(|_| io::ErrorKind::Interrupted.into())
            })
        });
        let url = urls.recv_timeout(Duration::from_secs(15));
        cancelled.store(true, Ordering::Release);
        let result = login.join().expect("Codex login worker");
        assert!(url.is_ok(), "Codex did not provide a browser URL");
        assert_eq!(
            result.err().map(|error| error.kind()),
            Some(io::ErrorKind::Interrupted)
        );
        assert!(!home.path().join("auth.json").exists());
        Ok(())
    })
}

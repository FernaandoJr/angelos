#[cfg(test)]
use super::delivery::QueueTicket;
use super::{
    delivery::{queue_directory, queue_head},
    profile_usage::account_identity,
    *,
};

const ACCOUNT_CONTINUATION: &str = "Continue where you left off. Retry with the same models you were using, including for subagents.";

pub(crate) struct AccountHandoff {
    pub(crate) identity: String,
    pub(crate) unfinished: bool,
}

pub(crate) struct AccountContinuation {
    endpoint: Endpoint,
    state: Arc<RelayState>,
    stopped: Arc<AtomicBool>,
    thread: String,
}

impl AccountContinuation {
    fn still_expected(&self) -> io::Result<bool> {
        Ok(!self.stopped.load(Ordering::Acquire)
            && self.state.completed_turn.load(Ordering::Acquire) == 0
            && !session_busy(&self.endpoint, &self.state)?)
    }

    pub(crate) fn submit(
        self,
        project: Uuid,
        chat: Uuid,
        worktree: Option<Uuid>,
        account: crate::accounts::AccountId,
    ) -> io::Result<Option<String>> {
        if self.endpoint.workspace_session != Some(chat) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if self.stopped.load(Ordering::Acquire) {
                return Ok(None);
            }
            match read_thread_id(&self.endpoint.active_thread_path())? {
                Some(thread) if thread == self.thread => break,
                Some(_) => return Ok(None),
                None if Instant::now() >= deadline => return Err(io::ErrorKind::TimedOut.into()),
                None => std::thread::sleep(Duration::from_millis(75)),
            }
        }

        let checkout = self
            .endpoint
            .checkout
            .as_ref()
            .ok_or_else(fallback_unavailable)?;
        let route = crate::delegations::ProjectRoute {
            data: crate::platform::data_dir()?,
            project,
            chat,
            account,
            worktree,
            checkout: checkout.clone(),
            thread: self.thread.clone(),
            branch: None,
        };
        let mut rpc = Rpc::connect_until(&self.endpoint, Instant::now() + Duration::from_secs(4))?;
        let _binding = self.endpoint.binding_lock()?;
        if !self.still_expected()? || self.endpoint.active_thread()? != self.thread {
            return Ok(None);
        }
        if !continuation_thread_ready(&mut rpc, &self.thread, &checkout.root)? {
            return Ok(None);
        }
        rpc.deadline = Instant::now() + Duration::from_secs(2);
        let before = recent_continuations(&mut rpc, &self.thread).ok();
        if !self.still_expected()? {
            return Ok(None);
        }
        route.verify()?;
        rpc.deadline = Instant::now() + Duration::from_secs(4);
        match submit_continuation_request(&mut rpc, &self.thread) {
            Ok(turn) => Ok(Some(turn)),
            Err(error)
                if error
                    .get_ref()
                    .is_some_and(|cause| cause.is::<super::protocol::RpcRejection>()) =>
            {
                diagnostics::event(
                    "codex.account_handoff.submission",
                    json!({"thread": self.thread, "outcome": "rejected"}),
                );
                Err(io::Error::new(
                    error.kind(),
                    "Codex rejected the continuation submission",
                ))
            }
            Err(error) => {
                // A lost reply is not permission to submit another turn.
                if let Some(before) = before
                    && !self.stopped.load(Ordering::Acquire)
                    && route.verify().is_ok()
                    && let Ok(mut probe) =
                        Rpc::connect_until(&self.endpoint, Instant::now() + Duration::from_secs(3))
                    && let Ok(after) = recent_continuations(&mut probe, &self.thread)
                    && let Some(turn) = newly_accepted_continuation(&before, after)
                {
                    diagnostics::event(
                        "codex.account_handoff.submission",
                        json!({"thread": self.thread, "turn": turn, "outcome": "reconciled"}),
                    );
                    return Ok(Some(turn));
                }
                diagnostics::event(
                    "codex.account_handoff.submission",
                    json!({"thread": self.thread, "outcome": "unconfirmed"}),
                );
                Err(io::Error::new(
                    error.kind(),
                    "Could not confirm the continuation submission",
                ))
            }
        }
    }
}

fn submit_continuation_request(rpc: &mut Rpc<'_>, thread: &str) -> io::Result<String> {
    let result = rpc.call(
        "turn/start",
        json!({
            "threadId": thread,
            "input": [{"type":"text", "text":ACCOUNT_CONTINUATION, "text_elements":[]}]
        }),
    )?;
    result["turn"]["id"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| io::ErrorKind::InvalidData.into())
}

#[test]
fn a_missing_acknowledgement_sends_one_request_and_a_rejection_stays_distinct() -> io::Result<()> {
    let init = json!({"id":1,"result":{}}).to_string();
    let rejection = json!({"id":2,"error":{"code":-32602,"message":"fixture rejected"}});
    for (wire, rejected) in [
        (format!("{init}\n"), false),
        (format!("{init}\n{rejection}\n"), true),
    ] {
        let mut sent = Vec::new();
        {
            let mut rpc = Rpc::over_stdio(
                &mut sent,
                std::io::Cursor::new(wire.into_bytes()),
                Instant::now() + Duration::from_secs(2),
            )?;
            let error = submit_continuation_request(&mut rpc, "expected").unwrap_err();
            assert_eq!(
                error
                    .get_ref()
                    .is_some_and(|cause| cause.is::<super::protocol::RpcRejection>()),
                rejected
            );
            if !rejected {
                assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
            }
        }
        let turns: Vec<Value> = std::str::from_utf8(&sent)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|request| request["method"] == "turn/start")
            .collect();
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0]["params"]["threadId"], "expected");
        assert_eq!(turns[0]["params"]["input"][0]["text"], ACCOUNT_CONTINUATION);
    }
    Ok(())
}

#[test]
fn a_new_user_turn_or_closed_destination_supersedes_continuation() -> io::Result<()> {
    let chat = Uuid::new_v4();
    let fixture = tempfile::tempdir()?;
    let continuation = AccountContinuation {
        endpoint: Endpoint {
            address: String::new(),
            token_file: fixture.path().join("no-session-token"),
            tracked: true,
            checkout: None,
            workspace_session: Some(chat),
        },
        state: Arc::new(RelayState::default()),
        stopped: Arc::new(AtomicBool::new(false)),
        thread: "expected".into(),
    };
    assert!(continuation.still_expected()?);
    continuation
        .state
        .quota_fallback
        .turn_pending
        .store(true, Ordering::Release);
    assert!(!continuation.still_expected()?);
    continuation
        .state
        .quota_fallback
        .turn_pending
        .store(false, Ordering::Release);
    continuation
        .state
        .completed_turn
        .store(1, Ordering::Release);
    assert!(!continuation.still_expected()?);
    continuation.stopped.store(true, Ordering::Release);
    assert_eq!(
        continuation.submit(Uuid::new_v4(), chat, None, "reserve".into())?,
        None
    );
    Ok(())
}

fn recent_continuations(rpc: &mut Rpc<'_>, thread: &str) -> io::Result<Vec<String>> {
    let page = rpc.call(
        "thread/turns/list",
        json!({"threadId": thread, "limit": 8, "itemsView": "full"}),
    )?;
    let turns = page["data"].as_array().ok_or(io::ErrorKind::InvalidData)?;
    Ok(turns
        .iter()
        .filter(|turn| {
            turn["items"].as_array().into_iter().flatten().any(|item| {
                item["type"] == "userMessage"
                    && item["content"].as_array().is_some_and(|content| {
                        content.len() == 1
                            && content[0]["type"] == "text"
                            && content[0]["text"] == ACCOUNT_CONTINUATION
                    })
            })
        })
        .filter_map(|turn| turn["id"].as_str().map(str::to_owned))
        .collect())
}

fn newly_accepted_continuation(before: &[String], after: Vec<String>) -> Option<String> {
    let mut new = after.into_iter().filter(|turn| !before.contains(turn));
    let accepted = new.next()?;
    new.next().is_none().then_some(accepted)
}

#[test]
fn ambiguous_continuation_requires_a_single_new_turn() {
    let before = ["old".to_owned()];
    assert_eq!(
        newly_accepted_continuation(&before, vec!["new".to_owned(), "old".to_owned()]).as_deref(),
        Some("new")
    );
    assert_eq!(newly_accepted_continuation(&before, before.to_vec()), None);
    assert_eq!(
        newly_accepted_continuation(&[], vec!["one".to_owned(), "two".to_owned()]),
        None
    );
}

#[test]
fn recent_continuations_distinguish_new_acceptance_from_context_and_task_completion()
-> io::Result<()> {
    let row = |id, status, message, role| {
        json!({
            "id": id, "status": status,
            "items": [{"type": role, "content": [{"type": "text", "text": message}]}]
        })
    };
    let replies = format!(
        "{}\n{}\n",
        json!({"id":1,"result":{}}),
        json!({"id":2,"result":{"data":[
            row("accepted","inProgress",ACCOUNT_CONTINUATION,"userMessage"),
            row("quoted","completed",ACCOUNT_CONTINUATION,"agentMessage"),
            row("compacted","completed","Use the checkpoint in the worktree","userMessage"),
            row("old","completed",ACCOUNT_CONTINUATION,"userMessage")
        ]}})
    );
    let mut rpc = Rpc::over_stdio(
        std::io::sink(),
        std::io::Cursor::new(replies.into_bytes()),
        Instant::now() + Duration::from_secs(2),
    )?;
    let matches = recent_continuations(&mut rpc, "thread")?;
    assert_eq!(
        newly_accepted_continuation(&["old".into()], matches).as_deref(),
        Some("accepted")
    );
    Ok(())
}

fn session_busy(endpoint: &Endpoint, state: &RelayState) -> io::Result<bool> {
    Ok(state.quota_fallback.turn_pending.load(Ordering::Acquire)
        || state.turn_status.load(Ordering::Acquire) == TurnStatus::Working as u8
        || has_delegation(endpoint)?)
}

fn continuation_thread_ready(rpc: &mut Rpc<'_>, thread: &str, cwd: &Path) -> io::Result<bool> {
    let state = rpc.call(
        "thread/read",
        json!({"threadId": thread, "includeTurns": false}),
    )?;
    let record = &state["thread"];
    Ok(record["id"].as_str() == Some(thread)
        && record["status"]["type"] == "idle"
        && thread_in_checkout(record, cwd))
}

fn has_active_goal(rpc: &mut Rpc<'_>, thread: &str) -> bool {
    rpc.call("thread/goal/get", json!({"threadId": thread}))
        .is_ok_and(|result| {
            result["goal"]["threadId"] == thread && result["goal"]["status"] == "active"
        })
}

impl LiveSession {
    pub(super) fn verify_resume(rpc: &mut Rpc<'_>, thread: &str, cwd: &Path) -> io::Result<()> {
        let response = rpc.call(
            "thread/resume",
            json!({
                "threadId": thread,
                "cwd": crate::platform::terminal_directory(cwd),
                "excludeTurns": true,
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
        Ok((!session_busy(&self.endpoint, &self.relay_state)?).then_some(binding))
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

    pub(crate) fn confirm_account_fallback(
        &self,
        email: &str,
        unfinished: bool,
    ) -> io::Result<Option<AccountContinuation>> {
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
        let mut rpc = Rpc::connect_until(&self.endpoint, Instant::now() + Duration::from_secs(8))?;
        if !account_identity(&mut rpc)?
            .is_some_and(|identity| identity.email.eq_ignore_ascii_case(email))
        {
            return Err(fallback_unavailable());
        }
        Self::verify_resume(&mut rpc, thread, cwd)?;
        accounts::write_atomic(&checkpoint, thread.as_bytes())?;
        if !unfinished {
            return Ok(None);
        }
        let (stopped, _) = self.relay.as_ref().ok_or(io::ErrorKind::NotConnected)?;
        Ok(Some(AccountContinuation {
            endpoint: self.endpoint.clone(),
            state: Arc::clone(&self.relay_state),
            stopped: Arc::clone(stopped),
            thread: thread.to_owned(),
        }))
    }

    pub(crate) fn prepare_account_fallback(
        &mut self,
        destination: &Path,
        failure: &QuotaFailure,
        policy: Option<&crate::account_rotation::Policy>,
    ) -> io::Result<AccountHandoff> {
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
        // An empty thread can report a path before Codex writes its first turn.
        let path = saved_handoff_rollout(source, path, thread)?;
        let unfinished = self.relay_state.unfinished_work.load(Ordering::Acquire)
            || has_active_goal(&mut rpc, thread);
        // Hold both session locks while checking and updating the saved history.
        // A conflicting destination must leave the source live for the next candidate.
        let chat = self.endpoint.workspace_session;
        let destination_lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(session_lock_path(destination, chat))?;
        destination_lock.try_lock().map_err(io::Error::from)?;
        if read_thread_id(&checkpoint_path(destination, chat))?.is_some_and(|saved| saved != thread)
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Destination is bound to a different conversation",
            ));
        }
        let saved_size = fs::metadata(&path)?.len();
        copy_account_rollout(source, destination, &path)?;
        rpc.deadline = Instant::now() + Duration::from_secs(2);
        if self.relay_state.completed_turn.load(Ordering::Acquire) != failure.completed_turn
            || fs::metadata(&path)?.len() != saved_size
            || thread_is_active(&mut rpc, thread)?
        {
            return Err(fallback_unavailable());
        }

        self.stop_forwarding()?;
        self.server.kill()?;
        self.server.wait()?;
        if fs::metadata(&path)?.len() != saved_size {
            copy_account_rollout(source, destination, &path)?;
        }
        drop(binding);
        Ok(AccountHandoff {
            identity: destination_identity.email,
            unfinished,
        })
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

fn saved_handoff_rollout(source: &Path, path: &Path, thread: &str) -> io::Result<PathBuf> {
    let sessions = source.join("sessions").canonicalize()?;
    let path = path.canonicalize()?;
    let expected_suffix = format!("-{thread}.jsonl");
    if path.starts_with(sessions)
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(&expected_suffix))
        && path.metadata()?.is_file()
    {
        Ok(path)
    } else {
        Err(fallback_unavailable())
    }
}

#[test]
fn account_handoff_requires_a_saved_rollout_before_stopping_the_source() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let sessions = home.path().join("sessions");
    fs::create_dir(&sessions)?;
    let path = sessions.join("rollout-expected.jsonl");
    assert_eq!(
        saved_handoff_rollout(home.path(), &path, "expected")
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );
    fs::write(&path, "first turn")?;
    assert_eq!(
        saved_handoff_rollout(home.path(), &path, "expected")?,
        path.canonicalize()?
    );
    assert!(saved_handoff_rollout(home.path(), &path, "other").is_err());
    Ok(())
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
fn continuation_recognizes_only_an_active_goal_on_the_same_thread() -> io::Result<()> {
    let active = |reply: Value| -> io::Result<bool> {
        let replies = format!("{}\n{}\n", json!({"id":1,"result":{}}), reply);
        let mut rpc = Rpc::over_stdio(
            std::io::sink(),
            std::io::Cursor::new(replies.into_bytes()),
            Instant::now() + Duration::from_secs(2),
        )?;
        Ok(has_active_goal(&mut rpc, "expected"))
    };
    let goal =
        |thread, status| json!({"id":2,"result":{"goal":{"threadId":thread,"status":status}}});
    assert!(active(goal("expected", "active"))?);
    assert!(!active(goal("expected", "paused"))?);
    assert!(!active(goal("other", "active"))?);
    assert!(!active(json!({"id":2,"error":{"code":-32601}}))?);
    Ok(())
}

#[test]
fn continuation_checks_the_live_thread_and_checkout_before_starting_a_turn() -> io::Result<()> {
    let checkout = tempfile::tempdir()?;
    let other = tempfile::tempdir()?;
    let checkout_path = checkout.path().canonicalize()?;
    let ready = |id: &str, status: &str, cwd: &Path| -> io::Result<bool> {
        let replies = format!(
            "{}\n{}\n",
            json!({"id":1,"result":{}}),
            json!({"id":2,"result":{"thread":{"id":id,"cwd":cwd,"status":{"type":status}}}})
        );
        let mut rpc = Rpc::over_stdio(
            std::io::sink(),
            std::io::Cursor::new(replies.into_bytes()),
            Instant::now() + Duration::from_secs(2),
        )?;
        continuation_thread_ready(&mut rpc, "expected", &checkout_path)
    };
    assert!(ready("expected", "idle", checkout.path())?);
    assert!(!ready("other", "idle", checkout.path())?);
    assert!(!ready("expected", "active", checkout.path())?);
    assert!(!ready("expected", "idle", other.path())?);
    Ok(())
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

#[test]
fn account_handoff_updates_only_an_older_copy_when_returning_to_a_profile() -> io::Result<()> {
    let homes = tempfile::tempdir()?;
    let first = homes.path().join("first");
    let second = homes.path().join("second");
    let relative = Path::new("sessions/rollout.jsonl");
    let first_rollout = first.join(relative);
    let second_rollout = second.join(relative);
    fs::create_dir_all(first_rollout.parent().unwrap())?;
    fs::create_dir(&second)?;
    fs::write(&first_rollout, "first turn\n")?;
    copy_account_rollout(&first, &second, &first_rollout)?;

    let updated = "first turn\nsecond turn\n";
    fs::write(&second_rollout, updated)?;
    copy_account_rollout(&second, &first, &second_rollout)?;
    assert_eq!(fs::read_to_string(&first_rollout)?, updated);
    assert_eq!(fs::read_to_string(&second_rollout)?, updated);

    fs::write(&first_rollout, format!("{updated}newer turn\n"))?;
    assert_eq!(
        copy_account_rollout(&second, &first, &second_rollout)
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(
        fs::read_to_string(&first_rollout)?,
        format!("{updated}newer turn\n")
    );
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
    let mut source = fs::File::open(rollout)?;
    let replace = match fs::symlink_metadata(&target) {
        Ok(metadata) => match compare_rollout(&mut source, &target, &metadata)? {
            RolloutMatch::Identical => return Ok(()),
            RolloutMatch::OlderPrefix => true,
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error),
    };
    let mut copy = tempfile::NamedTempFile::new_in(parent)?;
    io::copy(&mut source, copy.as_file_mut())?;
    copy.as_file().sync_all()?;
    if replace {
        // Recheck against the staged bytes immediately before replacing the destination.
        let mut staged = copy.reopen()?;
        match compare_rollout(&mut staged, &target, &fs::symlink_metadata(&target)?)? {
            RolloutMatch::Identical => return Ok(()),
            RolloutMatch::OlderPrefix => copy.persist(&target)?,
        };
    } else {
        copy.persist_noclobber(&target)?;
    }
    Ok(())
}

enum RolloutMatch {
    Identical,
    OlderPrefix,
}

fn compare_rollout(
    source: &mut fs::File,
    target: &Path,
    metadata: &fs::Metadata,
) -> io::Result<RolloutMatch> {
    use std::io::{Read, Seek};

    fn conflict() -> io::Error {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Destination conversation history diverged",
        )
    }

    let source_len = source.metadata()?.len();
    if !metadata.is_file() || metadata.len() > source_len {
        return Err(conflict());
    }
    let mut prefix = [0; 8192];
    let mut target = io::BufReader::with_capacity(prefix.len(), fs::File::open(target)?);
    loop {
        let chunk = target.fill_buf()?;
        if chunk.is_empty() {
            break;
        }
        let bytes = &mut prefix[..chunk.len()];
        source.read_exact(bytes)?;
        if bytes != chunk {
            return Err(conflict());
        }
        let len = chunk.len();
        target.consume(len);
    }
    source.rewind()?;
    Ok(if metadata.len() == source_len {
        RolloutMatch::Identical
    } else {
        RolloutMatch::OlderPrefix
    })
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

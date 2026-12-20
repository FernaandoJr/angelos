use super::*;

pub(crate) fn account_session_open(home: &Path) -> bool {
    account_endpoints(home).next().is_some()
}

pub(crate) fn read_account_identity(
    home: &Path,
) -> io::Result<Option<crate::usage::AccountIdentity>> {
    if let Ok(endpoint) = account_endpoint(home)
        && let Ok(mut rpc) = Rpc::connect_until(&endpoint, Instant::now() + Duration::from_secs(2))
        && let Ok(identity) = account_identity(&mut rpc)
    {
        return Ok(identity);
    }
    with_profile_server(home, Duration::from_secs(8), account_identity)
}

pub(super) fn account_identity(
    rpc: &mut Rpc<'_>,
) -> io::Result<Option<crate::usage::AccountIdentity>> {
    let response = rpc.call("account/read", json!({"refreshToken": false}))?;
    let account = &response["account"];
    if account["type"] != "chatgpt" {
        return Ok(None);
    }
    serde_json::from_value(account.clone())
        .map(Some)
        .map_err(io::Error::other)
}

pub(crate) fn read_rate_limits(home: &Path) -> io::Result<Value> {
    let endpoint = account_endpoint(home)?;
    let mut rpc = Rpc::connect_until(&endpoint, Instant::now() + Duration::from_secs(4))?;
    rpc.call("account/rateLimits/read", Value::Null)
}

pub(crate) fn read_inactive_profile_limits(home: &Path) -> io::Result<Value> {
    with_profile_server(home, Duration::from_secs(8), |rpc| {
        rpc.call("account/rateLimits/read", Value::Null)
    })
}

pub(super) fn with_profile_server<T: Send + 'static>(
    home: &Path,
    timeout: Duration,
    action: impl FnOnce(&mut Rpc<'_>) -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    with_cancellable_profile_server(home, timeout, None, action)
}

pub(super) fn with_cancellable_profile_server<T: Send + 'static>(
    home: &Path,
    timeout: Duration,
    cancelled: Option<&AtomicBool>,
    action: impl FnOnce(&mut Rpc<'_>) -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let mut command = codex::profile_command(&CodexAdapter.locate()?, home);
    command.args(["app-server", "--listen", "stdio://"]);
    exchange_with_profile_server(command, timeout, cancelled, action)
}

fn exchange_with_profile_server<T: Send + 'static>(
    mut command: std::process::Command,
    timeout: Duration,
    cancelled: Option<&AtomicBool>,
    action: impl FnOnce(&mut Rpc<'_>) -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn()?;
    #[cfg(windows)]
    let mut job = None;
    let mut worker = None;
    let result = (|| {
        #[cfg(windows)]
        {
            job = Some(crate::platform::attach_kill_on_close_job(&child)?);
        }
        let input = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("Entrada do Codex indisponível."))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("Saída do Codex indisponível."))?;
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        worker = Some(
            std::thread::Builder::new()
                .name("angelos-background-codex".into())
                .spawn(move || {
                    let result = Rpc::over_stdio(
                        input,
                        io::BufReader::new(output),
                        Instant::now() + timeout,
                    )
                    .and_then(|mut rpc| action(&mut rpc));
                    let _ = sender.send(result);
                })?,
        );
        let deadline = Instant::now() + timeout;
        loop {
            if cancelled.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                break Err(io::ErrorKind::Interrupted.into());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break Err(io::ErrorKind::TimedOut.into());
            }
            let wait = if cancelled.is_some() {
                remaining.min(Duration::from_millis(100))
            } else {
                remaining
            };
            match receiver.recv_timeout(wait) {
                Ok(result) => break result,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(error) => break Err(io::Error::other(error)),
            }
        }
    })();
    let _ = child.kill();
    let _ = child.wait();
    #[cfg(windows)]
    drop(job);
    if let Some(worker) = worker {
        let _ = worker.join();
    }
    result
}

pub(crate) struct CodexAutomaticWindow;

impl crate::automatic_window::Connector for CodexAutomaticWindow {
    fn policy(&self) -> crate::automatic_window::WindowPolicy {
        crate::automatic_window::WindowPolicy {
            short_minutes: 300,
            longer_minutes: 10_080,
        }
    }

    fn check(
        &self,
        home: &Path,
        check: crate::automatic_window::WindowCheck,
        deadline: u64,
    ) -> io::Result<crate::automatic_window::Outcome> {
        use crate::automatic_window::{Outcome, WindowCheck};
        if matches!(check, WindowCheck::Immediate(_)) {
            let profile = home.to_owned();
            return with_profile_server(home, Duration::from_secs(50), move |rpc| {
                run_window_check(rpc, &profile, check, deadline)
            });
        }
        let endpoint = account_endpoint(home)?;
        let mut rpc = Rpc::connect(&endpoint)?;
        let binding = endpoint.binding_lock()?;
        if let Some(active) = read_thread_id(&endpoint.active_thread_path())? {
            let state = rpc.call(
                "thread/read",
                json!({"threadId": active, "includeTurns": false}),
            )?;
            if state["thread"]["status"]["type"] == "active" {
                return Ok(Outcome::Busy);
            }
        } else if check == WindowCheck::Scheduled {
            return Ok(Outcome::Busy);
        }
        drop(binding);
        run_window_check(&mut rpc, home, check, deadline)
    }
}

pub(super) fn run_window_check(
    rpc: &mut Rpc<'_>,
    home: &Path,
    check: crate::automatic_window::WindowCheck,
    deadline: u64,
) -> io::Result<crate::automatic_window::Outcome> {
    use crate::automatic_window::Connector;
    use crate::automatic_window::{self, Outcome};
    rpc.deadline = Instant::now() + Duration::from_secs(4);
    let response = rpc.call("account/rateLimits/read", Value::Null)?;
    let limits = response["rateLimitsByLimitId"]
        .get("codex")
        .unwrap_or(&response["rateLimits"]);
    if !limits.is_object() {
        return Ok(Outcome::Unconfirmed);
    }
    let windows = [&limits["primary"], &limits["secondary"]]
        .into_iter()
        .filter_map(|raw| serde_json::from_value(raw.clone()).ok());
    let now = crate::usage::now();
    let expiry = match automatic_window::assess(CodexAutomaticWindow.policy(), windows, check, now)
    {
        Ok(expiry) => expiry,
        Err(outcome) => return Ok(outcome),
    };
    if now >= deadline {
        return Ok(Outcome::Unconfirmed);
    }
    let attempt = (|| {
        let directory = tempfile::tempdir()?;
        rpc.deadline = Instant::now() + Duration::from_secs(10);
        let response = rpc.call(
            "thread/start",
            json!({
                "cwd": directory.path(),
                "ephemeral": true,
                "approvalPolicy": "never",
                "sandbox": "read-only",
                "developerInstructions": "Reply only with OK. Do not use tools or read any files."
            }),
        )?;
        let thread = response["thread"]["id"]
            .as_str()
            .ok_or_else(|| io::Error::other("O Codex não retornou a conversa temporária."))?;
        let result = (|| {
            if response["thread"]["ephemeral"] != true {
                let _ = rpc.call("thread/archive", json!({"threadId": thread}));
                return Err(io::Error::other(
                    "Esta versão do Codex não confirmou uma conversa efêmera.",
                ));
            }
            let now = crate::usage::now();
            if now >= deadline {
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "O horário da checagem passou.",
                ))
            } else if automatic_window::reserve(home, expiry, now)? {
                rpc.run_automatic_window_turn(thread)
                    .map(|()| Outcome::Completed)
            } else {
                Ok(Outcome::AlreadyAttempted)
            }
        })();
        rpc.deadline = Instant::now() + Duration::from_secs(2);
        let _ = rpc.call("thread/unsubscribe", json!({"threadId": thread}));
        rpc.deadline = Instant::now() + Duration::from_secs(4);
        let refreshed = codex::refresh_usage(home, true, |_| {
            rpc.call("account/rateLimits/read", Value::Null)
        });
        diagnostics::event(
            "usage.automatic_window.finished",
            json!({
                "profile": diagnostics::profile(home), "due_at": expiry,
                "turn_completed": matches!(&result, Ok(Outcome::Completed)), "usage_refreshed": refreshed.is_ok(),
            }),
        );
        result
    })();
    Ok(match attempt {
        Ok(outcome) => outcome,
        Err(error) => {
            diagnostics::event(
                "usage.automatic_window.turn_failed",
                json!({
                    "profile": diagnostics::profile(home),
                    "due_at": expiry,
                    "error_kind": format!("{:?}", error.kind()),
                }),
            );
            Outcome::Failed
        }
    })
}

pub(crate) fn usage_thread(home: &Path) -> Option<String> {
    let mut sessions = account_endpoints(home);
    let session = sessions.next()?;
    if sessions.next().is_some() {
        return None;
    }
    session.active_thread().ok()
}

pub(crate) fn project_usage_thread(home: &Path, chat: Uuid) -> Option<String> {
    session_endpoint(home, Some(chat))
        .ok()?
        .active_thread()
        .ok()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::Command;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn profile_server_completes_rpc_with_a_local_stdio_fixture() -> io::Result<()> {
        let command = shell(
            r#"read -r request
            printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{}}'
            read -r initialized
            read -r end"#,
        );
        let result =
            exchange_with_profile_server(command, Duration::from_secs(2), None, |_| Ok(17))?;
        assert_eq!(result, 17);
        Ok(())
    }

    #[test]
    fn profile_server_stops_when_initialization_times_out_or_is_cancelled() {
        let command = || shell("read -r initialization; read -r message");
        let error =
            exchange_with_profile_server(command(), Duration::from_millis(30), None, |_| Ok(()))
                .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);

        let cancelled = AtomicBool::new(true);
        let error = exchange_with_profile_server(
            command(),
            Duration::from_secs(2),
            Some(&cancelled),
            |_| Ok(()),
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn profile_server_preserves_failure_to_launch() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let command = Command::new(fixture.path().join("no executable"));
        let error = exchange_with_profile_server(command, Duration::from_secs(2), None, |_| Ok(()))
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        Ok(())
    }
}

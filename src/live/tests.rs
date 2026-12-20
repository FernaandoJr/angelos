use super::*;

#[test]
fn title_indexes_follow_replacements_and_keep_profiles_separate() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let first = fixture.path().join("first.jsonl");
    let second = fixture.path().join("second.jsonl");
    fs::write(&first, br#"{"id":"shared","thread_name":"first"}"#)?;
    fs::write(&second, br#"{"id":"shared","thread_name":"second"}"#)?;
    let mut indexes = ConversationTitleIndexes::default();
    let stamp = |path: &Path| -> io::Result<_> {
        let metadata = fs::metadata(path)?;
        Ok((metadata.modified()?, metadata.len()))
    };
    assert_eq!(
        indexes.lookup(&first, stamp(&first)?, "shared")?.as_deref(),
        Some("first")
    );
    assert_eq!(
        indexes
            .lookup(&second, stamp(&second)?, "shared")?
            .as_deref(),
        Some("second")
    );
    fs::write(&first, br#"{"id":"shared","thread_name":"renamed title"}"#)?;
    assert_eq!(
        indexes.lookup(&first, stamp(&first)?, "shared")?.as_deref(),
        Some("renamed title")
    );
    Ok(())
}

#[test]
#[ignore = "timing comparison of batched Codex title lookups"]
fn benchmark_shared_title_index() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("session_index.jsonl");
    let mut input = String::new();
    for thread in 0..10_000 {
        use std::fmt::Write;
        writeln!(
            &mut input,
            "{}",
            json!({
                "id": format!("thread-{thread}"),
                "thread_name": format!("Title {thread}"),
            })
        )
        .expect("writing to a String cannot fail");
    }
    fs::write(&path, input)?;
    let metadata = fs::metadata(&path)?;
    let stamp = (metadata.modified()?, metadata.len());
    for _ in 0..3 {
        let start = Instant::now();
        for thread in 0..24 {
            let title = read_conversation_titles(&path)?.remove(&format!("thread-{thread}"));
            assert_eq!(title, Some(format!("Title {thread}")));
        }
        let separate = start.elapsed();
        let start = Instant::now();
        let mut indexes = ConversationTitleIndexes::default();
        for thread in 0..24 {
            let title = indexes.lookup(&path, stamp, &format!("thread-{thread}"))?;
            assert_eq!(title, Some(format!("Title {thread}")));
        }
        println!(
            "24 lookups, 10,000 titles: {separate:?} -> {:?}",
            start.elapsed()
        );
    }
    Ok(())
}

#[test]
#[ignore = "duration of listing large Codex rollout stores"]
fn benchmark_rollout_history() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let selected = fixture.path().join("selected");
    let other = fixture.path().join("other");
    fs::create_dir(&selected)?;
    fs::create_dir(&other)?;
    let selected = selected.canonicalize()?;
    let other = other.canonicalize()?;
    let sessions = fixture.path().join("sessions");
    fs::create_dir(&sessions)?;
    let mut existing = 0;
    for total in [1_000, 10_000, 50_000] {
        for index in existing..total {
            let directory = sessions.join((index / 500).to_string());
            if index % 500 == 0 {
                fs::create_dir(&directory)?;
            }
            let record = json!({
                "type": "session_meta",
                "payload": {
                    "id": format!("thread-{index}"),
                    "cwd": if index % 2 == 0 { &selected } else { &other },
                    "timestamp": format!("2026-05-01T00:{:02}:{:02}Z", index / 60 % 60, index % 60),
                    "source": "cli",
                    "originator": "codex_cli_rs"
                }
            });
            fs::write(
                directory.join(format!("rollout-{index}.jsonl")),
                record.to_string(),
            )?;
        }
        existing = total;
        assert_eq!(
            list_conversations(fixture.path(), Some(&selected))?.len(),
            total / 2
        );
        let mut warm = RolloutHistory::new(fixture.path().to_owned());
        assert_eq!(warm.read(Some(&selected))?.len(), total / 2);
        for _ in 0..3 {
            let start = Instant::now();
            let result = std::hint::black_box(list_conversations(fixture.path(), Some(&selected))?);
            let elapsed = start.elapsed();
            let start = Instant::now();
            let refreshed = std::hint::black_box(warm.read(Some(&selected))?);
            let reused = start.elapsed();
            assert_eq!(result, refreshed);
            println!(
                "{total} local rollout files, checkout-filtered history: {elapsed:?} cold index, {reused:?} refresh"
            );
        }
    }
    Ok(())
}

#[test]
fn rollout_refresh_tracks_renamed_deleted_and_rewritten_files() -> io::Result<()> {
    let profile = tempfile::tempdir()?;
    let sessions = profile.path().join("sessions");
    fs::create_dir(&sessions)?;
    let file = sessions.join("rollout-original.jsonl");
    let renamed = sessions.join("rollout-renamed.jsonl");
    let index = profile.path().join("session_index.jsonl");
    let rollout = |id: &str| {
        json!({
            "type": "session_meta", "payload": {
                "id": id, "timestamp": "2026-05-01T00:00:00Z", "cwd": profile.path()
            }
        })
        .to_string()
    };
    fs::write(&file, rollout("original"))?;
    let mut history = RolloutHistory::new(profile.path().to_owned());
    let read = |history: &mut RolloutHistory| history.read(Some(profile.path()));
    assert_eq!(read(&mut history)?[0].id, "original");
    fs::rename(&file, &renamed)?;
    fs::write(&file, rollout("additional"))?;
    fs::write(&renamed, rollout("renamed-and-edited"))?;
    fs::write(
        &index,
        br#"{"id":"renamed-and-edited","thread_name":"New title"}"#,
    )?;
    let rows = read(&mut history)?;
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|row| row.id == "renamed-and-edited" && row.title == "New title")
    );
    fs::write(&renamed, "{")?;
    fs::remove_file(&file)?;
    assert!(read(&mut history)?.is_empty());
    fs::write(&renamed, rollout("repaired"))?;
    assert_eq!(read(&mut history)?[0].id, "repaired");
    assert_eq!(read(&mut history)?, read(&mut history)?);
    Ok(())
}

#[test]
fn relay_retries_upstream_when_the_first_connection_is_closed() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let token_file = home.path().join("token");
    fs::write(&token_file, "fixture")?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let endpoint = Endpoint {
        address: format!("ws://{}", listener.local_addr()?),
        token_file,
        tracked: false,
        checkout: None,
        workspace_session: None,
    };
    let server = std::thread::spawn(move || -> io::Result<()> {
        drop(listener.accept()?.0);
        let (stream, _) = listener.accept()?;
        tungstenite::accept(stream).map_err(io::Error::other)?;
        Ok(())
    });
    let socket = connect_relay_upstream(&endpoint, &AtomicBool::new(false))?;
    drop(socket);
    server.join().expect("fixture server")?;
    Ok(())
}

#[test]
fn codex_project_chats_hold_independent_locks_and_routes_for_one_profile() -> io::Result<()> {
    let profile = tempfile::tempdir()?;
    let home = profile.path();
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    let register = |chat, thread| -> io::Result<fs::File> {
        let lock = fs::File::create(session_lock_path(home, Some(chat)))?;
        lock.try_lock()?;
        let folder = home.join(chat.to_string());
        fs::create_dir(&folder)?;
        let endpoint = Endpoint {
            address: "ws://127.0.0.1:1".into(),
            token_file: folder.join("token"),
            tracked: true,
            checkout: None,
            workspace_session: Some(chat),
        };
        fs::write(endpoint.active_thread_path(), thread)?;
        fs::write(
            registration_path(home, Some(chat)),
            serde_json::to_vec(&endpoint)?,
        )?;
        Ok(lock)
    };

    let first_lock = register(first, "first")?;
    let _second_lock = register(second, "second")?;
    let duplicate = fs::OpenOptions::new()
        .write(true)
        .open(session_lock_path(home, Some(first)))?;
    assert!(matches!(
        duplicate.try_lock(),
        Err(fs::TryLockError::WouldBlock)
    ));
    assert_eq!(Destination::capture(home, Some(first))?.thread, "first");
    assert_eq!(Destination::capture(home, Some(second))?.thread, "second");
    assert!(Destination::capture(home, None).is_err());
    assert!(account_session_open(home));
    assert_eq!(usage_thread(home), None);

    first_lock.unlock()?;
    assert!(Destination::capture(home, Some(first)).is_err());
    assert_eq!(Destination::capture(home, Some(second))?.thread, "second");
    assert_eq!(usage_thread(home).as_deref(), Some("second"));
    Ok(())
}

#[test]
#[ignore = "requires a native Codex CLI and an authenticated test profile"]
fn native_codex_runs_two_project_chats_with_one_profile() -> io::Result<()> {
    let home = PathBuf::from(
        std::env::var_os("ANGELOS_TEST_CODEX_PROFILE")
            .ok_or_else(|| io::Error::other("Set ANGELOS_TEST_CODEX_PROFILE"))?,
    );
    let program = CodexAdapter.locate()?;
    let open = |root: &Path, id| -> io::Result<(LiveSession, Rpc<'static>)> {
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .arg(root)
                .status()?
                .success()
        );
        let root = root.canonicalize()?;
        let session = LiveSession::start_with_thread(
            &program,
            &home,
            &[],
            None,
            Some((&root, id, &[])),
            AgentPermissionMode::Ask,
        )?;
        let relay = Endpoint {
            address: session.terminal_address.clone(),
            ..session.endpoint.clone()
        };
        let mut rpc = Rpc::connect(&relay)?;
        let response = rpc.call("thread/start", json!({
                "cwd": crate::platform::terminal_directory(&root), "approvalPolicy": "never", "sandbox": "read-only"
            }))?;
        let thread = response["thread"]["id"]
            .as_str()
            .ok_or_else(|| io::Error::other("Codex did not return a thread ID"))?;
        assert_eq!(session.endpoint.active_thread()?, thread);
        Ok((session, rpc))
    };
    let first_root = tempfile::tempdir()?;
    let second_root = tempfile::tempdir()?;
    let first_id = Uuid::new_v4();
    let second_id = Uuid::new_v4();
    let (first, first_terminal) = open(first_root.path(), first_id)?;
    let (second, second_terminal) = open(second_root.path(), second_id)?;
    let a = Destination::capture(&home, Some(first_id))?;
    let b = Destination::capture(&home, Some(second_id))?;
    a.check_workspace(first_id, first_root.path())?;
    b.check_workspace(second_id, second_root.path())?;
    assert_ne!(a.thread, b.thread);
    let start = Arc::new(std::sync::Barrier::new(2));
    let turn = |destination, marker| {
        let start = start.clone();
        std::thread::spawn(move || {
            start.wait();
            let prompt = format!("Reply with exactly {marker}. Do not use tools.");
            let result = send_to(destination, "Angelos smoke test", &prompt, None)?;
            assert_eq!(result.concat().trim(), marker);
            Ok::<_, io::Error>(())
        })
    };
    let a = turn(a, "ANGELOS_FIRST_OK");
    let b = turn(b, "ANGELOS_SECOND_OK");
    let a = a.join().expect("first Codex turn");
    let b = b.join().expect("second Codex turn");
    let archive = |session: &LiveSession| -> io::Result<()> {
        let thread = session.endpoint.active_thread()?;
        Rpc::connect(&session.endpoint)?.call("thread/archive", json!({"threadId":thread}))?;
        Ok(())
    };
    let first_cleanup = archive(&first);
    drop(first_terminal);
    drop(first);
    assert!(Destination::capture(&home, Some(first_id)).is_err());
    assert!(Destination::capture(&home, Some(second_id)).is_ok());
    let second_cleanup = archive(&second);
    drop(second_terminal);
    drop(second);
    a?;
    b?;
    first_cleanup?;
    second_cleanup?;
    Ok(())
}

#[test]
fn codex_launch_sets_permissions_on_the_server_and_in_the_thread() {
    let mut resume = json!({
        "threadId": "existing-thread", "cwd": "checkout", "model": "test-model",
        "approvalPolicy": "on-request", "permissions": {"id":"workspace"},
        "approvalsReviewer": "auto_review",
    });
    let yolo = CodexPermissions::for_mode(AgentPermissionMode::Yolo);
    yolo.configure_thread(&mut resume);
    assert_eq!(
        resume,
        json!({
            "threadId": "existing-thread", "cwd": "checkout", "model": "test-model",
            "approvalPolicy": "never", "sandbox": "danger-full-access",
        })
    );
    let mut command = std::process::Command::new("codex");
    yolo.configure_server(&mut command);
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [
            "-c",
            r#"approval_policy="never""#,
            "-c",
            r#"sandbox_mode="danger-full-access""#
        ]
    );

    let ask = CodexPermissions::for_mode(AgentPermissionMode::Ask);
    ask.configure_thread(&mut resume);
    assert_eq!(resume["approvalPolicy"], "on-request");
    assert_eq!(resume["sandbox"], "read-only");
    assert_eq!(resume["approvalsReviewer"], "user");
    assert_eq!(resume["threadId"], "existing-thread");
    let mut command = std::process::Command::new("codex");
    ask.configure_server(&mut command);
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [
            "-c",
            r#"approval_policy="on-request""#,
            "-c",
            r#"sandbox_mode="read-only""#,
            "-c",
            r#"approvals_reviewer="user""#
        ]
    );
}

#[test]
fn inactive_usage_probe_only_reads_limits() -> io::Result<()> {
    let mut input = Vec::new();
    let output = br#"{"id":1,"result":{}}
{"method":"account/updated","params":{}}
{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":23}}}}
"#;
    let result = Rpc::over_stdio(
        &mut input,
        output.as_slice(),
        Instant::now() + Duration::from_secs(2),
    )?
    .call("account/rateLimits/read", Value::Null)?;
    assert_eq!(result["rateLimits"]["primary"]["usedPercent"], 23);
    let methods: Vec<Value> = input
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice::<Value>(line).unwrap()["method"].clone())
        .collect();
    assert_eq!(
        methods,
        ["initialize", "initialized", "account/rateLimits/read"]
    );
    Ok(())
}

#[test]
fn idle_window_sends_ok_in_an_ephemeral_background_thread() -> io::Result<()> {
    use crate::automatic_window::{Outcome, WindowCheck};

    let home = tempfile::tempdir()?;
    let now = crate::usage::now();
    let limits = json!({"rateLimits": {"primary": null, "secondary": null}});
    let responses = [
        json!({"id": 1, "result": {}}),
        json!({"id": 2, "result": limits}),
        json!({"id": 3, "result": {"thread": {"id": "temporary", "ephemeral": true}}}),
        json!({"id": 4, "result": {"turn": {"id": "reply"}}}),
        json!({"method": "turn/completed", "params": {"threadId": "temporary", "turn": {"status": "completed"}}}),
        json!({"id": 5, "result": {}}),
        json!({"id": 6, "result": limits}),
    ];
    let output = responses.map(|packet| packet.to_string()).join("\n");
    let mut input = Vec::new();
    let mut rpc = Rpc::over_stdio(
        &mut input,
        output.as_bytes(),
        Instant::now() + Duration::from_secs(2),
    )?;
    let outcome = run_window_check(
        &mut rpc,
        home.path(),
        WindowCheck::Immediate(now - 10),
        now + 60,
    )?;
    assert_eq!(outcome, Outcome::Completed);
    drop(rpc);

    let requests: Vec<Value> = input
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    assert_eq!(requests[3]["method"], "thread/start");
    assert_eq!(requests[3]["params"]["ephemeral"], true);
    assert_eq!(requests[4]["method"], "turn/start");
    assert_eq!(requests[4]["params"]["threadId"], "temporary");
    assert_eq!(requests[4]["params"]["input"][0]["text"], "OK");
    assert_eq!(requests[5]["method"], "thread/unsubscribe");
    Ok(())
}

#[test]
fn approvals_surface_once_and_resolved_requests_are_cleared() {
    let pending = Approvals::default();
    let packet = json!({"method":"item/commandExecution/requestApproval","id":4});
    observe_approval(&pending, &packet);
    assert_eq!(
        pending.lock().unwrap().get_mut("4").and_then(Option::take),
        Some("approvalCommand")
    );
    observe_approval(&pending, &packet);
    assert_eq!(pending.lock().unwrap().get("4"), Some(&None));
    observe_approval(
        &pending,
        &json!({"method":"serverRequest/resolved","params":{"requestId":4}}),
    );
    assert!(pending.lock().unwrap().is_empty());
    observe_approval(
        &pending,
        &json!({"method":"item/fileChange/requestApproval"}),
    );
    assert!(pending.lock().unwrap().is_empty());
}

#[test]
fn terminal_attaches_to_the_relay_and_resumes_the_saved_thread() {
    let program = Path::new(codex::PROGRAM);
    let fresh = format!(
        "{:?}",
        terminal_command(program, "secret", "ws://127.0.0.1:9", None, None)
    );
    assert!(fresh.contains("disable_paste_burst=true"));
    assert!(fresh.contains("--remote"));
    assert!(fresh.contains("ws://127.0.0.1:9"));
    assert!(fresh.contains("--remote-auth-token-env"));
    assert!(fresh.contains("ANGELOS_SESSION_TOKEN"));
    assert!(!fresh.contains("resume"));
    assert!(!fresh.contains("cwd: Some"));

    let resumed = format!(
        "{:?}",
        terminal_command(
            program,
            "secret",
            "ws://127.0.0.1:9",
            Some(Path::new("/work")),
            Some("thread-1")
        )
    );
    assert!(resumed.contains("\"resume\", \"thread-1\""));
    assert!(resumed.contains("cwd: Some(\"/work\")"));
}

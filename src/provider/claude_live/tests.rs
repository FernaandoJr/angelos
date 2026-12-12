use super::*;
use std::sync::atomic::AtomicBool;

fn hook(event: &str, extra: Value) -> String {
    let mut payload = json!({"hook_event_name": event, "session_id": "s1"});
    payload
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    payload.to_string()
}

fn event(name: &str, ts: u64) -> Event {
    Event {
        ts,
        event: name.into(),
        session_id: None,
        prompt: None,
        message: None,
    }
}

#[test]
fn generated_configs_wire_the_hooks_and_the_angelos_mcp_server() {
    let exe = Path::new("/opt/angelos");
    let settings = settings_json(exe);
    for name in ["SessionStart", "UserPromptSubmit", "PostToolUse", "Stop"] {
        let command = settings["hooks"][name][0]["hooks"][0]["command"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}"));
        assert!(command.contains("agent hook claude"), "{command}");
        assert!(command.starts_with('"'), "paths with spaces stay quoted");
        assert_eq!(settings["hooks"][name][0]["hooks"][0]["type"], "command");
    }
    assert_eq!(settings["permissions"]["allow"][0], "mcp__angelos");

    let mcp = mcp_config_json(exe, Path::new("/profiles/claude"));
    let server = &mcp["mcpServers"]["angelos"];
    assert_eq!(server["type"], "stdio");
    assert_eq!(server["command"], "/opt/angelos");
    assert_eq!(server["args"], json!(["agent", "serve"]));
    assert_eq!(server["env"]["ANGELOS_AGENT"], "/profiles/claude");
}

#[test]
fn hook_payloads_become_structured_events() {
    let prompt = parse_hook(&hook("UserPromptSubmit", json!({"prompt": "oi"})), 5).unwrap();
    assert_eq!(
        (prompt.event.as_str(), prompt.prompt.as_deref()),
        ("UserPromptSubmit", Some("oi"))
    );
    assert_eq!(prompt.ts, 5);

    let stop = parse_hook(
        &hook("Stop", json!({"last_assistant_message": "pronto"})),
        6,
    )
    .unwrap();
    assert_eq!(stop.message.as_deref(), Some("pronto"));
    assert_eq!(stop.session_id.as_deref(), Some("s1"));

    assert!(parse_hook(&hook("Notification", json!({})), 1).is_none());
    assert!(parse_hook("not json", 1).is_none());
    assert!(parse_hook("{}", 1).is_none());
}

#[test]
fn the_reply_falls_back_to_the_transcript() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let transcript = dir.path().join("t.jsonl");
    let lines = [
        json!({"type": "user", "message": {"role": "user", "content": "primeira"}}),
        json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "antiga"}]}}),
        json!({"type": "user", "message": {"role": "user", "content": "segunda"}}),
        json!({"type": "assistant", "message": {"content": [
            {"type": "text", "text": "vou ler"}, {"type": "tool_use", "name": "Read"}]}}),
        json!({"type": "user", "message": {"role": "user", "content": [
            {"type": "tool_result", "content": "dados"}]}}),
        json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "resposta final"}]}}),
    ];
    fs::write(
        &transcript,
        lines
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    )?;
    let stop = parse_hook(&hook("Stop", json!({"transcript_path": transcript})), 1).unwrap();
    assert_eq!(stop.message.as_deref(), Some("vou ler\n\nresposta final"));
    assert_eq!(
        last_assistant_text("{\"type\":\"user\",\"message\":{\"content\":\"x\"}}"),
        None
    );
    Ok(())
}

#[test]
fn hooks_append_events_and_ignore_a_missing_directory_variable() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    record_hook(
        dir.path(),
        &hook("UserPromptSubmit", json!({"prompt": "a"})),
        1,
    )?;
    record_hook(
        dir.path(),
        &hook("Stop", json!({"last_assistant_message": "b"})),
        2,
    )?;
    record_hook(dir.path(), &hook("SubagentStop", json!({})), 3)?;
    let events = read_events(dir.path());
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].message.as_deref(), Some("b"));
    Ok(())
}

#[test]
fn activity_follows_prompt_and_stop_and_expires_when_stale() {
    assert_eq!(activity(&[], 10), Activity::Idle);
    assert_eq!(activity(&[event("SessionStart", 1)], 10), Activity::Idle);
    let busy = [event("SessionStart", 1), event("UserPromptSubmit", 2)];
    assert_eq!(activity(&busy, 3), Activity::Busy);
    let working = [
        busy[0].clone(),
        busy[1].clone(),
        event("PostToolUse", 100_000),
    ];
    assert_eq!(
        activity(&working, 100_001 + STALE_AFTER_MS - 2),
        Activity::Busy
    );
    // An interrupted turn never sends Stop.
    assert_eq!(activity(&working, 100_000 + STALE_AFTER_MS), Activity::Idle);
    let done = [busy[1].clone(), event("PostToolUse", 3), event("Stop", 4)];
    assert_eq!(activity(&done, 5), Activity::Idle);
}

#[test]
fn turns_pair_prompts_with_their_stop_for_the_activity_view() {
    let mut first = event("UserPromptSubmit", 1);
    first.prompt = Some("pergunta".into());
    let mut stop = event("Stop", 2);
    stop.message = Some("resposta".into());
    let mut second = event("UserPromptSubmit", 3);
    second.prompt = Some("em andamento".into());
    let turns = turns(&[first, stop, second]);
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0]["status"], "completed");
    assert_eq!(turns[0]["items"][1]["text"], "resposta");
    assert_eq!(turns[1]["status"], "inProgress");
    crate::chat::timeline_from_turns("c".into(), turns).unwrap();
}

/// A live session with a fake Claude: a thread that answers what the workspace
/// would type into the terminal, reporting through the same hook path.
struct Fixture {
    home: tempfile::TempDir,
    host: Arc<LiveHost>,
    stop: Arc<AtomicBool>,
    claude: Option<JoinHandle<()>>,
    _lock: fs::File,
    typed: Arc<Mutex<Vec<String>>>,
}

impl Fixture {
    fn new(responds: bool) -> io::Result<Self> {
        let home = tempfile::tempdir()?;
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(home.path().join(LOCK))?;
        lock.lock()?;
        let host = Arc::new(LiveHost::start(
            home.path(),
            Path::new("/opt/angelos"),
            "conversation-1",
            None,
        )?);
        let stop = Arc::new(AtomicBool::new(false));
        let typed = Arc::new(Mutex::new(Vec::new()));
        let claude = responds.then(|| {
            let (host, stop, typed) = (host.clone(), stop.clone(), typed.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    for text in host.take_terminal_input() {
                        typed.lock().unwrap().push(text.clone());
                        let dir = host.dir();
                        record_hook(
                            dir,
                            &hook("UserPromptSubmit", json!({"prompt": text})),
                            now_ms(),
                        )
                        .unwrap();
                        std::thread::sleep(Duration::from_millis(400));
                        let reply = format!("ok: {}", text.lines().last().unwrap_or(""));
                        record_hook(
                            dir,
                            &hook("Stop", json!({"last_assistant_message": reply})),
                            now_ms(),
                        )
                        .unwrap();
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            })
        });
        Ok(Self {
            home,
            host,
            stop,
            claude,
            _lock: lock,
            typed,
        })
    }

    fn target(&self) -> ClaudeTarget {
        ClaudeTarget {
            home: self.home.path().to_owned(),
            registration: read_registration(self.home.path()).unwrap(),
            timing: Timing {
                queue_wait: Duration::from_secs(8),
                accept_wait: Duration::from_secs(3),
                reply_wait: Duration::from_secs(8),
                poll: Duration::from_millis(20),
            },
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(claude) = self.claude.take() {
            let _ = claude.join();
        }
    }
}

#[test]
fn a_delegation_is_typed_into_the_session_and_returns_the_stop_message() -> io::Result<()> {
    let fixture = Fixture::new(true)?;
    let target = fixture.target();
    assert_eq!(target.conversation(), "conversation-1");
    assert!(target.check_conversation(Some("other")).is_err());
    assert!(target.check_conversation(Some("conversation-1")).is_ok());
    let reply = Box::new(target).send("Ana", "faça isso", None)?;
    assert_eq!(reply, ["ok: faça isso"]);
    assert_eq!(
        fixture.typed.lock().unwrap()[0],
        "Mensagem de Ana pelo Angelos:\n\nfaça isso"
    );
    // The shared adapter entry point sees the same open session.
    let captured = ClaudeDelegation.capture(fixture.home.path())?;
    assert_eq!(captured.conversation(), "conversation-1");
    assert_eq!(captured.context()?["thread_id"], "conversation-1");
    let settled = Instant::now() + Duration::from_secs(2);
    while fixture.host.turn_status() != TurnStatus::Idle && Instant::now() < settled {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(fixture.host.turn_status() == TurnStatus::Idle);
    // The activity feed reads the same events.
    ClaudeActivity.stamp(fixture.home.path())?;
    ClaudeActivity.load(fixture.home.path())?;
    Ok(())
}

#[test]
fn concurrent_delegations_wait_for_an_idle_session_in_order() -> io::Result<()> {
    let fixture = Fixture::new(true)?;
    let replies: Vec<_> = ["um", "dois", "três"]
        .into_iter()
        .map(|body| {
            let target = Box::new(fixture.target());
            let handle = std::thread::spawn(move || target.send("Ana", body, None));
            // Distinct ticket timestamps make the order deterministic.
            std::thread::sleep(Duration::from_millis(60));
            handle
        })
        .collect();
    for (handle, body) in replies.into_iter().zip(["um", "dois", "três"]) {
        assert_eq!(handle.join().unwrap()?, [format!("ok: {body}")]);
    }
    // Never two prompts in flight: every submit is followed by its stop.
    let names: Vec<_> = read_events(fixture.host.dir())
        .into_iter()
        .map(|event| event.event)
        .collect();
    assert_eq!(names, ["UserPromptSubmit", "Stop"].repeat(3));
    Ok(())
}

#[test]
fn a_message_the_session_never_accepts_fails_and_is_withdrawn() -> io::Result<()> {
    let fixture = Fixture::new(false)?;
    let mut target = fixture.target();
    target.timing.accept_wait = Duration::from_millis(500);
    let error = Box::new(target).send("Ana", "oi", None).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(error.to_string().contains("não aceitou"));
    // Give the worker a moment, then confirm nothing was left to type later.
    std::thread::sleep(Duration::from_millis(400));
    assert!(fixture.host.take_terminal_input().is_empty());
    Ok(())
}

#[test]
fn a_queued_delegation_can_be_cancelled_before_it_is_sent() -> io::Result<()> {
    let fixture = Fixture::new(false)?;
    // The session is mid-turn.
    record_hook(
        fixture.host.dir(),
        &hook("UserPromptSubmit", json!({"prompt": "x"})),
        now_ms(),
    )?;
    let control = Arc::new(crate::mcp::DelegationControl::new());
    let handle = std::thread::spawn({
        let (target, control) = (Box::new(fixture.target()), control.clone());
        move || target.send("Ana", "oi", Some(&control))
    });
    std::thread::sleep(Duration::from_millis(300));
    control.cancel()?;
    let error = handle.join().unwrap().unwrap_err();
    assert!(error.to_string().contains("cancelada"));
    assert!(fixture.host.take_terminal_input().is_empty());
    Ok(())
}

#[test]
fn a_closed_session_cannot_receive_delegations() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let error = ClaudeDelegation.capture(home.path()).err().unwrap();
    assert!(error.to_string().contains("não tem uma sessão"));
    assert!(ClaudeActivity.load(home.path()).is_err());
    Ok(())
}

#[test]
fn dropping_the_host_removes_the_live_directory() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let host = LiveHost::start(home.path(), Path::new("/opt/angelos"), "c", None)?;
    assert!(live_dir(home.path()).join("settings.json").is_file());
    assert!(live_dir(home.path()).join("mcp.json").is_file());
    drop(host);
    assert!(!live_dir(home.path()).exists());
    Ok(())
}

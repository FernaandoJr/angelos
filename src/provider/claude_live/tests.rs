use super::*;

fn hook(id: Uuid, cwd: &Path, extra: Value) -> Hook {
    let mut payload = json!({"session_id": id, "cwd": cwd});
    payload
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    serde_json::from_value(payload).unwrap()
}

#[test]
fn hooks_invoke_the_exact_executable_without_a_shell() {
    let executable = Path::new("/opt/Agent files/Angelos 'preview'");
    let settings = settings_json(executable);
    for event in EVENTS {
        let hook = &settings["hooks"][event][0]["hooks"][0];
        assert_eq!(hook["command"], json!(executable));
        assert_eq!(hook["args"], json!(["agent", "hook", "claude"]));
    }
    let mcp = mcp_config_json(executable, Path::new("/profiles/claude"));
    assert_eq!(mcp["mcpServers"]["angelos"]["command"], json!(executable));
    assert_eq!(
        mcp["mcpServers"]["angelos"]["env"]["ANGELOS_AGENT"],
        "/profiles/claude"
    );
}

#[test]
fn activity_ignores_other_conversations_and_marks_interruptions() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let cwd = home.path();
    let binding = cwd.join("last");
    let id = Uuid::new_v4();
    let host = LiveHost::start(cwd, Path::new("angelos"), id, binding.clone(), cwd)?;
    record_hook(
        host.dir(),
        hook(id, cwd, json!({"hook_event_name":"SessionStart"})),
    )?;
    assert_eq!(fs::read_to_string(&binding)?, id.to_string());
    record_hook(
        host.dir(),
        hook(
            id,
            cwd,
            json!({"hook_event_name":"UserPromptSubmit", "prompt":"test"}),
        ),
    )?;
    record_hook(
        host.dir(),
        hook(
            Uuid::new_v4(),
            cwd,
            json!({"hook_event_name":"Stop", "last_assistant_message":"other"}),
        ),
    )?;
    assert!(read_snapshot(host.dir())?.status == TurnStatus::Working);
    record_hook(
        host.dir(),
        hook(id, cwd, json!({"hook_event_name":"Interrupt"})),
    )?;
    assert!(read_snapshot(host.dir())?.status == TurnStatus::Idle);
    record_hook(
        host.dir(),
        hook(
            id,
            cwd,
            json!({"hook_event_name":"UserPromptSubmit", "prompt":"next"}),
        ),
    )?;
    record_hook(
        host.dir(),
        hook(
            id,
            cwd,
            json!({"hook_event_name":"Stop", "last_assistant_message":"answer"}),
        ),
    )?;
    let snapshot = read_snapshot(host.dir())?;
    assert!(snapshot.status == TurnStatus::Completed);
    let snapshot = fs::read_to_string(host.dir().join(SNAPSHOT))?;
    assert!(
        serde_json::from_str::<Value>(&snapshot)?
            .get("turns")
            .is_none()
    );
    assert!(!snapshot.contains("answer"));
    assert_eq!(active_dir(cwd)?, host.dir());
    drop(host);
    assert!(active_dir(cwd).is_err());
    let resumed = LiveHost::start(cwd, Path::new("angelos"), id, binding.clone(), cwd)?;
    assert!(resumed.turn_status() == TurnStatus::Completed);
    drop(resumed);
    let fresh = LiveHost::start(cwd, Path::new("angelos"), Uuid::new_v4(), binding, cwd)?;
    assert!(fresh.turn_status() == TurnStatus::Idle);
    Ok(())
}

#[test]
fn a_session_start_in_another_checkout_cannot_replace_the_binding() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let other = tempfile::tempdir()?;
    let cwd = home.path();
    let binding = cwd.join("last");
    let id = Uuid::new_v4();
    let host = LiveHost::start(cwd, Path::new("angelos"), id, binding.clone(), cwd)?;
    record_hook(
        host.dir(),
        hook(id, cwd, json!({"hook_event_name":"SessionStart"})),
    )?;
    record_hook(
        host.dir(),
        hook(
            Uuid::new_v4(),
            other.path(),
            json!({"hook_event_name":"SessionStart"}),
        ),
    )?;
    assert_eq!(fs::read_to_string(binding)?, id.to_string());
    Ok(())
}

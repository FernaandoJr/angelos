use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    process::{Command, Stdio},
    time::Duration,
};

#[test]
fn project_discovery_returns_stable_ids_without_local_paths()
-> Result<(), Box<dyn std::error::Error>> {
    assert_project_discovery(false)
}

#[test]
fn preview_mcp_uses_its_own_catalog_and_logs() -> Result<(), Box<dyn std::error::Error>> {
    assert_project_discovery(true)
}

fn assert_project_discovery(preview: bool) -> Result<(), Box<dyn std::error::Error>> {
    let fixture = tempfile::tempdir()?;
    let (variable, app_dir) = if cfg!(windows) {
        ("LOCALAPPDATA", "Angelos")
    } else {
        ("XDG_DATA_HOME", "angelos")
    };
    let default_data = fixture.path().join(app_dir);
    let data = if preview {
        fixture.path().join("preview").join(app_dir)
    } else {
        default_data.clone()
    };
    let home = data.join("accounts").join("sender");
    fs::create_dir_all(&home)?;
    fs::write(
        home.join("account.json"),
        json!({"name": "Sender", "home": home, "provider": "codex"}).to_string(),
    )?;
    let backend = uuid::Uuid::new_v4();
    let frontend = uuid::Uuid::new_v4();
    let chat = uuid::Uuid::new_v4();
    let peer = uuid::Uuid::new_v4();
    let worktree = uuid::Uuid::new_v4();
    fs::write(data.join("projects.json"), json!({
        "version": 1,
        "projects": [
            {"id": backend, "name": "Backend", "primary_checkout": "/private/backend", "common_dir": "/private/backend/.git"},
            {"id": frontend, "name": "Frontend", "primary_checkout": "/private/frontend", "common_dir": "/private/frontend/.git"}
        ]
    }).to_string())?;
    fs::write(data.join("project-sessions.json"), json!({
        "selected_project": backend,
        "projects": {(backend.to_string()): {
            "chats": {
                (chat.to_string()): {"account": "sender", "enabled": true, "worktree": worktree, "thread": "current"},
                (peer.to_string()): {"account": "peer", "enabled": true, "worktree": worktree}
            },
            "tabs": []
        }}
    }).to_string())?;
    let managed = data.join("worktrees").join(backend.to_string());
    fs::create_dir_all(&managed)?;
    fs::write(
        managed.join(format!("{worktree}.json")),
        json!({
            "id": worktree,
            "path": managed.join(worktree.to_string()),
            "branch": "refs/heads/topic",
            "phase": "ready"
        })
        .to_string(),
    )?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_angelos"));
    command.env_remove("ANGELOS_PREVIEW_DATA");
    if preview {
        command.env("ANGELOS_PREVIEW_DATA", &data);
    }
    let mut child = command
        .args(["agent", "serve"])
        .env(variable, fixture.path())
        .env("ANGELOS_AGENT", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    writeln!(
        input,
        "{}",
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "list_projects", "arguments": {"query": "BACK"}}
        })
    )?;
    writeln!(
        input,
        "{}",
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {"name": "list_agents", "arguments": {"project_id": backend}}
        })
    )?;
    writeln!(
        input,
        "{}",
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {"name": "list_worktrees", "arguments": {"project_id": backend}}
        })
    )?;
    drop(input);
    let output = child.wait_with_output()?;
    assert!(output.status.success());
    assert!(data.join("logs").is_dir());
    if preview {
        assert!(!default_data.exists());
    }
    let stdout = std::str::from_utf8(&output.stdout)?;
    let mut lines = stdout.lines();
    let response: Value = serde_json::from_str(lines.next().unwrap())?;
    assert_ne!(response["result"]["isError"], true, "{response}");
    let rows: Value =
        serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap())?;
    assert_eq!(
        rows,
        json!([{"project_id": backend, "name": "Backend", "chat_count": 2}])
    );
    let response: Value = serde_json::from_str(lines.next().unwrap())?;
    assert_ne!(response["result"]["isError"], true, "{response}");
    let rows: Value =
        serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap())?;
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["chat_id"], json!(chat));
    assert_eq!(rows[0]["project_id"], json!(backend));
    assert_eq!(rows[0]["available"], false);
    let response: Value = serde_json::from_str(lines.next().unwrap())?;
    assert_ne!(response["result"]["isError"], true, "{response}");
    let rows: Value =
        serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap())?;
    assert_eq!(rows[0]["worktree_id"], json!(worktree));
    assert_eq!(rows[0]["shared"], true);
    assert_eq!(rows[0]["path_present"], false);
    assert!(rows[0].get("path").is_none());
    Ok(())
}

#[test]
fn delegation_uses_the_discovered_conversation() -> Result<(), Box<dyn std::error::Error>> {
    check_delegation("codex", false)
}

#[test]
fn claude_can_delegate_to_codex_and_is_reported_as_unavailable_for_inbound_tasks()
-> Result<(), Box<dyn std::error::Error>> {
    check_delegation("claude", false)
}

#[test]
fn opencode_can_delegate_to_codex_over_angelos_mcp() -> Result<(), Box<dyn std::error::Error>> {
    check_delegation("opencode", false)
}

#[test]
fn grok_can_delegate_to_codex_over_angelos_mcp() -> Result<(), Box<dyn std::error::Error>> {
    check_delegation("grok-build", false)
}

#[test]
fn copilot_can_delegate_to_codex_over_angelos_mcp() -> Result<(), Box<dyn std::error::Error>> {
    check_delegation("github-copilot", false)
}

#[test]
fn copilot_mcp_reports_live_session_tokens_without_account_limits()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = tempfile::tempdir()?;
    let home = fixture
        .path()
        .join(if cfg!(windows) { "Angelos" } else { "angelos" })
        .join("accounts")
        .join("copilot");
    let id = uuid::Uuid::new_v4().to_string();
    let session = home.join("session-state").join(&id);
    fs::create_dir_all(&session)?;
    fs::write(
        home.join("account.json"),
        json!({
            "name": "Copilot fixture", "home": home, "provider": "github-copilot"
        })
        .to_string(),
    )?;
    fs::write(home.join("angelos-copilot-active-session"), &id)?;
    fs::write(
        session.join("events.jsonl"),
        json!({
            "type": "session.usage_record",
            "data": {"usage": {"inputTokens": 21, "outputTokens": 4, "cacheReadTokens": 6}}
        })
        .to_string(),
    )?;
    let lock = fs::File::create(home.join("angelos-session.lock"))?;
    lock.try_lock()?;
    let observer = home.with_file_name("observer");
    fs::create_dir(&observer)?;
    fs::write(
        observer.join("account.json"),
        json!({
            "name": "Observer", "home": observer, "provider": "codex"
        })
        .to_string(),
    )?;
    let data_variable = if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "XDG_DATA_HOME"
    };
    let mut child = Command::new(env!("CARGO_BIN_EXE_angelos"))
        .args(["agent", "serve"])
        .env(data_variable, fixture.path())
        .env("ANGELOS_AGENT", home.parent().unwrap().join("./copilot"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    writeln!(
        input,
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":"get_usage","arguments":{"scope":"self"}}})
    )?;
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    output.read_line(&mut line)?;
    drop(input);
    assert!(child.wait()?.success());
    let response: Value = serde_json::from_str(&line)?;
    assert_ne!(response["result"]["isError"], true, "{response}");
    let report: Value =
        serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap())?;
    let row = &report["profiles"][0];
    assert_eq!(report["profiles"].as_array().unwrap().len(), 1);
    assert_eq!(row["is_self"], true);
    assert_eq!(row["session_open"], true);
    assert_eq!(row["thread_id"], id);
    assert_eq!(row["conversation_tokens"]["total"]["totalTokens"], 25);
    assert!(row["limits"].is_null());
    let mut child = Command::new(env!("CARGO_BIN_EXE_angelos"))
        .args(["agent", "serve"])
        .env(data_variable, fixture.path())
        .env("ANGELOS_AGENT", &observer)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    writeln!(
        child.stdin.take().unwrap(),
        "{}",
        json!({
            "jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_agents"}
        })
    )?;
    let output = child.wait_with_output()?;
    let reply: Value = serde_json::from_slice(&output.stdout)?;
    let report: Value =
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap())?;
    assert_eq!(report[0]["thread_id"], id);
    assert_eq!(report[0]["available"], false);
    assert_eq!(report[0]["can_use_angelos_mcp"], true);
    assert!(report[0]["unavailable_reason"].is_string());
    Ok(())
}

#[test]
fn project_delegation_reaches_the_exact_chat_with_the_same_account()
-> Result<(), Box<dyn std::error::Error>> {
    check_delegation("codex", true)
}

fn check_delegation(
    sender_provider: &str,
    project_scope: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    check_project_delegation(sender_provider, project_scope, false)
}

#[test]
fn folder_project_delegation_uses_the_bound_chat_without_git()
-> Result<(), Box<dyn std::error::Error>> {
    check_project_delegation("codex", true, true)
}

fn check_project_delegation(
    sender_provider: &str,
    project_scope: bool,
    folder: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let fixture = tempfile::tempdir()?;
    let data = fixture
        .path()
        .join(if cfg!(windows) { "Angelos" } else { "angelos" });
    let accounts = data.join("accounts");
    let sender = accounts.join("sender");
    let receiver = accounts.join("receiver");
    let claude_target = accounts.join("z-claude");
    for (home, provider) in [
        (&sender, sender_provider),
        (&receiver, "codex"),
        (&claude_target, "claude"),
    ] {
        fs::create_dir_all(home)?;
        fs::write(
            home.join("account.json"),
            json!({"name":home.file_name().unwrap().to_str(), "home":home, "provider": provider})
                .to_string(),
        )?;
    }
    let repo = fixture.path().join("repo");
    if folder {
        fs::create_dir(&repo)?;
    } else {
        assert!(
            Command::new("git")
                .args(["init", "-q", "-b", "topic"])
                .arg(&repo)
                .status()?
                .success()
        );
    }
    let root = repo.canonicalize()?;
    let source_project = uuid::Uuid::new_v4();
    let peer_project = uuid::Uuid::new_v4();
    let source_chat = uuid::Uuid::new_v4();
    let peer_chat = uuid::Uuid::new_v4();
    let other_chat = uuid::Uuid::new_v4();
    let worktree = uuid::Uuid::new_v4();
    if project_scope {
        fs::write(data.join("projects.json"), json!({
            "version": 1,
            "projects": [
                {"id": source_project, "name": "Backend", "primary_checkout": "/unused", "common_dir": "/unused/.git"},
                {"id": peer_project, "name": "Frontend", "primary_checkout": root, "folder_backed": folder, "common_dir": (!folder).then(|| root.join(".git"))}
            ]
        }).to_string())?;
        fs::write(data.join("project-sessions.json"), json!({
            "projects": {
                (source_project.to_string()): {"chats": {
                    (source_chat.to_string()): {"account": "receiver", "enabled": true},
                    (other_chat.to_string()): {"account": "receiver", "enabled": true}
                }, "tabs": []},
                (peer_project.to_string()): {"chats": {
                    (peer_chat.to_string()): {"account": "receiver", "enabled": true, "worktree": (!folder).then_some(worktree)}
                }, "tabs": []}
            }
        }).to_string())?;
        if !folder {
            let managed = data.join("worktrees").join(peer_project.to_string());
            fs::create_dir_all(&managed)?;
            fs::write(
                managed.join(format!("{worktree}.json")),
                json!({
                    "id": worktree, "path": root, "branch": "refs/heads/topic", "phase": "ready"
                })
                .to_string(),
            )?;
        }
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let token = receiver.join("token");
    fs::write(&token, "fixture")?;
    fs::write(receiver.join("active-thread"), "current")?;
    fs::write(
        if project_scope {
            receiver.join(format!("angelos-live-{peer_chat}.json"))
        } else {
            receiver.join("angelos-live.json")
        },
        json!({
            "address":format!("ws://{}",listener.local_addr()?), "token_file":token,
            "checkout":{"root":root,"git_dir":(!folder).then(|| root.join(".git"))},
            "workspace_session": project_scope.then_some(peer_chat)
        })
        .to_string(),
    )?;
    fs::write(receiver.join("angelos-token-usage.json"), json!({
        "current": {"total":{"inputTokens":12,"cachedInputTokens":4,"outputTokens":8,"reasoningOutputTokens":2,"totalTokens":20},
                    "last":{"inputTokens":6,"cachedInputTokens":2,"outputTokens":4,"reasoningOutputTokens":1,"totalTokens":10},
                    "modelContextWindow":128000}
    }).to_string())?;
    let switched_during_refresh = sender_provider == "opencode";
    let active_thread = receiver.join("active-thread");
    let thread_to_switch = active_thread.clone();
    let server = std::thread::spawn(move || {
        for _ in 0..3 {
            let (socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut ws = tungstenite::accept(socket).unwrap();
            loop {
                let request: Value =
                    serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
                let method = request["method"].as_str().unwrap();
                if switched_during_refresh && method == "account/rateLimits/read" {
                    fs::write(&thread_to_switch, "switched").unwrap();
                }
                let reply = match method {
                    "initialize" => json!({}),
                    "initialized" => continue,
                    "account/rateLimits/read" => json!({"rateLimitsByLimitId":{
                        "codex":{"primary":{"usedPercent":28,"windowDurationMins":300,"resetsAt":4102444800u64},
                                 "secondary":{"usedPercent":56,"windowDurationMins":10080,"resetsAt":4102444800u64}},
                        "other":{"primary":{"usedPercent":9,"windowDurationMins":300}}
                    }}),
                    "thread/read" => json!({"thread":{"cwd":root,"status":{"type":"idle"}}}),
                    "turn/start" => {
                        assert_eq!(request["params"]["threadId"], "current");
                        assert!(
                            request["params"]["input"][0]["text"]
                                .as_str()
                                .unwrap()
                                .contains("ping")
                        );
                        json!({"turn":{"id":"turn"}})
                    }
                    "thread/turns/list" => {
                        json!({"data":[{"id":"turn","status":"completed","items":[{"type":"agentMessage","text":"pong"}]}]})
                    }
                    _ => panic!("unexpected method {method}"),
                };
                ws.send(tungstenite::Message::Text(
                    json!({"id":request["id"],"result":reply})
                        .to_string()
                        .into(),
                ))
                .unwrap();
                if matches!(method, "thread/turns/list" | "account/rateLimits/read") {
                    break;
                }
            }
        }
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_angelos"))
        .args(["agent", "serve"])
        .env("LOCALAPPDATA", fixture.path())
        .env("XDG_DATA_HOME", fixture.path())
        .env(
            "ANGELOS_AGENT",
            if project_scope { &receiver } else { &sender },
        )
        .env(
            "ANGELOS_PROJECT_CHAT",
            if project_scope {
                source_chat.to_string()
            } else {
                String::new()
            },
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut input = child.stdin.take().unwrap();
    let mut call = |name: &str, arguments: Value| -> Value {
        writeln!(input,"{}",json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}})).unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        let result = &reply["result"];
        if result["isError"] == true {
            return result.clone();
        }
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let usage = call("get_usage", json!({}));
    let own = &usage["profiles"][0];
    if project_scope {
        assert_eq!(own["agent"], "receiver");
        assert_eq!(own["is_self"], true);
        assert_eq!(own["session_open"], true);
        assert!(
            own["thread_id"].is_null(),
            "must not return the sibling chat"
        );
        assert!(own["conversation_tokens"].is_null());
        assert_eq!(
            own["limits"]["groups"][0]["windows"][0]["remaining_percent"],
            72
        );
    } else {
        assert_eq!(own["agent"], "sender");
        assert_eq!(own["is_self"], true);
        assert!(own["limits"].is_null());
        let usage_supported = matches!(
            sender_provider,
            "codex" | "grok-build" | "github-copilot" | "opencode"
        );
        assert_eq!(own["usage_supported"], usage_supported, "{own}");
        if usage_supported {
            assert_eq!(
                own["refresh_failed"],
                matches!(sender_provider, "codex" | "grok-build")
            );
        } else {
            assert!(own["unavailable_reason"].is_string());
        }
        assert_eq!(usage["profiles"][2]["usage_supported"], false);
        let other = &usage["profiles"][1];
        assert_eq!(other["agent"], "receiver");
        if switched_during_refresh {
            assert_eq!(other["thread_id"], "switched");
            assert!(other["conversation_tokens"].is_null());
            fs::write(active_thread, "current")?;
        } else {
            assert_eq!(other["thread_id"], "current");
            assert_eq!(other["conversation_tokens"]["total"]["totalTokens"], 20);
        }
        assert_eq!(other["limits"]["stale"], false);
        assert_eq!(
            other["limits"]["groups"][0]["windows"][0]["remaining_percent"],
            72
        );
        assert_eq!(
            other["limits"]["groups"][0]["windows"][1]["duration_minutes"],
            10080
        );
        assert_eq!(other["limits"]["groups"][1]["limit_id"], "other");
    }
    let own = call("get_usage", json!({"scope":"self","refresh":false}));
    assert_eq!(own["profiles"].as_array().unwrap().len(), 1);
    assert_eq!(own["profiles"][0]["is_self"], true);
    let agents = call("list_agents", json!({}));
    let (selector, thread) = if project_scope {
        assert_eq!(agents.as_array().unwrap().len(), 2);
        assert!(
            agents
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["project_id"] == json!(source_project))
        );
        assert_eq!(
            call(
                "send_to_agent",
                json!({"agent": "receiver", "message": "ping"})
            )["isError"],
            true
        );
        assert_eq!(
            call(
                "send_to_agent",
                json!({"chat_id": source_chat, "message": "ping"})
            )["isError"],
            true
        );
        let target = call("get_agent", json!({"chat_id": peer_chat}));
        assert_eq!(target["available"], true, "{target}");
        assert_eq!(target["project_id"], json!(peer_project));
        if folder {
            assert!(target["worktree_id"].is_null());
            assert!(target["branch"].is_null());
            assert_eq!(
                call("list_worktrees", json!({"project_id": peer_project})),
                json!([])
            );
        }
        (json!({"chat_id": peer_chat}), target["thread_id"].clone())
    } else {
        assert_eq!(agents[0]["branch"], "topic");
        assert_eq!(agents[0]["agent"], "receiver");
        assert_eq!(agents[0]["thread_id"], "current");
        assert_eq!(agents[1]["agent"], "z-claude");
        assert_eq!(agents[1]["can_use_angelos_mcp"], true);
        assert_eq!(agents[1]["available"], false);
        assert!(agents[1]["unavailable_reason"].is_string());
        assert_eq!(
            call(
                "send_to_agent",
                json!({"agent":"z-claude", "message":"test"})
            )["isError"],
            true
        );
        (json!({"agent": "receiver"}), agents[0]["thread_id"].clone())
    };
    for tool in ["send_to_agent", "queue_delegation"] {
        let mut args = selector.clone();
        args["message"] = json!("ping");
        args["thread_id"] = json!("old");
        assert_eq!(call(tool, args.clone())["isError"], true);
        args["thread_id"] = thread.clone();
        let desktop = if project_scope && tool == "send_to_agent" {
            let endpoint = receiver.join(format!("angelos-live-{peer_chat}.json"));
            let saved_endpoint = fs::read(&endpoint)?;
            fs::remove_file(&endpoint)?;
            assert_eq!(call(tool, args.clone())["isError"], true);
            args["open_if_closed"] = json!(true);
            // Stand in for the desktop. Publish the endpoint only after the MCP requests activation.
            let inbox = data.join("chat-open-requests");
            Some(std::thread::spawn(move || {
                let deadline = std::time::Instant::now() + Duration::from_secs(5);
                loop {
                    let request = fs::read_dir(&inbox)
                        .into_iter()
                        .flatten()
                        .filter_map(Result::ok)
                        .find_map(|entry| fs::read(entry.path().join("request.json")).ok());
                    if let Some(request) = request {
                        let request: Value = serde_json::from_slice(&request).unwrap();
                        assert_eq!(request["project"], json!(peer_project));
                        assert_eq!(request["chat"], json!(peer_chat));
                        assert_eq!(request["account"], "receiver");
                        fs::write(endpoint, saved_endpoint).unwrap();
                        break;
                    }
                    assert!(
                        std::time::Instant::now() < deadline,
                        "no activation request"
                    );
                    std::thread::sleep(Duration::from_millis(20));
                }
            }))
        } else {
            None
        };
        let mut result = call(tool, args);
        if let Some(desktop) = desktop {
            desktop.join().unwrap();
            assert_eq!(fs::read_dir(data.join("chat-open-requests"))?.count(), 0);
        }
        for _ in 0..100 {
            if result.get("delegation_id").is_none() || result["status"] == "completed" {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            result = call(
                "delegation_status",
                json!({"delegation_id": result["delegation_id"]}),
            );
        }
        assert_eq!(result["messages"], json!(["pong"]), "{result}");
    }
    if project_scope {
        let catalog = data.join("projects.json");
        let mut project_catalog: Value = serde_json::from_slice(&fs::read(&catalog)?)?;
        project_catalog["projects"][0]["hidden"] = json!(true);
        fs::write(catalog, project_catalog.to_string())?;
        let result = call("list_agents", json!({}));
        assert_eq!(result["isError"], true);
        assert!(
            result["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("caller project chat")
        );
    }
    drop(input);
    assert!(child.wait()?.success());
    server.join().unwrap();
    Ok(())
}

#[test]
fn theme_tools_stage_a_validated_draft_without_touching_workspace_settings()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = tempfile::tempdir()?;
    let data = fixture
        .path()
        .join(if cfg!(windows) { "Angelos" } else { "angelos" });
    let home = data.join("accounts").join("theme-agent");
    fs::create_dir_all(&home)?;
    fs::write(
        home.join("account.json"),
        json!({"name":"Designer","home":home,"provider":"codex"}).to_string(),
    )?;
    let workspace = data.join("accounts").join("workspace.json");
    fs::write(&workspace, r#"{"appearance":"dark"}"#)?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_angelos"))
        .args(["agent", "serve"])
        .env(
            if cfg!(windows) {
                "LOCALAPPDATA"
            } else {
                "XDG_DATA_HOME"
            },
            fixture.path(),
        )
        .env("ANGELOS_AGENT", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut exchange = |id, method, params: Value| -> Result<Value, Box<dyn std::error::Error>> {
        writeln!(
            input,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
        )?;
        input.flush()?;
        let mut line = String::new();
        output.read_line(&mut line)?;
        Ok(serde_json::from_str::<Value>(&line)?["result"].clone())
    };
    let listing = exchange(1, "tools/list", json!({}))?;
    assert!(
        listing["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "propose_theme")
    );
    let result = exchange(
        2,
        "tools/call",
        json!({"name":"get_theme_context","arguments":{}}),
    )?;
    let context: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap())?;
    assert_eq!(context["bases"].as_array().unwrap().len(), 3);
    assert_eq!(context["tokens"]["chrome"], "Sidebar and title bar");
    let reject = exchange(
        3,
        "tools/call",
        json!({"name":"propose_theme","arguments":{"theme":{
            "version":1,"name":"Paper","base":"light","terminal":{"ansi":["#FFFFFF"]}
        }}}),
    )?;
    assert_eq!(reject["isError"], true);
    let result = exchange(
        4,
        "tools/call",
        json!({"name":"propose_theme","arguments":{"theme":{
            "version":1,"name":"Paper","base":"light","colors":{"text":"#EDE8DF","canvas":"#EDE8DF"}
        }}}),
    )?;
    assert_ne!(result["isError"], true, "{result}");
    let response: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap())?;
    assert_eq!(response["state"], "awaiting_review");
    assert!(
        response["contrast_warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning["foreground"] == "text" && warning["background"] == "canvas")
    );
    let inbox = data.join("theme-inbox");
    assert_eq!(fs::read_dir(&inbox)?.count(), 1);
    let record = inbox.join(format!(
        "proposal-{}.json",
        response["proposal_id"].as_str().unwrap()
    ));
    let proposal: Value = serde_json::from_slice(&fs::read(record)?)?;
    assert_eq!(proposal["theme"]["name"], "Paper");
    assert_eq!(fs::read_to_string(&workspace)?, r#"{"appearance":"dark"}"#);
    drop(input);
    assert!(child.wait()?.success());
    Ok(())
}

#[test]
fn get_usage_refreshes_rotation_threshold_and_waits_for_desktop_evaluation()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = tempfile::tempdir()?;
    let (variable, app_dir) = if cfg!(windows) {
        ("LOCALAPPDATA", "Angelos")
    } else {
        ("XDG_DATA_HOME", "angelos")
    };
    let data = fixture.path().join(app_dir);
    let accounts = data.join("accounts");
    let home = accounts.join("source");
    fs::create_dir_all(&home)?;
    fs::write(
        home.join("account.json"),
        json!({
            "name":"Source", "home":home, "provider":"codex"
        })
        .to_string(),
    )?;
    fs::write(accounts.join("workspace.json"), json!({
        "account_rotation":{"codex":{"enabled":true, "queue":["source","reserve"], "remaining":25}}
    }).to_string())?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let snapshot = move |used| {
        json!({
            "primary":{"usedPercent":used,"windowDurationMins":300,"resetsAt":now+3600}
        })
    };
    let cache = home.join("angelos-rate-limits.json");
    fs::write(
        &cache,
        json!({"observed_at":now,"pair":snapshot(74)}).to_string(),
    )?;

    let provider = TcpListener::bind(("127.0.0.1", 0))?;
    let desktop = TcpListener::bind(("127.0.0.1", 0))?;
    let desktop_token = uuid::Uuid::new_v4();
    let token_path = home.join("token");
    fs::write(&token_path, "fixture")?;
    fs::write(home.join("active-thread"), "current")?;
    fs::write(
        home.join("angelos-live.json"),
        json!({
            "address":format!("ws://{}",provider.local_addr()?), "token_file":token_path
        })
        .to_string(),
    )?;
    fs::write(
        data.join("account-rotation-endpoint.json"),
        json!({
            "address":desktop.local_addr()?.to_string(), "token":desktop_token
        })
        .to_string(),
    )?;

    let provider_worker = std::thread::spawn(move || {
        let (stream, _) = provider.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut ws = tungstenite::accept(stream).unwrap();
        loop {
            let request: Value =
                serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
            let result = match request["method"].as_str().unwrap() {
                "initialize" => json!({}),
                "initialized" => continue,
                "account/rateLimits/read" => json!({"rateLimits":snapshot(75)}),
                method => panic!("unexpected provider request: {method}"),
            };
            ws.send(tungstenite::Message::Text(
                json!({"id":request["id"],"result":result})
                    .to_string()
                    .into(),
            ))
            .unwrap();
            if request["method"] == "account/rateLimits/read" {
                break;
            }
        }
    });
    let desktop_worker = std::thread::spawn(move || {
        let (mut stream, _) = desktop.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        let request: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(request["account"], "source");
        assert_eq!(request["token"], desktop_token.to_string());
        let saved: Value = serde_json::from_slice(&fs::read(cache).unwrap()).unwrap();
        assert_eq!(saved["pair"]["primary"]["usedPercent"], 75);
        writeln!(
            stream,
            "{}",
            json!({"chats":[{"status":"waiting_for_turn"}]})
        )
        .unwrap();
    });

    let mut child = Command::new(env!("CARGO_BIN_EXE_angelos"))
        .args(["agent", "serve"])
        .env(variable, fixture.path())
        .env("ANGELOS_AGENT", &home)
        .env_remove("ANGELOS_PROJECT_CHAT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    for (refresh, remaining) in [(false, 26), (true, 25)] {
        writeln!(
            input,
            "{}",
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                "name":"get_usage","arguments":{"scope":"self","refresh":refresh}
            }})
        )?;
        let mut line = String::new();
        output.read_line(&mut line)?;
        let packet: Value = serde_json::from_str(&line)?;
        let result = &packet["result"];
        assert!(result.get("isError").is_none(), "{result}");
        let report: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap())?;
        assert_eq!(
            report["profiles"][0]["limits"]["groups"][0]["windows"][0]["remaining_percent"],
            remaining
        );
        if refresh {
            assert_eq!(
                report["rotation"][0]["evaluation"]["chats"][0]["status"],
                "waiting_for_turn"
            );
        } else {
            assert!(report.get("rotation").is_none());
        }
    }
    drop(input);
    assert!(child.wait()?.success());
    provider_worker.join().unwrap();
    desktop_worker.join().unwrap();
    Ok(())
}

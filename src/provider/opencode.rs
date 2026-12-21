//! OpenCode 1.x terminal sessions attached to a profile-local server.

use std::{io, path::Path, process::Command};

use gpui_terminal::PtyCommand;
use serde_json::json;

use super::{acp, isolated_home, *};

mod server;
mod terminal;

const PROGRAM: &str = if cfg!(windows) {
    "opencode.exe"
} else {
    "opencode"
};
const ID: ProviderId = ProviderId::from_static("opencode");

pub(super) struct OpenCode;

impl ProviderAdapter for OpenCode {
    fn metadata(&self) -> &'static ProviderMetadata {
        static METADATA: ProviderMetadata = ProviderMetadata {
            id: ID,
            name: "OpenCode",
            description_key: "opencodeDescription",
            icon_path: "icons/angelos-opencode.svg",
            icon_bytes: Some(include_bytes!("../../assets/opencode.svg")),
            executable: PROGRAM,
            documentation: Some("https://opencode.ai/docs/providers/"),
            setup: Some("https://opencode.ai/docs/#install"),
        };
        &METADATA
    }

    fn support(&self, capability: Capability) -> Support {
        match capability {
            Capability::ResumeConversation | Capability::McpTools | Capability::Usage => {
                Support::Supported
            }
            Capability::SignIn => Support::Unsupported("opencodeConnect"),
            Capability::AutomaticUsageWindow => Support::Unsupported("opencodeNoUsage"),
            Capability::Delegation => Support::Supported,
            Capability::Activity | Capability::ListConversations => {
                Support::Unsupported("opencodeHistoryInCli")
            }
        }
    }

    fn login_state(&self, _home: &Path) -> io::Result<LoginState> {
        Err(self.unsupported(Capability::SignIn).into())
    }

    fn interactive_terminal(&self, home: &Path, program: &Path) -> PtyCommand {
        profile_terminal(program, home)
    }

    fn usage(&self) -> Option<&dyn UsageSource> {
        Some(self)
    }

    fn delegation(&self) -> Option<&dyn DelegationEndpoint> {
        Some(self)
    }

    fn start_session(
        &self,
        request: SessionRequest<'_>,
        program: &Path,
    ) -> io::Result<Box<dyn AgentSession>> {
        start_managed_session(request, program, &crate::platform::data_dir()?)
    }
}

fn start_managed_session(
    request: SessionRequest<'_>,
    program: &Path,
    data: &Path,
) -> io::Result<Box<dyn AgentSession>> {
    let home = &request.account.home;
    let mut command = profile_command(program, home);
    let project_chat = request.checkout.as_ref().map(|checkout| checkout.id);
    let mcp = mcp_configuration(request.executable, home, data)?;
    let mcp = if let Some(chat) = project_chat {
        let mut config: serde_json::Value = serde_json::from_str(&mcp)?;
        config["mcp"]["angelos"]["environment"]["ANGELOS_PROJECT_CHAT"] = json!(chat);
        config.to_string()
    } else {
        mcp
    };
    command.env("OPENCODE_CONFIG_CONTENT", mcp);
    let permissions = match request.permission_mode {
        crate::accounts::AgentPermissionMode::Ask => r#"{"*":"ask"}"#,
        crate::accounts::AgentPermissionMode::Yolo => r#"{"*":"allow"}"#,
    };
    command.env("OPENCODE_PERMISSION", permissions);
    acp::session::open_bound(request, |cwd, saved| {
        let server = server::Server::start(command, cwd)?;
        let (id, directory) = server.session(cwd, saved)?;
        let terminal = isolated_terminal(program, home)
            .arg("attach")
            .arg(&server.url)
            .arg("--dir")
            .arg(cwd)
            .arg("--session")
            .arg(&id)
            .cwd(cwd);
        let (terminal, session) = terminal::Terminal::attach(
            home,
            server,
            terminal,
            &directory,
            project_chat.map(|chat| (chat, cwd)),
        )?;
        Ok((id, terminal, session))
    })
}
fn opencode_environment() -> [(&'static str, &'static str); 3] {
    [
        ("OPENCODE_DISABLE_AUTOUPDATE", "1"),
        ("OPENCODE_DISABLE_PROJECT_CONFIG", "1"),
        ("OPENCODE_DISABLE_CLAUDE_CODE", "1"),
    ]
}

fn profile_command(program: &Path, home: &Path) -> Command {
    let mut command = isolated_home::command(program, home);
    command.envs(opencode_environment());
    command
}

fn profile_terminal(program: &Path, home: &Path) -> PtyCommand {
    isolated_terminal(program, home).arg("--pure")
}

fn isolated_terminal(program: &Path, home: &Path) -> PtyCommand {
    let mut terminal = isolated_home::terminal(program, home);
    for (key, value) in opencode_environment() {
        terminal = terminal.env(key, value);
    }
    terminal
}

fn mcp_configuration(executable: &Path, profile: &Path, data: &Path) -> io::Result<String> {
    let data_root = data.parent().ok_or_else(|| {
        crate::i18n::io_message(io::ErrorKind::InvalidInput, "invalidAngelosDataRoot")
    })?;
    let platform_key = if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "XDG_DATA_HOME"
    };
    Ok(json!({
        "mcp": {
            "angelos": {
                "type": "local",
                "command": [executable, Path::new("agent"), Path::new("serve")],
                "environment": {
                    "ANGELOS_AGENT": profile,
                    (platform_key): data_root,
                },
                "timeout": 120_000
            }
        }
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn profile_env_has_its_own_stores_and_excludes_ambient_credentials() {
        let home = Path::new("/temporary/open-code-profile");
        let environment = isolated_home::home_variables(home)
            .into_iter()
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(
            environment["XDG_DATA_HOME"],
            home.join("data").into_os_string()
        );
        assert_eq!(
            environment["XDG_CONFIG_HOME"],
            home.join("config").into_os_string()
        );
        assert_eq!(environment["USERPROFILE"], home.as_os_str());
        assert!(isolated_home::inherited_system_variable(
            std::ffi::OsStr::new("Path")
        ));
        for name in [
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "OPENCODE_CONFIG",
            "GITHUB_TOKEN",
        ] {
            assert!(!isolated_home::inherited_system_variable(
                std::ffi::OsStr::new(name)
            ));
        }
    }

    #[test]
    fn mcp_receives_the_agent_identity_and_the_desktop_data_root() -> io::Result<()> {
        let exe = Path::new("/install directory/Angelos");
        let desktop = Path::new("/app-data/angelos");
        let profile = Path::new("/app-data/angelos/accounts/example");
        let config: serde_json::Value =
            serde_json::from_str(&mcp_configuration(exe, profile, desktop)?)?;
        let server = &config["mcp"]["angelos"];
        assert_eq!(
            server["command"],
            json!([exe, Path::new("agent"), Path::new("serve")])
        );
        assert_eq!(server["environment"]["ANGELOS_AGENT"], json!(profile));
        let key = if cfg!(windows) {
            "LOCALAPPDATA"
        } else {
            "XDG_DATA_HOME"
        };
        assert_eq!(server["environment"][key], json!(desktop.parent().unwrap()));
        Ok(())
    }

    #[test]
    #[ignore = "requires the native OpenCode and Angelos binaries"]
    fn native_mcp_discovery_connects_to_the_angelos_binary() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let binary = |name| -> io::Result<PathBuf> {
            std::env::var_os(name)
                .map(PathBuf::from)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, name))
        };
        let program = binary("ANGELOS_TEST_OPENCODE")?;
        let executable = binary("ANGELOS_TEST_BINARY")?;
        let data = fixture
            .path()
            .join(if cfg!(windows) { "Angelos" } else { "angelos" });
        let profile = crate::accounts::create_account(
            &Registry::builtin(),
            &data.join("accounts"),
            &ID,
            "OpenCode MCP probe",
        )?;
        let output = profile_command(&program, &profile.home)
            .current_dir(fixture.path())
            .args(["--pure", "mcp", "list"])
            .env("OPENCODE_DISABLE_MODELS_FETCH", "1")
            .env(
                "OPENCODE_CONFIG_CONTENT",
                mcp_configuration(&executable, &profile.home, &data)?,
            )
            .output()?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stdout}\n{stderr}");
        let transcript = format!("{stdout}\n{stderr}").to_lowercase();
        assert!(
            transcript
                .lines()
                .any(|line| line.contains("angelos") && line.contains("connected")),
            "{transcript}"
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires native OpenCode, a built Angelos binary and the free model endpoint"]
    fn native_free_model_calls_the_angelos_mcp() -> io::Result<()> {
        let binary = |name| -> io::Result<PathBuf> {
            std::env::var_os(name)
                .map(PathBuf::from)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, name))
        };
        let program = binary("ANGELOS_TEST_OPENCODE")?;
        let executable = binary("ANGELOS_TEST_BINARY")?;
        let fixture = tempfile::tempdir()?;
        let data = fixture
            .path()
            .join(if cfg!(windows) { "Angelos" } else { "angelos" });
        let profile = crate::accounts::create_account(
            &Registry::builtin(),
            &data.join("accounts"),
            &ID,
            "OpenCode MCP fixture",
        )?;
        let mut command = profile_command(&program, &profile.home);
        let (status, stdout) = super::super::cli_output::capture(
            command
                .current_dir(fixture.path())
                .args(["--pure", "run", "--model", "opencode/big-pickle", "--format", "json",
                       "Call the angelos get_usage tool once with scope self and refresh false. Use no other tools. Reply with the agent name returned by the tool."])
                .env("OPENCODE_CONFIG_CONTENT", mcp_configuration(&executable, &profile.home, &data)?),
            std::time::Duration::from_secs(60),
        )?;
        let stdout = String::from_utf8_lossy(&stdout);
        assert!(status.success(), "OpenCode failed: {stdout}");
        let result = stdout
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .find(|event| {
                let part = &event["part"];
                event["type"] == "tool_use"
                    && part["tool"] == "angelos_get_usage"
                    && part["state"]["status"] == "completed"
            });
        let result = result
            .unwrap_or_else(|| panic!("The model did not complete Angelos get_usage: {stdout}"));
        let output = result["part"]["state"]["output"]
            .as_str()
            .expect("MCP output");
        let report: serde_json::Value = serde_json::from_str(output)?;
        let rows = report["profiles"].as_array().expect("profile rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["agent"], "OpenCode MCP fixture");
        assert_eq!(rows[0]["provider"], "opencode");
        assert_eq!(rows[0]["is_self"], true);
        Ok(())
    }

    #[test]
    #[ignore = "requires native OpenCode and the loopback fixture run by probe_opencode_attach.py"]
    fn native_delegation_reaches_the_open_pty() -> io::Result<()> {
        let backend = std::env::var("ANGELOS_TEST_OPENCODE_BACKEND").map_err(io::Error::other)?;
        native_delegation(
            json!({
                "model": "fixture/model",
                "enabled_providers": ["fixture"],
                "provider": {"fixture": {
                    "npm": "@ai-sdk/openai-compatible",
                    "options": {"baseURL": backend, "apiKey": "fixture-key"},
                    "models": {"model": {"name": "Fixture"}}
                }},
            }),
            "Reply briefly.",
            "resposta de teste",
            Some(23),
        )
    }

    #[test]
    #[ignore = "requires native OpenCode, a built Angelos binary and the free model endpoint"]
    fn native_free_model_delegation_reaches_the_open_pty() -> io::Result<()> {
        native_delegation(
            json!({"model": "opencode/big-pickle", "enabled_providers": ["opencode"]}),
            "Concatenate ANG_ and CHECK_OK. Reply with only the result. Do not use tools.",
            "ANG_CHECK_OK",
            None,
        )
    }

    fn native_delegation(
        config: serde_json::Value,
        prompt: &'static str,
        expected: &str,
        fixture_total: Option<u64>,
    ) -> io::Result<()> {
        use gpui_terminal::{GridSize, PtyTransport, TerminalBuilder};
        use std::{
            sync::mpsc,
            thread,
            time::{Duration, Instant},
        };

        let program = PathBuf::from(
            std::env::var_os("ANGELOS_TEST_OPENCODE")
                .ok_or_else(|| io::Error::other("ANGELOS_TEST_OPENCODE is required"))?,
        );
        let fixture = tempfile::tempdir()?;
        let data = fixture
            .path()
            .join(if cfg!(windows) { "Angelos" } else { "angelos" });
        let executable = std::env::var_os("ANGELOS_TEST_BINARY").map(PathBuf::from);
        if fixture_total.is_none() && executable.is_none() {
            return Err(io::Error::other(
                "ANGELOS_TEST_BINARY is required for real-model delegation",
            ));
        }
        let checkout = fixture.path().join("workspace");
        fs::create_dir(&checkout)?;
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .arg(&checkout)
                .status()?
                .success()
        );
        let profile = crate::accounts::create_account(
            &Registry::builtin(),
            &data.join("accounts"),
            &ID,
            "OpenCode PTY",
        )?;
        let config_dir = profile.home.join("config/opencode");
        fs::create_dir_all(&config_dir)?;
        fs::write(
            config_dir.join("opencode.json"),
            serde_json::to_vec(&config)?,
        )?;
        let session = start_managed_session(
            SessionRequest {
                permission_mode: Default::default(),
                account: &profile,
                conversation: None,
                checkout: Some(CheckoutRequest {
                    path: &checkout,
                    id: uuid::Uuid::new_v4(),
                    previous: &[],
                }),
                executable: executable.as_deref().unwrap_or(Path::new("angelos")),
            },
            &program,
            &data,
        )?;
        let command = session.terminal();
        let (output_tx, output_rx) = mpsc::channel();
        let terminal = TerminalBuilder::new()
            .size(GridSize {
                columns: 120,
                rows: 40,
            })
            .on_output(move |bytes| {
                let _ = output_tx.send(bytes.to_vec());
            })
            .connect(|sink| PtyTransport::spawn(&command, sink))
            .map_err(io::Error::other)?;
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut output = Vec::new();
        let registry = Registry::builtin();
        let target = loop {
            if let Ok(chunk) = output_rx.recv_timeout(Duration::from_millis(100)) {
                if chunk.windows(4).any(|bytes| bytes == b"\x1b[6n") {
                    terminal.write(b"\x1b[1;1R").map_err(io::Error::other)?;
                }
                output.extend(chunk);
            }
            match crate::mcp::capture_target_in(&registry, &profile) {
                Ok(target) => break target,
                Err(error) if Instant::now() >= deadline => return Err(error),
                Err(_) => {}
            }
        };
        target.check_conversation(Some(target.conversation()))?;
        assert!(target.check_conversation(Some("ses_wrong")).is_err());
        let reply = thread::spawn(move || {
            if fixture_total.is_some() {
                target.send("Fixture sender", prompt, None)
            } else {
                send_from_native_model(
                    &data,
                    &checkout,
                    &program,
                    &executable.expect("Angelos binary"),
                    target.conversation(),
                    prompt,
                )
            }
        });
        while !String::from_utf8_lossy(&output).contains(expected) && !reply.is_finished() {
            if let Ok(chunk) = output_rx.recv_timeout(Duration::from_millis(100)) {
                output.extend(chunk);
            }
        }
        let reply = reply.join().expect("delegation thread")?;
        assert_eq!(reply.concat().trim(), expected);
        if fixture_total.is_some()
            || std::env::var_os("ANGELOS_TEST_OPENCODE_VERIFY_USAGE").is_some()
        {
            let id = OpenCode
                .usage_conversation(&profile.home)
                .expect("open usage conversation");
            OpenCode.refresh_open_session(&profile.home, true)?;
            let tokens = crate::usage::read(&profile.home, Some(&id))
                .tokens
                .expect("native usage");
            if let Some(total) = fixture_total {
                assert_eq!(tokens.total.total_tokens, total);
                assert_eq!(tokens.last.cached_input_tokens, 3);
            } else {
                assert!(tokens.total.total_tokens > 0);
            }
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while !String::from_utf8_lossy(&output).contains(expected) {
            output.extend(
                output_rx
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .map_err(io::Error::other)?,
            );
        }
        drop(terminal);
        drop(session);
        assert!(crate::mcp::capture_target_in(&registry, &profile).is_err());
        Ok(())
    }

    fn send_from_native_model(
        data: &Path,
        checkout: &Path,
        program: &Path,
        executable: &Path,
        conversation: &str,
        prompt: &str,
    ) -> io::Result<Vec<String>> {
        let sender = crate::accounts::create_account(
            &Registry::builtin(),
            &data.join("accounts"),
            &ID,
            "OpenCode sender",
        )?;
        let task = format!(
            "Call angelos send_to_agent once. Use agent = OpenCode PTY, thread_id = {conversation},              message = {prompt} After the tool returns, repeat its answer. Do not call any other tools."
        );
        let mut command = profile_command(program, &sender.home);
        fn completed_tool(line: &[u8]) -> Option<String> {
            let event: serde_json::Value = serde_json::from_slice(line).ok()?;
            let part = &event["part"];
            if event["type"] != "tool_use"
                || part["tool"] != "angelos_send_to_agent"
                || part["state"]["status"] != "completed"
            {
                return None;
            }
            part["state"]["output"].as_str().map(str::to_owned)
        }

        let stdout = super::super::cli_output::capture_until(
            command
                .current_dir(checkout)
                .args([
                    "--pure",
                    "run",
                    "--model",
                    "opencode/big-pickle",
                    "--format",
                    "json",
                    &task,
                ])
                .env(
                    "OPENCODE_CONFIG_CONTENT",
                    mcp_configuration(executable, &sender.home, data)?,
                ),
            // Allow the MCP call to finish within its 120-second timeout, plus model startup.
            std::time::Duration::from_secs(150),
            |line| completed_tool(line).is_some(),
        )?;
        let report = stdout
            .split(|&byte| byte == b'\n')
            .find_map(completed_tool)
            .unwrap_or_else(|| {
                panic!(
                    "OpenCode did not complete send_to_agent: {}",
                    String::from_utf8_lossy(&stdout)
                )
            });
        let report: serde_json::Value = serde_json::from_str(&report)?;
        assert_eq!(report["thread_id"], conversation);
        assert_eq!(report["agent"], "OpenCode PTY");
        Ok(serde_json::from_value(report["messages"].clone())?)
    }

    #[test]
    #[ignore = "requires the native OpenCode 1.x binary named by ANGELOS_TEST_OPENCODE"]
    fn native_launch_creates_and_reuses_the_exact_profile_session() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let program =
            PathBuf::from(std::env::var_os("ANGELOS_TEST_OPENCODE").ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "ANGELOS_TEST_OPENCODE is required")
            })?);
        let checkout = fixture.path().join("workspace with spaces");
        fs::create_dir(&checkout)?;
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .arg(&checkout)
                .status()?
                .success()
        );
        let checkout_id = uuid::Uuid::new_v4();
        let registry = Registry::builtin();
        let first = crate::accounts::create_account(&registry, fixture.path(), &ID, "OpenCode A")?;
        let second = crate::accounts::create_account(&registry, fixture.path(), &ID, "OpenCode B")?;
        let start = |account, conversation| {
            OpenCode.start_session(
                SessionRequest {
                    permission_mode: Default::default(),
                    account,
                    conversation,
                    checkout: Some(CheckoutRequest {
                        path: &checkout,
                        id: checkout_id,
                        previous: &[],
                    }),
                    executable: Path::new("angelos"),
                },
                &program,
            )
        };
        let checkpoint = |home: &Path| -> io::Result<acp::session::Binding> {
            Ok(serde_json::from_slice(&fs::read(
                home.join(format!("angelos-opencode-{checkout_id}.json")),
            )?)?)
        };
        let first_session = start(&first, None)?;
        assert!(start(&first, None).is_err());
        let second_session = start(&second, None)?;
        drop(first_session);
        drop(second_session);
        let first_id = checkpoint(&first.home)?.id;
        let second_id = checkpoint(&second.home)?.id;
        assert_ne!(first_id, second_id);
        drop(start(&first, Some(&first_id))?);
        assert!(start(&first, Some(&second_id)).is_err());
        assert_eq!(checkpoint(&first.home)?.id, first_id);
        Ok(())
    }
}

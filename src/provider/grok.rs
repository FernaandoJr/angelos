//! Grok Build unified CLI. Native sign-in and local provider state stay in GROK_HOME.

use std::{ffi::OsStr, io, path::Path, process::Command};

use gpui_terminal::PtyCommand;

use super::{acp, *};

mod mcp;
mod usage;

const ID: ProviderId = ProviderId::from_static("grok-build");
const PROGRAM: &str = if cfg!(windows) { "grok.exe" } else { "grok" };

pub(super) struct Grok;

impl ProviderAdapter for Grok {
    fn id(&self) -> ProviderId {
        ID
    }
    fn name(&self) -> &'static str {
        "Grok Build"
    }

    fn description_key(&self) -> &'static str {
        "grokDescription"
    }

    fn icon(&self) -> IconSource {
        IconSource {
            path: "icons/angelos-grok.svg",
            bytes: Some(include_bytes!("../../assets/grok.svg")),
        }
    }

    fn executable(&self) -> &'static str {
        PROGRAM
    }

    fn installer(&self) -> Option<install::Installer> {
        #[cfg(windows)]
        return install::Installer::powershell_script("https://x.ai/cli/unified/install.ps1");
        #[cfg(target_os = "linux")]
        return install::Installer::native_script("https://x.ai/cli/unified/install.sh");
        #[cfg(not(any(windows, target_os = "linux")))]
        return None;
    }

    fn locate(&self) -> Result<std::path::PathBuf, Unavailable> {
        find_in_path(PROGRAM)
            .or_else(|| {
                let home = std::env::var_os("GROK_HOME")
                    .map(std::path::PathBuf::from)
                    .filter(|path| path.is_absolute())
                    .or_else(|| std::env::home_dir().map(|home| home.join(".grok")))?;
                let executable = home.join("bin").join(PROGRAM);
                executable_file(&executable).then_some(executable)
            })
            .ok_or_else(|| Unavailable::CliMissing {
                provider: self.id(),
                program: PROGRAM.to_owned(),
            })
    }

    fn support(&self, action: Capability) -> Support {
        match action {
            Capability::SignIn
            | Capability::ResumeConversation
            | Capability::Usage
            | Capability::McpTools => Support::Supported,
            Capability::AutomaticUsageWindow => Support::Unsupported("grokWindowPending"),
            _ => Support::Unsupported("grokFeatureUnavailable"),
        }
    }

    fn login_command(&self, home: &Path, program: &Path) -> Result<Command, Unavailable> {
        let mut command = profile_command(program, home);
        command.args(["login", "--oauth"]);
        Ok(command)
    }

    fn login_state(&self, home: &Path) -> io::Result<LoginState> {
        parse_identity(&usage::profile_output(&self.locate()?, home, "about")?)
    }

    fn usage(&self) -> Option<&dyn UsageSource> {
        Some(&usage::GrokUsage)
    }

    fn interactive_terminal(&self, home: &Path, program: &Path) -> PtyCommand {
        let mut command = PtyCommand::new(program)
            .arg("--rules")
            .arg(AGENT_INSTRUCTIONS);
        for key in inherited_overrides() {
            command = command.env_remove(key);
        }
        for (key, value) in profile_environment(home) {
            command = command.env(key, value);
        }
        command
    }

    fn start_session(
        &self,
        request: SessionRequest<'_>,
        program: &Path,
    ) -> io::Result<Box<dyn AgentSession>> {
        let home = &request.account.home;
        let executable = request.executable;
        let mut command = profile_command(program, home);
        command.arg("acp");
        let mode = match request.permission_mode {
            crate::accounts::AgentPermissionMode::Ask => "default",
            crate::accounts::AgentPermissionMode::Yolo => "bypassPermissions",
        };
        let mut terminal = self
            .interactive_terminal(home, program)
            .arg("--permission-mode")
            .arg(mode);
        if let Some(appearance) = request.terminal_appearance {
            use crate::theme::Appearance;
            let theme = match appearance {
                Appearance::Light => "grokday",
                Appearance::Dark | Appearance::HighContrast => "groknight",
                Appearance::System => "auto",
            };
            terminal = terminal.env("GROK_THEME", theme);
        }
        // Register MCP before either the ACP session or its terminal starts.
        let registration = mcp::configure(program, home, executable, &crate::platform::data_dir()?);
        crate::diagnostics::event(
            "provider.grok.mcp",
            serde_json::json!({"ok": registration.is_ok(), "error": registration.as_ref().err().map(ToString::to_string)}),
        );
        registration?;
        acp::session::open(
            request,
            command,
            terminal,
            "--resume",
            Some(conversation_title),
            |initialization| {
                if initialization.agent_capabilities.load_session
                    && initialization
                        .auth_methods
                        .iter()
                        .any(|method| method.id == "grok.com")
                {
                    Ok(())
                } else {
                    Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "Este conector requer a CLI unificada do Grok com ACP.",
                    ))
                }
            },
        )
    }
}

fn conversation_title(home: &Path, id: &str) -> Option<ConversationTitleSource> {
    // The native store names session directories by UUID.
    uuid::Uuid::parse_str(id).ok()?;
    Some(ConversationTitleSource::SessionMetadata {
        id: id.to_owned(),
        path: home
            .join("agent-host")
            .join("sessions")
            .join(id)
            .join("meta.json"),
    })
}

fn profile_command(program: &Path, home: &Path) -> Command {
    let mut command = Command::new(program);
    for key in inherited_overrides() {
        command.env_remove(key);
    }
    command.envs(profile_environment(home));
    command
}

fn profile_environment(home: &Path) -> [(&'static str, &OsStr); 5] {
    [
        ("GROK_HOME", home.as_os_str()),
        ("GROK_DISABLE_AUTOUPDATER", OsStr::new("1")),
        ("GROK_CLAUDE_HOOKS_ENABLED", OsStr::new("0")),
        ("GROK_CLAUDE_MCPS_ENABLED", OsStr::new("0")),
        ("GROK_CURSOR_MCPS_ENABLED", OsStr::new("0")),
    ]
}

fn inherited_overrides() -> impl Iterator<Item = std::ffi::OsString> {
    std::env::vars_os()
        .map(|(key, _)| key)
        .filter(|key| is_override(key))
}

fn is_override(key: &OsStr) -> bool {
    let key = key.to_string_lossy().to_ascii_uppercase();
    key.starts_with("XAI_")
        || key.starts_with("GROK_")
        || key.starts_with("CURSOR_")
        || matches!(
            key.as_str(),
            "LC_GROK_THEME"
                | "OPENAI_API_KEY"
                | "ANTHROPIC_API_KEY"
                | "GEMINI_API_KEY"
                | "GOOGLE_API_KEY"
                | "OPENROUTER_API_KEY"
                | "ANTHROPIC_AUTH_TOKEN"
                | "CLAUDE_CODE_OAUTH_TOKEN"
        )
}

fn parse_identity(stdout: &[u8]) -> io::Result<LoginState> {
    let about: serde_json::Value = serde_json::from_slice(stdout)?;
    match &about["userEmail"] {
        serde_json::Value::String(address) if !address.trim().is_empty() => {
            Ok(LoginState::LoggedIn)
        }
        serde_json::Value::Null if about.get("userEmail").is_some() => Ok(LoginState::LoggedOut),
        _ => Err(crate::i18n::io_message(
            io::ErrorKind::InvalidData,
            "invalidGrokLoginStatus",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_login_uses_native_browser_flow_and_structured_identity() -> io::Result<()> {
        let program = Path::new(PROGRAM);
        let home = Path::new("/profiles/grok");
        let command = Grok.login_command(home, program).unwrap();
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["login", "--oauth"]);
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == "GROK_HOME" && value == Some(home.as_os_str()))
        );
        assert!(command.get_envs().any(|(key, value)| {
            key == "GROK_CLAUDE_HOOKS_ENABLED" && value == Some(OsStr::new("0"))
        }));
        for name in [
            "XAI_API_KEY",
            "grok_home",
            "GROK_LEADER_SOCKET",
            "CURSOR_API_KEY",
        ] {
            assert!(is_override(OsStr::new(name)));
        }
        assert_eq!(
            parse_identity(br#"{"userEmail":null}"#)?,
            LoginState::LoggedOut
        );
        assert_eq!(
            parse_identity(br#"{"userEmail":"example@example.invalid"}"#)?,
            LoginState::LoggedIn
        );
        assert!(parse_identity(br#"{}"#).is_err());
        Ok(())
    }

    #[test]
    fn title_follows_the_native_metadata_for_the_bound_session() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let id = uuid::Uuid::new_v4().to_string();
        let source = conversation_title(home.path(), &id).unwrap();
        let ConversationTitleSource::SessionMetadata { path, .. } = &source else {
            unreachable!();
        };
        let mut state = crate::live::ConversationTitle::default();
        source.refresh(&mut state)?;
        assert!(state.title.is_none());
        std::fs::create_dir_all(path.parent().unwrap())?;
        for title in ["First title", "Renamed conversation"] {
            std::fs::write(
                path,
                serde_json::to_vec(&serde_json::json!({
                    "sessionId": id, "title": title
                }))?,
            )?;
            source.refresh(&mut state)?;
            assert_eq!(state.title.as_deref(), Some(title));
        }
        assert!(conversation_title(home.path(), "../other").is_none());
        Ok(())
    }

    #[test]
    #[ignore = "requires the native Grok Build binary named by ANGELOS_TEST_GROK"]
    fn native_isolated_profile_reports_logged_out_and_requires_authentication() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let program = PathBuf::from(std::env::var_os("ANGELOS_TEST_GROK").ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "ANGELOS_TEST_GROK is required")
        })?);
        let account = crate::accounts::create_account(
            &Registry::builtin(),
            fixture.path(),
            &ID,
            "Grok probe",
        )?;
        let output = profile_command(&program, &account.home)
            .args(["about", "--json"])
            .output()?;
        assert!(output.status.success());
        assert_eq!(parse_identity(&output.stdout)?, LoginState::LoggedOut);
        let request = SessionRequest {
            terminal_appearance: None,
            permission_mode: Default::default(),
            account: &account,
            conversation: None,
            checkout: Some(CheckoutRequest {
                path: fixture.path(),
                id: uuid::Uuid::new_v4(),
                previous: &[],
            }),
            executable: Path::new("angelos"),
        };
        let error = Grok
            .start_session(request, &program)
            .err()
            .expect("unauthenticated profile must be rejected");
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{error}");
        Ok(())
    }

    #[test]
    #[ignore = "requires a disposable Grok profile authorized by its account owner"]
    fn native_grok_account_resumes_with_its_subscription_usage() -> io::Result<()> {
        let path = |name| -> io::Result<PathBuf> {
            std::env::var_os(name)
                .map(PathBuf::from)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, name))
        };
        let program = path("ANGELOS_TEST_GROK")?;
        let executable = path("ANGELOS_TEST_BINARY")?;
        let home = path("ANGELOS_TEST_GROK_HOME")?;
        let checkout = tempfile::tempdir()?;
        let workspace_id = uuid::Uuid::new_v4();
        let account = Account {
            id: "grok-test".into(),
            name: "Grok test".into(),
            home,
            provider: ID,
            pinned: false,
        };
        let status = usage::profile_output(&program, &account.home, "about")?;
        assert_eq!(parse_identity(&status)?, LoginState::LoggedIn);
        usage::refresh_signed_profile(&program, &account.home, true)?;
        let limits = crate::usage::read(&account.home, None)
            .limits
            .expect("Grok account usage");
        assert_eq!(limits.report(0)["groups"][0]["limit_id"], "grok-build");
        let start = |conversation| {
            Grok.start_session(
                SessionRequest {
                    terminal_appearance: None,
                    permission_mode: Default::default(),
                    account: &account,
                    conversation,
                    checkout: Some(CheckoutRequest {
                        path: checkout.path(),
                        id: workspace_id,
                        previous: &[],
                    }),
                    executable: &executable,
                },
                &program,
            )
        };
        drop(start(None)?);
        let checkpoint = account
            .home
            .join(format!("angelos-grok-build-{workspace_id}.json"));
        let usage_binding: acp::session::Binding = serde_json::from_slice(&fs::read(checkpoint)?)?;
        let session = start(Some(&usage_binding.id))?;
        let mut doctor = profile_command(&program, &account.home);
        doctor
            .current_dir(checkout.path())
            .args(["mcp", "doctor", "angelos", "--json"]);
        let health: serde_json::Value = serde_json::from_slice(&usage::command_output(doctor)?)?;
        assert_eq!(health["healthy_count"], 1, "{health}");
        drop(session);
        Ok(())
    }
}

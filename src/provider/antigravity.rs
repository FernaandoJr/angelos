//! Antigravity CLI sign-in and session launch through its native ACP server.

use std::{ffi::OsString, io, path::Path, process::Command};

use gpui_icons::LucideIcon;
use gpui_terminal::PtyCommand;

use super::{acp, opencode::shared_variable, *};

const ID: ProviderId = ProviderId::from_static("antigravity");
const PROGRAM: &str = if cfg!(windows) { "agy.exe" } else { "agy" };

pub(super) struct Antigravity;

impl ProviderAdapter for Antigravity {
    fn id(&self) -> ProviderId {
        ID
    }
    fn name(&self) -> &'static str {
        "Google Antigravity"
    }
    fn description(&self) -> &'static str {
        "Prévia da CLI do Antigravity. O login usa o navegador. Conversas autenticadas e limites por conta ainda estão em validação."
    }
    fn icon(&self) -> IconSource {
        IconSource {
            path: LucideIcon::Bot.asset_path(),
            bytes: None,
        }
    }
    fn executable(&self) -> &'static str {
        PROGRAM
    }

    fn support(&self, capability: Capability) -> Support {
        match capability {
            Capability::SignIn | Capability::ResumeConversation | Capability::McpTools => {
                Support::Supported
            }
            _ => Support::Unsupported("este recurso ainda está em validação no Antigravity"),
        }
    }

    fn login_command(&self, home: &Path, program: &Path) -> Result<Command, Unavailable> {
        let mut command = profile_command(program, home);
        command.envs(
            ["DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR"]
                .into_iter()
                .filter_map(|key| std::env::var_os(key).map(|value| (key, value))),
        );
        command.arg("login");
        Ok(command)
    }

    fn login_state(&self, home: &Path) -> io::Result<LoginState> {
        let mut command = profile_command(&self.locate()?, home);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        match command.args(["login", "--status"]).output()?.status.code() {
            Some(0) => Ok(LoginState::LoggedIn),
            Some(1) => Ok(LoginState::LoggedOut),
            _ => Err(io::Error::other(
                "A CLI não conseguiu verificar o login do Antigravity.",
            )),
        }
    }

    fn interactive_terminal(&self, home: &Path, program: &Path) -> PtyCommand {
        let mut terminal = PtyCommand::new(program);
        for (key, _) in std::env::vars_os().filter(|(key, _)| !shared_variable(key)) {
            terminal = terminal.env_remove(key);
        }
        for (key, value) in profile_environment(home) {
            terminal = terminal.env(key, value);
        }
        terminal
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
        let terminal = self.interactive_terminal(home, program);
        acp::session::open(request, command, terminal, "--conversation", |init| {
            if init.agent_capabilities.load_session
                && init
                    .agent_info
                    .as_ref()
                    .is_some_and(|agent| agent.name == "Antigravity ACP Server")
            {
                configure_mcp(home, executable, &crate::platform::data_dir()?)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "A CLI do Antigravity não oferece retomada via ACP.",
                ))
            }
        })
    }
}

fn configure_mcp(home: &Path, executable: &Path, data: &Path) -> io::Result<()> {
    super::mcp_config::register(
        &home.join(".gemini/config/mcp_config.json"),
        home,
        executable,
        data,
        Default::default(),
    )
}

#[cfg(test)]
#[test]
#[ignore = "requires a native Antigravity CLI and a built Angelos binary"]
fn native_antigravity_lists_only_its_own_mcp_registration() -> io::Result<()> {
    let binary = |key| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, key))
    };
    let program = binary("ANGELOS_TEST_ANTIGRAVITY")?;
    let angelos = binary("ANGELOS_TEST_BINARY")?;
    let root = tempfile::tempdir()?;
    let data = root.path().join("angelos");
    let first = root.path().join("profile with spaces");
    let second = root.path().join("other");
    fs::create_dir(&second)?;
    configure_mcp(&first, &angelos, &data)?;
    for (home, present) in [(&first, true), (&second, false)] {
        let output = profile_command(&program, home)
            .args(["mcp", "list"])
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).contains("angelos"),
            present
        );
    }
    Ok(())
}

fn profile_command(program: &Path, home: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(home)
        .env_clear()
        .envs(std::env::vars_os().filter(|(key, _)| shared_variable(key)))
        .envs(profile_environment(home));
    command
}

fn profile_environment(home: &Path) -> [(&'static str, OsString); 9] {
    [
        ("HOME", home.to_owned()),
        ("USERPROFILE", home.to_owned()),
        ("APPDATA", home.join("roaming")),
        ("LOCALAPPDATA", home.join("local")),
        ("XDG_CONFIG_HOME", home.join("config")),
        ("XDG_DATA_HOME", home.join("data")),
        ("XDG_STATE_HOME", home.join("state")),
        ("XDG_CACHE_HOME", home.join("cache")),
        ("CLOUDSDK_CONFIG", home.join("gcloud")),
    ]
    .map(|(key, path)| (key, path.into_os_string()))
}

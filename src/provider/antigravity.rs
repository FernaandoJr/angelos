//! Antigravity CLI sign-in and session launch through its native ACP server.

use std::{io, path::Path, process::Command};

use gpui_terminal::PtyCommand;

use super::{acp, isolated_home, *};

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
            path: "icons/angelos-antigravity.svg",
            bytes: Some(include_bytes!("../../assets/antigravity.svg")),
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
        let (status, _) = super::cli_output::capture(
            command.args(["login", "--status"]),
            std::time::Duration::from_secs(15),
        )?;
        match status.code() {
            Some(0) => Ok(LoginState::LoggedIn),
            Some(1) => Ok(LoginState::LoggedOut),
            _ => Err(io::Error::other(
                "A CLI não conseguiu verificar o login do Antigravity.",
            )),
        }
    }

    fn interactive_terminal(&self, home: &Path, program: &Path) -> PtyCommand {
        isolated_home::terminal(program, home).env("CLOUDSDK_CONFIG", home.join("gcloud"))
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
    let mut command = isolated_home::command(program, home);
    command
        .current_dir(home)
        .env("CLOUDSDK_CONFIG", home.join("gcloud"));
    command
}

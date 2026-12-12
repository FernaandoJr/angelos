//! OpenCode 1.x terminal sessions with ACP-backed creation and validation.

use std::{ffi::OsString, fs, io, path::Path, process::Command, time::Duration};

use gpui_icons::LucideIcon;
use gpui_terminal::PtyCommand;
use serde_json::json;

use super::{acp, *};

const PROGRAM: &str = if cfg!(windows) {
    "opencode.exe"
} else {
    "opencode"
};
const ID: ProviderId = ProviderId::from_static("opencode");
const TIMEOUT: Duration = Duration::from_secs(20);

pub(super) struct OpenCode;

impl ProviderAdapter for OpenCode {
    fn id(&self) -> ProviderId {
        ID
    }

    fn name(&self) -> &'static str {
        "OpenCode"
    }

    fn description(&self) -> &'static str {
        "Prévia para OpenCode 1.x. Use /connect no terminal do agente para configurar o modelo e a conta. O Angelos ainda não verifica a cobrança ou os limites."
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
            Capability::ResumeConversation => Support::Supported,
            Capability::SignIn => Support::Unsupported("configure sua conta com /connect na CLI"),
            Capability::Usage | Capability::AutomaticUsageWindow => {
                Support::Unsupported("o Angelos ainda não verifica os limites do OpenCode")
            }
            Capability::Delegation => {
                Support::Unsupported("a sessão de terminal não aceita delegações neste conector")
            }
            Capability::Activity | Capability::ListConversations => {
                Support::Unsupported("o histórico está disponível na CLI")
            }
        }
    }

    fn login_state(&self, _home: &Path) -> io::Result<LoginState> {
        Err(self.unsupported(Capability::SignIn).into())
    }

    fn interactive_terminal(&self, home: &Path, program: &Path) -> PtyCommand {
        profile_terminal(program, home)
    }

    fn start_session(
        &self,
        request: SessionRequest<'_>,
        program: &Path,
    ) -> io::Result<Box<dyn AgentSession>> {
        let home = &request.account.home;
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(home.join("angelos-session.lock"))?;
        lock.try_lock().map_err(|error| {
            io::Error::other(format!("Este perfil já tem uma sessão aberta: {error}"))
        })?;
        let checkout = request.checkout.as_ref();
        let cwd = checkout
            .map(|target| target.path.to_owned())
            .or_else(std::env::home_dir)
            .unwrap_or_else(|| home.clone())
            .canonicalize()?;
        let cwd = crate::platform::terminal_directory(&cwd);
        let scope = checkout.map_or_else(|| "unscoped".into(), |target| target.id.to_string());
        let binding = home.join(format!("angelos-opencode-{scope}.json"));
        let mut command = profile_command(program, home);
        command.args(["acp", "--pure"]).current_dir(cwd);
        let mut acp = acp::Client::spawn(&mut command)?;
        let initialization = acp.initialize(TIMEOUT)?;
        if !initialization.agent_capabilities.load_session
            || !initialization.agent_info.as_ref().is_some_and(|agent| {
                agent.name.eq_ignore_ascii_case("OpenCode")
                    && semver::Version::parse(&agent.version)
                        .is_ok_and(|version| version.major == 1)
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Este conector requer OpenCode 1.x com suporte à retomada ACP.",
            ));
        }
        let saved = match fs::read(&binding) {
            Ok(contents) => Some(serde_json::from_slice::<Binding>(&contents)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let conversation = match (request.conversation, saved.as_ref()) {
            (Some(requested), Some(saved)) if requested == saved.id => Some(saved),
            (Some(_), _) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "A conversa não pertence a este perfil e workspace.",
                ));
            }
            (None, saved) => saved,
        };
        let conversation = if let Some(saved) = conversation {
            if saved.cwd.canonicalize()? != cwd.canonicalize()? {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "O diretório da conversa mudou. O Angelos preservou o histórico.",
                ));
            }
            acp.request::<serde_json::Value>(
                "session/load",
                json!({"sessionId": saved.id, "cwd": cwd, "mcpServers": []}),
                TIMEOUT,
            )?;
            saved.id.clone()
        } else {
            let session: Session = acp.request(
                "session/new",
                json!({"cwd": cwd, "mcpServers": []}),
                TIMEOUT,
            )?;
            if session.session_id.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "A CLI retornou uma sessão vazia.",
                ));
            }
            let saved = Binding {
                id: session.session_id,
                cwd: cwd.to_owned(),
            };
            crate::accounts::write_atomic(&binding, &serde_json::to_vec(&saved)?)?;
            saved.id
        };
        let mcp = mcp_configuration(request.executable, home, &crate::platform::data_dir()?)?;
        Ok(Box::new(OpenCodeSession {
            terminal: profile_terminal(program, home)
                .cwd(cwd)
                .arg("--session")
                .arg(conversation)
                .env("OPENCODE_CONFIG_CONTENT", mcp),
            _profile: lock,
            checkout: None,
        }))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    session_id: String,
}

#[derive(Deserialize, Serialize)]
struct Binding {
    id: String,
    cwd: PathBuf,
}

struct OpenCodeSession {
    terminal: PtyCommand,
    _profile: fs::File,
    checkout: Option<ActivityGuard>,
}

impl AgentSession for OpenCodeSession {
    fn terminal(&self) -> PtyCommand {
        self.terminal.clone()
    }
    fn hold_checkout(&mut self, guard: ActivityGuard) {
        self.checkout = Some(guard);
    }
}

fn shared_variable(key: &std::ffi::OsStr) -> bool {
    const SYSTEM: &[&str] = &[
        "PATH",
        "PATHEXT",
        "SYSTEMROOT",
        "WINDIR",
        "COMSPEC",
        "SYSTEMDRIVE",
        "TEMP",
        "TMP",
        "TMPDIR",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
    ];
    key.to_str()
        .is_some_and(|key| SYSTEM.iter().any(|system| key.eq_ignore_ascii_case(system)))
}

fn profile_environment(home: &Path) -> impl Iterator<Item = (&'static str, OsString)> {
    [
        ("HOME", home.to_owned()),
        ("USERPROFILE", home.to_owned()),
        ("APPDATA", home.join("roaming")),
        ("LOCALAPPDATA", home.join("local")),
        ("XDG_CONFIG_HOME", home.join("config")),
        ("XDG_DATA_HOME", home.join("data")),
        ("XDG_CACHE_HOME", home.join("cache")),
        ("XDG_STATE_HOME", home.join("state")),
    ]
    .map(|(key, path)| (key, path.into_os_string()))
    .into_iter()
    .chain([
        ("OPENCODE_DISABLE_AUTOUPDATE", "1".into()),
        ("OPENCODE_DISABLE_PROJECT_CONFIG", "1".into()),
        ("OPENCODE_DISABLE_CLAUDE_CODE", "1".into()),
    ])
}

fn profile_command(program: &Path, home: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .envs(std::env::vars_os().filter(|(key, _)| shared_variable(key)))
        .envs(profile_environment(home));
    command
}

fn profile_terminal(program: &Path, home: &Path) -> PtyCommand {
    let mut command = PtyCommand::new(program).arg("--pure");
    for (key, _) in std::env::vars_os().filter(|(key, _)| !shared_variable(key)) {
        command = command.env_remove(key);
    }
    for (key, value) in profile_environment(home) {
        command = command.env(key, value);
    }
    command
}

fn mcp_configuration(executable: &Path, profile: &Path, data: &Path) -> io::Result<String> {
    let data_root = data.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Raiz de dados do Angelos inválida.",
        )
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

    #[test]
    fn profile_env_has_its_own_stores_and_excludes_ambient_credentials() {
        let home = Path::new("/temporary/open-code-profile");
        let environment = profile_environment(home).collect::<std::collections::HashMap<_, _>>();
        assert_eq!(
            environment["XDG_DATA_HOME"],
            home.join("data").into_os_string()
        );
        assert_eq!(
            environment["XDG_CONFIG_HOME"],
            home.join("config").into_os_string()
        );
        assert_eq!(environment["USERPROFILE"], home.as_os_str());
        assert!(shared_variable(std::ffi::OsStr::new("Path")));
        for name in [
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "OPENCODE_CONFIG",
            "GITHUB_TOKEN",
        ] {
            assert!(!shared_variable(std::ffi::OsStr::new(name)));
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
    #[ignore = "requires the native OpenCode 1.x binary named by ANGELOS_TEST_OPENCODE"]
    fn native_launch_creates_and_reuses_the_exact_profile_session() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let program =
            PathBuf::from(std::env::var_os("ANGELOS_TEST_OPENCODE").ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "ANGELOS_TEST_OPENCODE is required")
            })?);
        let checkout = fixture.path().join("workspace with spaces");
        fs::create_dir(&checkout)?;
        let checkout_id = uuid::Uuid::new_v4();
        let registry = Registry::builtin();
        let first = crate::accounts::create_account(&registry, fixture.path(), &ID, "OpenCode A")?;
        let second = crate::accounts::create_account(&registry, fixture.path(), &ID, "OpenCode B")?;
        let start = |account, conversation| {
            OpenCode.start_session(
                SessionRequest {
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
        let checkpoint = |home: &Path| -> io::Result<Binding> {
            Ok(serde_json::from_slice(&fs::read(
                home.join(format!("angelos-opencode-{checkout_id}.json")),
            )?)?)
        };
        drop(start(&first, None)?);
        drop(start(&second, None)?);
        let first_id = checkpoint(&first.home)?.id;
        let second_id = checkpoint(&second.home)?.id;
        assert_ne!(first_id, second_id);
        drop(start(&first, Some(&first_id))?);
        assert!(start(&first, Some(&second_id)).is_err());
        assert_eq!(checkpoint(&first.home)?.id, first_id);
        Ok(())
    }
}

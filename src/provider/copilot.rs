//! GitHub Copilot CLI profiles with browser sign-in and native session IDs.

use std::{ffi::OsStr, fs, io, path::Path, process::Command};

use gpui_terminal::PtyCommand;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use super::{acp, *};

mod usage;

const ID: ProviderId = ProviderId::from_static("github-copilot");
const PROGRAM: &str = if cfg!(windows) {
    "copilot.exe"
} else {
    "copilot"
};

pub(super) struct Copilot;

impl ProviderAdapter for Copilot {
    fn metadata(&self) -> &'static ProviderMetadata {
        static METADATA: ProviderMetadata = ProviderMetadata {
            id: ID,
            name: "GitHub Copilot",
            description_key: "copilotDescription",
            icon_path: "icons/angelos-copilot.svg",
            icon_bytes: Some(include_bytes!("../../assets/copilot.svg")),
            executable: PROGRAM,
            documentation: Some(
                "https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-command-reference",
            ),
            setup: Some("https://docs.github.com/en/copilot/how-tos/set-up/install-copilot-cli"),
        };
        &METADATA
    }

    fn parse_version(&self, output: &str) -> Option<String> {
        let first_line = output.lines().find(|line| !line.trim().is_empty())?.trim();
        let version = first_line
            .strip_prefix("GitHub Copilot CLI ")
            .unwrap_or(first_line)
            .trim_end_matches('.');
        semver::Version::parse(version)
            .ok()
            .map(|version| version.to_string())
    }

    #[cfg(windows)]
    fn locate(&self) -> Result<PathBuf, Unavailable> {
        find_in_path(PROGRAM)
            .or_else(|| find_npm_cli("copilot.cmd", "@github/copilot/npm-loader.js"))
            .ok_or_else(|| Unavailable::CliMissing {
                provider: ID,
                program: PROGRAM.to_owned(),
            })
    }

    fn support(&self, capability: Capability) -> Support {
        match capability {
            Capability::SignIn
            | Capability::ResumeConversation
            | Capability::McpTools
            | Capability::Usage => Support::Supported,
            _ => Support::Unsupported("copilotFeaturePending"),
        }
    }

    fn usage(&self) -> Option<&dyn UsageSource> {
        Some(&usage::CopilotUsage)
    }

    fn login_command(&self, home: &Path, program: &Path) -> Result<Command, Unavailable> {
        let (program, script) = cli_invocation(program);
        let mut command = Command::new(program);
        command.args(script);
        command.envs(profile_environment(home));
        for key in inherited_overrides() {
            command.env_remove(key);
        }
        command.args(["login", "--web-flow", "--host", "https://github.com"]);
        Ok(command)
    }

    fn login_state(&self, home: &Path) -> io::Result<LoginState> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Config {
            last_logged_in_user: Option<User>,
            #[serde(default)]
            logged_in_users: Vec<User>,
        }
        #[derive(Deserialize, PartialEq)]
        struct User {
            host: String,
            login: String,
        }
        let contents = match fs::read(home.join("config.json")) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(LoginState::LoggedOut);
            }
            Err(error) => return Err(error),
        };
        let config: Config = serde_json::from_slice(&contents)?;
        Ok(match config.last_logged_in_user {
            Some(user) if !user.login.is_empty() && config.logged_in_users.contains(&user) => {
                LoginState::LoggedIn
            }
            _ => LoginState::LoggedOut,
        })
    }

    fn interactive_terminal(&self, home: &Path, program: &Path) -> PtyCommand {
        let mut terminal = terminal_for_cli(program);
        for key in inherited_overrides() {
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
        let configuration =
            mcp_configuration(request.executable, home, &crate::platform::data_dir()?)?;
        let terminal = self
            .interactive_terminal(home, program)
            .arg("--additional-mcp-config")
            .arg(configuration);
        let terminal = match request.permission_mode {
            crate::accounts::AgentPermissionMode::Ask => terminal,
            crate::accounts::AgentPermissionMode::Yolo => terminal.arg("--allow-all"),
        };
        acp::session::open_terminal(request, terminal, |_, saved| {
            let id = match saved {
                Some(id) => Uuid::parse_str(id).map_err(|_| {
                    crate::i18n::io_message(io::ErrorKind::Other, "copilotInvalidConversation")
                })?,
                None => Uuid::new_v4(),
            };
            let id = id.to_string();
            crate::accounts::write_atomic(&home.join(usage::ACTIVE_SESSION), id.as_bytes())?;
            Ok(("--session-id", id))
        })
    }
}

fn mcp_configuration(executable: &Path, home: &Path, data: &Path) -> io::Result<String> {
    let data_root = data.parent().ok_or_else(|| {
        crate::i18n::io_message(io::ErrorKind::InvalidInput, "invalidAngelosDataRoot")
    })?;
    let platform_key = if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "XDG_DATA_HOME"
    };
    Ok(json!({"mcpServers": {"angelos": {
        "type": "local",
        "command": executable,
        "args": ["agent", "serve"],
        "tools": ["*"],
        "env": {"ANGELOS_AGENT": home, (platform_key): data_root},
        "timeout": 120_000
    }}})
    .to_string())
}

fn profile_environment(home: &Path) -> [(&'static str, std::ffi::OsString); 3] {
    [
        ("COPILOT_HOME", home.as_os_str().to_owned()),
        ("GH_CONFIG_DIR", home.join("gh").into_os_string()),
        ("COPILOT_AUTO_UPDATE", "false".into()),
    ]
}

fn inherited_overrides() -> impl Iterator<Item = std::ffi::OsString> {
    std::env::vars_os()
        .map(|(key, _)| key)
        .filter(|key| is_override(key))
}

fn is_override(key: &OsStr) -> bool {
    let key = key.to_string_lossy().to_ascii_uppercase();
    (key.starts_with("COPILOT_") && !matches!(key.as_str(), "COPILOT_HOME" | "COPILOT_AUTO_UPDATE"))
        || (key.starts_with("GH_") && key != "GH_CONFIG_DIR")
        || matches!(key.as_str(), "GITHUB_TOKEN" | "GITHUB_ENTERPRISE_TOKEN")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts;

    #[test]
    fn copilot_browser_login_targets_the_profile_and_ignores_ambient_auth() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let command = Copilot.login_command(home.path(), Path::new(PROGRAM))?;
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(
            args,
            ["login", "--web-flow", "--host", "https://github.com"]
        );
        assert!(command.get_envs().any(|(key, value)| {
            key == "COPILOT_HOME" && value == Some(home.path().as_os_str())
        }));
        for key in [
            "Gh_Token",
            "GITHUB_TOKEN",
            "COPILOT_GITHUB_TOKEN",
            "COPILOT_PROVIDER_BASE_URL",
            "COPILOT_OFFLINE",
        ] {
            assert!(is_override(OsStr::new(key)), "{key}");
        }
        assert_eq!(Copilot.login_state(home.path())?, LoginState::LoggedOut);
        fs::write(
            home.path().join("config.json"),
            br#"{
            "lastLoggedInUser":{"host":"https://github.com","login":"fixture"},
            "loggedInUsers":[{"host":"https://github.com","login":"fixture","kind":"oauth"}]
        }"#,
        )?;
        assert_eq!(Copilot.login_state(home.path())?, LoginState::LoggedIn);
        Ok(())
    }

    #[test]
    fn copilot_reuses_its_native_session_id_before_the_first_turn() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let registry = Registry::builtin();
        let first = accounts::create_account(&registry, root.path(), &ID, "Copilot A")?;
        let second = accounts::create_account(&registry, root.path(), &ID, "Copilot B")?;
        let checkout_id = Uuid::new_v4();
        use crate::accounts::AgentPermissionMode::{Ask, Yolo};
        let start = |account, conversation, permission_mode| {
            Copilot.start_session(
                SessionRequest {
                    permission_mode,
                    account,
                    conversation,
                    checkout: Some(CheckoutRequest {
                        path: root.path(),
                        id: checkout_id,
                        previous: &[],
                    }),
                    executable: Path::new("angelos"),
                },
                Path::new(PROGRAM),
            )
        };
        let binding = |home: &Path| -> io::Result<String> {
            let file = home.join(format!("angelos-github-copilot-{checkout_id}.json"));
            Ok(serde_json::from_slice::<acp::session::Binding>(&fs::read(file)?)?.id)
        };
        let open = start(&first, None, Ask)?;
        assert!(!format!("{:?}", open.terminal()).contains(r#""--allow-all""#));
        assert!(start(&first, None, Yolo).is_err());
        drop(open);
        drop(start(&second, None, Ask)?);
        let saved = binding(&first.home)?;
        assert_ne!(saved, binding(&second.home)?);
        assert!(start(&second, Some(&saved), Yolo).is_err());
        let reopened = start(&first, Some(&saved), Yolo)?;
        assert!(format!("{:?}", reopened.terminal()).contains(r#""--allow-all""#));
        assert_eq!(saved, binding(&first.home)?);
        Ok(())
    }

    #[test]
    fn copilot_mcp_environment_targets_the_desktop_store_and_calling_profile() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let executable = root.path().join("app with spaces").join("angelos");
        let data = root.path().join("angelos");
        let profile = data.join("accounts").join("copilot-profile");
        let config: serde_json::Value =
            serde_json::from_str(&mcp_configuration(&executable, &profile, &data)?)?;
        let server = &config["mcpServers"]["angelos"];
        let platform_key = if cfg!(windows) {
            "LOCALAPPDATA"
        } else {
            "XDG_DATA_HOME"
        };
        assert_eq!(server["command"], json!(executable));
        assert_eq!(server["args"], json!(["agent", "serve"]));
        assert_eq!(server["env"]["ANGELOS_AGENT"], json!(profile));
        assert_eq!(server["env"][platform_key], json!(root.path()));
        Ok(())
    }
}

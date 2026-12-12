//! Gemini CLI terminal preview with a profile-local session store.

use std::{
    fs, io,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

use gpui_icons::LucideIcon;
use gpui_terminal::PtyCommand;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{acp, *};

const ID: ProviderId = ProviderId::from_static("gemini-cli");
const PROGRAM: &str = if cfg!(windows) {
    "gemini.exe"
} else {
    "gemini"
};

pub(super) struct Gemini;

impl ProviderAdapter for Gemini {
    fn id(&self) -> ProviderId {
        ID
    }
    fn name(&self) -> &'static str {
        "Gemini CLI"
    }
    fn description(&self) -> &'static str {
        "Prévia para Gemini CLI 0.73.0. Configure a autenticação com /auth na CLI. O acesso por assinatura e os limites ainda estão em validação."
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
            Capability::ResumeConversation | Capability::McpTools => Support::Supported,
            Capability::SignIn => Support::Unsupported("use /auth no terminal do Gemini CLI"),
            _ => Support::Unsupported("este recurso ainda está em validação no Gemini CLI"),
        }
    }

    fn locate(&self) -> Result<PathBuf, Unavailable> {
        let native = find_in_path(PROGRAM);
        #[cfg(windows)]
        let native =
            native.or_else(|| find_npm_cli("gemini.cmd", "@google/gemini-cli/bundle/gemini.js"));
        native.ok_or_else(|| Unavailable::CliMissing {
            provider: ID,
            program: PROGRAM.to_owned(),
        })
    }

    fn login_state(&self, _home: &Path) -> io::Result<LoginState> {
        Err(self.unsupported(Capability::SignIn).into())
    }

    fn interactive_terminal(&self, home: &Path, program: &Path) -> PtyCommand {
        let mut terminal = terminal_for_cli(program);
        for (key, _) in std::env::vars_os() {
            let key_name = key.to_string_lossy().to_ascii_uppercase();
            if ["GEMINI_", "GOOGLE_", "CLOUDSDK_", "GCLOUD_"]
                .iter()
                .any(|prefix| key_name.starts_with(prefix))
            {
                terminal = terminal.env_remove(key);
            }
        }
        terminal
            .env("HOME", home)
            .env("USERPROFILE", home)
            .env("GEMINI_CLI_HOME", home)
            .env("CLOUDSDK_CONFIG", home.join("gcloud"))
    }

    fn start_session(
        &self,
        request: SessionRequest<'_>,
        program: &Path,
    ) -> io::Result<Box<dyn AgentSession>> {
        let home = &request.account.home;
        let request_executable = request.executable;
        let terminal = self.interactive_terminal(home, program);
        acp::session::open_terminal(request, terminal, |_, saved| {
            let id = match saved {
                Some(id) => Uuid::parse_str(id).map_err(io::Error::other)?,
                None => Uuid::new_v4(),
            };
            let flag = if saved.is_some() && has_transcript(&home.join(".gemini/tmp"), id)? {
                "--resume"
            } else {
                "--session-id"
            };
            configure_mcp(home, request_executable, &crate::platform::data_dir()?)?;
            Ok((flag, id.to_string()))
        })
    }
}

fn configure_mcp(home: &Path, executable: &Path, data: &Path) -> io::Result<()> {
    let data_root = data
        .parent()
        .ok_or_else(|| io::Error::other("Raiz de dados do Angelos inválida."))?;
    let settings_dir = home.join(".gemini");
    let path = settings_dir.join("settings.json");
    let mut settings: Value = match fs::read(&path) {
        Ok(contents) => serde_json::from_slice(&contents)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => json!({}),
        Err(error) => return Err(error),
    };
    let invalid_settings = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Configuração do Gemini inválida.",
        )
    };
    let servers = settings
        .as_object_mut()
        .ok_or_else(invalid_settings)?
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(invalid_settings)?;
    let platform_key = if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "XDG_DATA_HOME"
    };
    let desired = json!({
        "command": executable, "args": ["agent", "serve"],
        "env": {"ANGELOS_AGENT": home, (platform_key): data_root},
        "timeout": 120_000
    });
    if let Some(existing) = servers.get("angelos") {
        if existing == &desired {
            return Ok(());
        }
        if existing["args"] != desired["args"]
            || existing["env"]["ANGELOS_AGENT"] != desired["env"]["ANGELOS_AGENT"]
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "O perfil do Gemini já tem um servidor MCP chamado angelos.",
            ));
        }
    }
    servers.insert("angelos".into(), desired);
    fs::create_dir_all(&settings_dir)?;
    crate::accounts::write_atomic(&path, &serde_json::to_vec_pretty(&settings)?)
}

fn entries(path: &Path) -> io::Result<Option<fs::ReadDir>> {
    match fs::read_dir(path) {
        Ok(entries) => Ok(Some(entries)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn has_transcript(root: &Path, id: Uuid) -> io::Result<bool> {
    #[derive(Deserialize)]
    struct Header {
        #[serde(rename = "sessionId")]
        session_id: String,
    }
    let id = id.to_string();
    let suffix = format!("{}.jsonl", &id[..8]);
    for project in entries(root)?.into_iter().flatten() {
        let project = project?;
        if !project.file_type()?.is_dir() {
            continue;
        }
        for chat in entries(&project.path().join("chats"))?
            .into_iter()
            .flatten()
        {
            let chat = chat?;
            let name = chat.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("session-") || !name.ends_with(&suffix) {
                continue;
            }
            let file = fs::File::open(chat.path())?;
            if let Some(line) = BufReader::new(file).lines().next() {
                let header: Header = serde_json::from_str(&line?)?;
                if header.session_id == id {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
#[test]
fn gemini_checks_the_full_session_id_in_the_profile_transcript() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let id = Uuid::new_v4();
    let chats = root.path().join("project/chats");
    fs::create_dir_all(&chats)?;
    let path = chats.join(format!("session-test-{}.jsonl", &id.to_string()[..8]));
    fs::write(
        &path,
        serde_json::json!({"sessionId": Uuid::new_v4().to_string()}).to_string(),
    )?;
    assert!(!has_transcript(root.path(), id)?);
    fs::write(
        &path,
        serde_json::json!({"sessionId": id.to_string()}).to_string(),
    )?;
    assert!(has_transcript(root.path(), id)?);
    Ok(())
}

#[cfg(test)]
#[test]
fn gemini_mcp_registration_preserves_auth_and_other_servers() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let home = root.path().join("profile");
    let settings = home.join(".gemini/settings.json");
    let data = root.path().join("Angelos");
    fs::create_dir_all(home.join(".gemini"))?;
    fs::write(&settings, br#"{"security":{"auth":{"selectedType":"gemini-api-key"}},"mcpServers":{"other":{"command":"other"}}}"#)?;
    configure_mcp(&home, &root.path().join("angelos"), &data)?;
    let registered = fs::read(&settings)?;
    let config: Value = serde_json::from_slice(&registered)?;
    assert_eq!(config["security"]["auth"]["selectedType"], "gemini-api-key");
    assert_eq!(config["mcpServers"]["other"]["command"], "other");
    assert_eq!(
        config["mcpServers"]["angelos"]["env"]["ANGELOS_AGENT"],
        json!(home)
    );
    configure_mcp(&home, &root.path().join("angelos"), &data)?;
    assert_eq!(registered, fs::read(&settings)?);
    fs::write(
        &settings,
        br#"{"mcpServers":{"angelos":{"command":"custom"}}}"#,
    )?;
    assert_eq!(
        configure_mcp(&home, &root.path().join("angelos"), &data)
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    Ok(())
}

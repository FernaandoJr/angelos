//! Qwen Code's native terminal and profile-specific conversation store.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use gpui_icons::LucideIcon;
use gpui_terminal::PtyCommand;
use uuid::Uuid;

use super::{acp, *};

const ID: ProviderId = ProviderId::from_static("qwen-code");
const PROGRAM: &str = if cfg!(windows) { "qwen.exe" } else { "qwen" };

pub(super) struct Qwen;

impl ProviderAdapter for Qwen {
    fn id(&self) -> ProviderId {
        ID
    }
    fn name(&self) -> &'static str {
        "Qwen Code"
    }
    fn description(&self) -> &'static str {
        "Prévia do Qwen Code 0.29.10. Configure a conta em /auth no terminal. A retomada está disponível e os limites da assinatura seguem em validação."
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
            Capability::SignIn => Support::Unsupported("use /auth no terminal do Qwen Code"),
            _ => Support::Unsupported("este recurso ainda está em validação no Qwen Code"),
        }
    }

    fn locate(&self) -> Result<PathBuf, Unavailable> {
        let native = find_in_path(PROGRAM);
        #[cfg(windows)]
        let native =
            native.or_else(|| find_npm_cli("qwen.cmd", "@qwen-code/qwen-code/cli-entry.js"));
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
            if profile_override(&key.to_string_lossy()) {
                terminal = terminal.env_remove(key);
            }
        }
        terminal
            .cwd(home)
            .env("HOME", home)
            .env("USERPROFILE", home)
            .env("QWEN_HOME", home.join("qwen"))
            .env("QWEN_RUNTIME_DIR", home.join("runtime"))
            .arg("--safe-mode")
            .arg("--chat-recording")
    }

    fn start_session(
        &self,
        request: SessionRequest<'_>,
        program: &Path,
    ) -> io::Result<Box<dyn AgentSession>> {
        let home = &request.account.home;
        let terminal = self.interactive_terminal(home, program);
        acp::session::open_terminal(request, terminal, |cwd, saved| {
            check_workspace_environment(cwd)?;
            let id = match saved {
                Some(id) => Uuid::parse_str(id).map_err(io::Error::other)?,
                None => Uuid::new_v4(),
            };
            let flag = if saved.is_some() && has_transcript(&home.join("runtime/projects"), id)? {
                "--resume"
            } else {
                "--session-id"
            };
            Ok((flag, id.to_string()))
        })
    }
}

fn check_workspace_environment(cwd: &Path) -> io::Result<()> {
    // Qwen 0.29.10 searches parent directories even with --safe-mode.
    for directory in cwd.ancestors() {
        for suffix in [".env", ".qwen/.env"] {
            let path = directory.join(suffix);
            if path.try_exists()? {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "O Qwen Code pode carregar credenciais de {}. Abra o agente em um workspace sem esse arquivo para preservar a conta do perfil.",
                        path.display()
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn profile_override(key: &str) -> bool {
    let key = key.to_ascii_uppercase();
    [
        "QWEN_",
        "OPENAI_",
        "ANTHROPIC_",
        "GOOGLE_",
        "GEMINI_",
        "DASHSCOPE_",
        "ALIBABA_CLOUD_",
    ]
    .iter()
    .any(|prefix| key.starts_with(prefix))
}

fn has_transcript(projects: &Path, id: Uuid) -> io::Result<bool> {
    let entries = match fs::read_dir(projects) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    let name = format!("{id}.jsonl");
    for entry in entries {
        let chats = entry?.path().join("chats");
        if chats.join(&name).try_exists()? || chats.join("archive").join(&name).try_exists()? {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
#[test]
fn qwen_only_resumes_a_transcript_in_its_own_profile() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let projects = root.path().join("profile-a/runtime/projects");
    let foreign = root.path().join("profile-b/runtime/projects");
    let id = Uuid::new_v4();
    assert!(!has_transcript(&projects, id)?);
    let chats = projects.join("test project/chats");
    fs::create_dir_all(&chats)?;
    fs::write(chats.join(format!("{id}.jsonl")), b"")?;
    assert!(has_transcript(&projects, id)?);
    assert!(!has_transcript(&foreign, id)?);
    assert!(profile_override("OpenAI_Api_Key"));
    assert!(profile_override("QWEN_HOME"));
    assert!(!profile_override("PATH"));
    Ok(())
}

#[cfg(test)]
#[test]
fn qwen_refuses_an_environment_file_in_a_workspace_ancestor() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let workspace = root.path().join("project/subdirectory");
    fs::create_dir_all(&workspace)?;
    let scoped = root.path().join("project/.qwen");
    fs::create_dir_all(&scoped)?;
    fs::write(scoped.join(".env"), b"OPENAI_API_KEY=fixture")?;
    let error = check_workspace_environment(&workspace).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert!(error.to_string().contains(".qwen"));
    assert!(!error.to_string().contains("fixture"));
    Ok(())
}

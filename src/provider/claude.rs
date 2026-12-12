//! Claude Code adapter.
//!
//! Claude Code has no app-server equivalent, so sessions are the interactive
//! CLI in the embedded terminal. Profiles are isolated with `CLAUDE_CONFIG_DIR`
//! and credentials from the user's environment are removed. Conversations are
//! tracked by an id that Angelos picks (`--session-id`) and resumes
//! (`--resume`), so nothing depends on Claude's on-disk transcript format
//! except checking whether the id's transcript file exists.

use std::{fs, io, path::Path, process::Command};

use gpui_terminal::PtyCommand;

use super::{claude_live::*, *};
use crate::accounts;

const PROGRAM: &str = if cfg!(windows) {
    "claude.exe"
} else {
    "claude"
};
const CONFIG_DIR: &str = "CLAUDE_CONFIG_DIR";
const LOCK: &str = "angelos-session.lock";
const BINDING: &str = "angelos-claude-last";

/// Credentials and provider switches that would override the profile's own login.
const AMBIENT_AUTH: [&str; 6] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
];

const NO_USAGE: &str =
    "a CLI do Claude Code não expõe limites de uso em um formato legível por máquina";
const NO_HISTORY: &str = "a CLI do Claude Code não lista conversas em um formato estável; o Angelos retoma a conversa que ele mesmo registrou";

pub(crate) struct ClaudeAdapter;

impl ProviderAdapter for ClaudeAdapter {
    fn id(&self) -> ProviderId {
        ProviderId::CLAUDE
    }

    fn name(&self) -> &'static str {
        "Claude Code"
    }

    fn description(&self) -> &'static str {
        "Usa a CLI do Claude Code instalada. Cada conta tem uma pasta de configuração própria e faz login no navegador."
    }

    fn icon(&self) -> IconSource {
        IconSource {
            path: "icons/angelos-claude.svg",
            bytes: Some(include_bytes!("../../assets/claude.svg")),
        }
    }

    fn executable(&self) -> &'static str {
        PROGRAM
    }

    fn support(&self, capability: Capability) -> Support {
        match capability {
            Capability::SignIn
            | Capability::ResumeConversation
            | Capability::Activity
            | Capability::Delegation => Support::Supported,
            Capability::ListConversations => Support::Unsupported(NO_HISTORY),
            Capability::Usage | Capability::AutomaticUsageWindow => Support::Unsupported(NO_USAGE),
        }
    }

    fn command(&self, home: &Path) -> Command {
        let mut command = Command::new(PROGRAM);
        command.env(CONFIG_DIR, home);
        for name in AMBIENT_AUTH {
            command.env_remove(name);
        }
        command
    }

    fn interactive_terminal(&self, home: &Path) -> PtyCommand {
        terminal_command(home, None, None, None)
    }

    fn start_session(&self, request: SessionRequest<'_>) -> io::Result<Box<dyn AgentSession>> {
        let home = &request.account.home;
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(home.join(LOCK))?;
        lock.try_lock().map_err(|error| {
            io::Error::other(format!(
                "Este perfil já tem uma sessão Angelos aberta: {error}"
            ))
        })?;
        let binding = binding_path(home, request.checkout.as_ref().map(|checkout| checkout.id));
        let (conversation, resume) = select_conversation(home, &binding, request.conversation)?;
        accounts::write_atomic(&binding, conversation.as_bytes())?;
        // Claude keys transcripts by working directory, so the directory must be
        // the same every time the conversation is reopened.
        let cwd = match &request.checkout {
            Some(checkout) => Some(checkout.path.to_owned()),
            None => std::env::home_dir(),
        };
        let host = LiveHost::start(
            home,
            request.executable,
            &conversation,
            request
                .checkout
                .as_ref()
                .map(|checkout| (checkout.path, checkout.id)),
        )?;
        let command = terminal_command(
            home,
            cwd.as_deref(),
            Some((&conversation, resume)),
            Some(&host),
        );
        Ok(Box::new(ClaudeSession {
            command,
            host,
            _lock: lock,
            _checkout_guard: None,
        }))
    }

    fn delegation(&self) -> Option<&dyn DelegationEndpoint> {
        Some(&ClaudeDelegation)
    }

    fn activity(&self) -> Option<&dyn ActivityFeed> {
        Some(&ClaudeActivity)
    }

    fn handle_hook(&self, input: &mut dyn io::Read) -> io::Result<()> {
        claude_live::run_hook(input)
    }

    fn login_command(&self, home: &Path) -> Result<Command, Unavailable> {
        let mut command = self.command(home);
        command.args(["auth", "login"]);
        Ok(command)
    }

    fn login_state(&self, home: &Path) -> io::Result<LoginState> {
        let mut command = self.command(home);
        command.args(["auth", "status", "--json"]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        // The CLI exits non-zero when logged out but still prints the JSON.
        parse_login_state(&command.output()?.stdout)
    }
}

fn parse_login_state(stdout: &[u8]) -> io::Result<LoginState> {
    let status: serde_json::Value = serde_json::from_slice(stdout)?;
    match status["loggedIn"].as_bool() {
        Some(true) => Ok(LoginState::LoggedIn),
        Some(false) => Ok(LoginState::LoggedOut),
        None => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "A CLI do Claude Code não informou o estado do login.",
        )),
    }
}

struct ClaudeSession {
    command: PtyCommand,
    // Declared before the lock: the live directory goes away first.
    host: LiveHost,
    _lock: fs::File,
    _checkout_guard: Option<fs::File>,
}

impl AgentSession for ClaudeSession {
    fn terminal(&self) -> PtyCommand {
        self.command.clone()
    }

    fn turn_status(&self) -> crate::live::TurnStatus {
        self.host.turn_status()
    }

    fn take_terminal_input(&self) -> Vec<String> {
        self.host.take_terminal_input()
    }

    fn hold_checkout(&mut self, guard: fs::File) {
        self._checkout_guard = Some(guard);
    }
}

fn binding_path(home: &Path, checkout: Option<uuid::Uuid>) -> std::path::PathBuf {
    match checkout {
        Some(id) => home.join(format!("{BINDING}-{id}")),
        None => home.join(BINDING),
    }
}

/// Picks the conversation to open and whether it already exists on disk.
fn select_conversation(
    home: &Path,
    binding: &Path,
    requested: Option<&str>,
) -> io::Result<(String, bool)> {
    let parse = |text: &str| {
        uuid::Uuid::parse_str(text.trim())
            .map(|id| id.to_string())
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "ID de conversa do Claude inválido.",
                )
            })
    };
    if let Some(requested) = requested {
        return Ok((parse(requested)?, true));
    }
    match fs::read_to_string(binding) {
        Ok(saved) => {
            let id = parse(&saved)?;
            let exists = transcript_exists(home, &id)?;
            Ok((id, exists))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Ok((uuid::Uuid::new_v4().to_string(), false))
        }
        Err(error) => Err(error),
    }
}

/// A conversation exists once Claude wrote `<config>/projects/<dir>/<id>.jsonl`.
/// Before the first message the id is still free for `--session-id`.
fn transcript_exists(home: &Path, id: &str) -> io::Result<bool> {
    let name = format!("{id}.jsonl");
    let projects = match fs::read_dir(home.join("projects")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    for entry in projects {
        if entry?.path().join(&name).is_file() {
            return Ok(true);
        }
    }
    Ok(false)
}

fn terminal_command(
    home: &Path,
    cwd: Option<&Path>,
    conversation: Option<(&str, bool)>,
    live: Option<&LiveHost>,
) -> PtyCommand {
    let mut command = PtyCommand::new(PROGRAM).env(CONFIG_DIR, home.as_os_str());
    if let Some(live) = live {
        // Hooks report turn state; the MCP server lets this session delegate.
        command = command
            .env(LIVE_ENV, live.dir().as_os_str())
            .env("ANGELOS_AGENT", home.as_os_str())
            .arg("--settings")
            .arg(live.settings_path())
            .arg("--mcp-config")
            .arg(live.mcp_config_path())
            .arg("--append-system-prompt")
            .arg(AGENT_INSTRUCTIONS);
    }
    for name in AMBIENT_AUTH {
        command = command.env_remove(name);
    }
    if let Some(cwd) = cwd {
        command = command.cwd(crate::platform::terminal_directory(cwd));
    }
    match conversation {
        Some((id, true)) => command.arg("--resume").arg(id),
        Some((id, false)) => command.arg("--session-id").arg(id),
        None => command,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::tests::assert_capabilities_are_honest;

    fn account(home: &Path) -> Account {
        Account {
            id: "work".into(),
            name: "Work".into(),
            home: home.to_owned(),
            pinned: false,
            provider: ProviderId::CLAUDE,
        }
    }

    #[test]
    fn commands_are_bound_to_the_profile_and_drop_ambient_credentials() {
        let home = Path::new("/profiles/claude");
        let command = ClaudeAdapter.command(home);
        assert_eq!(command.get_program(), PROGRAM);
        let envs: std::collections::HashMap<_, _> = command.get_envs().collect();
        assert_eq!(
            envs[std::ffi::OsStr::new(CONFIG_DIR)].map(Path::new),
            Some(home)
        );
        for name in AMBIENT_AUTH {
            assert_eq!(envs[std::ffi::OsStr::new(name)], None, "{name}");
        }
        let login = ClaudeAdapter.login_command(home).unwrap();
        assert_eq!(login.get_args().collect::<Vec<_>>(), ["auth", "login"]);

        let terminal = format!("{:?}", ClaudeAdapter.interactive_terminal(home));
        assert!(terminal.contains("/profiles/claude"));
        assert!(terminal.contains("ANTHROPIC_API_KEY"));
    }

    #[test]
    fn login_state_comes_from_the_structured_status() {
        assert_eq!(
            parse_login_state(br#"{"loggedIn":true,"authMethod":"oauth"}"#).unwrap(),
            LoginState::LoggedIn
        );
        assert_eq!(
            parse_login_state(br#"{"loggedIn":false,"authMethod":"none"}"#).unwrap(),
            LoginState::LoggedOut
        );
        assert!(parse_login_state(b"not json").is_err());
        assert!(parse_login_state(br#"{"authMethod":"none"}"#).is_err());
    }

    #[test]
    fn unsupported_capabilities_name_a_reason_and_are_not_faked() {
        let adapter = ClaudeAdapter;
        assert_capabilities_are_honest(&adapter);
        for capability in [
            Capability::Usage,
            Capability::ListConversations,
            Capability::AutomaticUsageWindow,
        ] {
            assert!(matches!(
                adapter.support(capability),
                Support::Unsupported(_)
            ));
            assert!(matches!(
                Registry::builtin().require(&ProviderId::CLAUDE, capability),
                Err(Unavailable::Unsupported { .. })
            ));
        }
        assert!(adapter.list_conversations(Path::new("/x"), None).is_err());
    }

    #[test]
    fn a_new_conversation_uses_session_id_and_resumes_after_its_transcript_exists() -> io::Result<()>
    {
        let home = tempfile::tempdir()?;
        let binding = binding_path(home.path(), None);
        let (id, resume) = select_conversation(home.path(), &binding, None)?;
        assert!(!resume);
        uuid::Uuid::parse_str(&id).unwrap();
        accounts::write_atomic(&binding, id.as_bytes())?;

        // Closed before the first message: Claude never wrote a transcript.
        assert_eq!(
            select_conversation(home.path(), &binding, None)?,
            (id.clone(), false)
        );

        let project = home.path().join("projects").join("-work-repo");
        fs::create_dir_all(&project)?;
        fs::write(project.join(format!("{id}.jsonl")), "{}")?;
        assert_eq!(
            select_conversation(home.path(), &binding, None)?,
            (id.clone(), true)
        );

        let command = format!(
            "{:?}",
            terminal_command(home.path(), None, Some((&id, true)), None)
        );
        assert!(command.contains(&format!("\"--resume\", \"{id}\"")));
        let command = format!(
            "{:?}",
            terminal_command(home.path(), None, Some((&id, false)), None)
        );
        assert!(command.contains(&format!("\"--session-id\", \"{id}\"")));
        Ok(())
    }

    #[test]
    fn an_explicit_conversation_is_validated_and_resumed() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let binding = binding_path(home.path(), None);
        let id = uuid::Uuid::new_v4().to_string();
        assert_eq!(
            select_conversation(home.path(), &binding, Some(&id))?,
            (id, true)
        );
        assert!(select_conversation(home.path(), &binding, Some("../escape")).is_err());
        Ok(())
    }

    #[test]
    fn bindings_are_separate_per_checkout_and_per_profile() -> io::Result<()> {
        let first = tempfile::tempdir()?;
        let second = tempfile::tempdir()?;
        let checkout = uuid::Uuid::new_v4();
        assert_ne!(
            binding_path(first.path(), Some(checkout)),
            binding_path(first.path(), None)
        );
        assert_ne!(
            binding_path(first.path(), None),
            binding_path(second.path(), None)
        );

        let work = tempfile::tempdir()?;
        let mut ids = Vec::new();
        for home in [first.path(), second.path()] {
            let session = ClaudeAdapter.start_session(SessionRequest {
                account: &account(home),
                conversation: None,
                checkout: Some(CheckoutRequest {
                    path: work.path(),
                    id: checkout,
                    previous: &[],
                }),
                executable: Path::new("/opt/angelos"),
            })?;
            let command = format!("{:?}", session.terminal());
            // Each profile only ever sees its own config directory.
            assert!(command.contains(&home.display().to_string()));
            assert!(command.contains(&work.path().display().to_string()));
            ids.push(fs::read_to_string(binding_path(home, Some(checkout)))?);
        }
        assert_ne!(ids[0], ids[1]);
        Ok(())
    }

    #[test]
    fn a_profile_runs_one_session_at_a_time() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let account = account(home.path());
        let request = || SessionRequest {
            account: &account,
            conversation: None,
            checkout: None,
            executable: Path::new("/opt/angelos"),
        };
        let first = ClaudeAdapter.start_session(request())?;
        assert!(ClaudeAdapter.start_session(request()).is_err());
        drop(first);
        // A parallel test's fork can hold the released lock until its exec.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            match ClaudeAdapter.start_session(request()) {
                Ok(_) => break,
                Err(error) if std::time::Instant::now() >= deadline => {
                    panic!("restart failed: {error:?}")
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(50)),
            }
        }
        Ok(())
    }
}

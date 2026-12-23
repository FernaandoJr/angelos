//! Claude Code adapter.
//!
//! Claude Code has no app-server equivalent, so sessions are the interactive
//! CLI in the embedded terminal. Profiles are isolated with `CLAUDE_CONFIG_DIR`
//! and credentials from the user's environment are removed. Conversations are
//! tracked by an id that Angelos picks (`--session-id`) and resumes (`--resume`).

use std::{fs, io, path::Path, process::Command};

use gpui_terminal::PtyCommand;

use super::{claude_live::*, *};

const PROGRAM: &str = if cfg!(windows) {
    "claude.exe"
} else {
    "claude"
};
const CONFIG_DIR: &str = "CLAUDE_CONFIG_DIR";
const LOCK: &str = "angelos-session.lock";
const BINDING: &str = "angelos-claude-last";

/// Credentials and provider switches that would override the profile's own login.
const AMBIENT_AUTH: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_CUSTOM_HEADERS",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
];

const NO_USAGE: &str = "claudeNoUsage";
const NO_HISTORY: &str = "claudeNoHistory";
const NO_INBOUND: &str = "claudeNoInbound";

pub(crate) struct ClaudeAdapter;

impl ProviderAdapter for ClaudeAdapter {
    fn metadata(&self) -> &'static ProviderMetadata {
        static METADATA: ProviderMetadata = ProviderMetadata {
            id: ProviderId::CLAUDE,
            name: "Claude Code",
            description_key: "claudeDescription",
            icon_path: "icons/angelos-claude.svg",
            icon_bytes: Some(include_bytes!("../../assets/claude.svg")),
            executable: PROGRAM,
            documentation: Some("https://code.claude.com/docs/en/setup"),
            setup: Some("https://code.claude.com/docs/en/setup"),
        };
        &METADATA
    }

    fn installer(&self) -> Option<install::Installer> {
        if cfg!(windows) {
            install::Installer::winget("Anthropic.ClaudeCode")
        } else if cfg!(target_os = "linux") {
            install::Installer::native_script("https://claude.ai/install.sh")
        } else {
            None
        }
    }

    fn locate(&self) -> Result<std::path::PathBuf, Unavailable> {
        find_in_path(PROGRAM)
            .or_else(|| {
                let directory = if cfg!(windows) {
                    std::env::var_os("LOCALAPPDATA")
                        .map(std::path::PathBuf::from)?
                        .join("Microsoft/WinGet/Links")
                } else {
                    std::env::home_dir()?.join(".local/bin")
                };
                find_in_path(directory.join(PROGRAM).to_str()?)
            })
            .ok_or_else(|| Unavailable::CliMissing {
                provider: self.id(),
                program: PROGRAM.to_owned(),
            })
    }

    fn support(&self, capability: Capability) -> Support {
        match capability {
            Capability::SignIn
            | Capability::ResumeConversation
            | Capability::Activity
            | Capability::McpTools => Support::Supported,
            Capability::Delegation => Support::Unsupported(NO_INBOUND),
            Capability::ListConversations => Support::Unsupported(NO_HISTORY),
            Capability::Usage | Capability::AutomaticUsageWindow => Support::Unsupported(NO_USAGE),
        }
    }

    fn interactive_terminal(&self, home: &Path, program: &Path) -> PtyCommand {
        terminal_command(program, home, None, None, None)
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
            .open(home.join(LOCK))?;
        lock.try_lock().map_err(|error| {
            io::Error::other(crate::i18n::UiError::with_arg(
                "profileSessionLocked",
                "detail",
                error.to_string(),
            ))
        })?;
        let binding = binding_path(home, request.checkout.as_ref().map(|checkout| checkout.id));
        // Claude keys transcripts by working directory, so the directory must be
        // the same every time the conversation is reopened.
        let cwd = request
            .checkout
            .as_ref()
            .map(|checkout| checkout.path.to_owned())
            .or_else(std::env::home_dir)
            .unwrap_or_else(|| home.clone())
            .canonicalize()?;
        let (conversation, resume) = select_conversation(
            home,
            &binding,
            request.conversation,
            &cwd,
            request
                .checkout
                .as_ref()
                .map_or(&[], |checkout| checkout.previous),
        )?;
        let host = LiveHost::start(
            home,
            request.executable,
            conversation,
            binding.clone(),
            &cwd,
        )?;
        let command = terminal_command(
            program,
            home,
            Some(&cwd),
            Some((&conversation.to_string(), resume)),
            Some(&host),
        );
        let command = command
            .arg("--permission-mode")
            .arg(match request.permission_mode {
                crate::accounts::AgentPermissionMode::Ask => "default",
                crate::accounts::AgentPermissionMode::Yolo => "bypassPermissions",
            });
        Ok(Box::new(ClaudeSession {
            binding,
            command,
            host,
            _lock: lock,
            _checkout_guard: None,
        }))
    }

    fn handle_hook(&self, input: &mut dyn io::Read) -> io::Result<()> {
        claude_live::run_hook(input)
    }

    fn login_command(&self, home: &Path, program: &Path) -> Result<Command, Unavailable> {
        let mut command = profile_command(program, home);
        command.args(["auth", "login"]);
        Ok(command)
    }

    fn login_state(&self, home: &Path) -> io::Result<LoginState> {
        parse_login_state(&self.auth_status(home)?)
    }

    fn account_identity(&self, home: &Path) -> io::Result<Option<AccountIdentity>> {
        let status: serde_json::Value = serde_json::from_slice(&self.auth_status(home)?)?;
        Ok(status["email"]
            .as_str()
            .filter(|email| status["loggedIn"] == true && !email.trim().is_empty())
            .map(|email| AccountIdentity {
                email: email.to_owned(),
                plan_type: status["subscriptionType"].as_str().map(str::to_owned),
            }))
    }
}

impl ClaudeAdapter {
    fn auth_status(&self, home: &Path) -> io::Result<Vec<u8>> {
        let mut command = profile_command(&self.locate()?, home);
        let (_, output) = cli_output::capture(
            command.args(["auth", "status", "--json"]),
            std::time::Duration::from_secs(15),
        )?;
        Ok(output)
    }
}

fn profile_command(program: &Path, home: &Path) -> Command {
    let mut command = Command::new(program);
    command.env(CONFIG_DIR, home);
    for &name in AMBIENT_AUTH {
        command.env_remove(name);
    }
    command
}

fn parse_login_state(stdout: &[u8]) -> io::Result<LoginState> {
    let status: serde_json::Value = serde_json::from_slice(stdout)?;
    match status["loggedIn"].as_bool() {
        Some(true) => Ok(LoginState::LoggedIn),
        Some(false) => Ok(LoginState::LoggedOut),
        None => Err(crate::i18n::io_message(
            io::ErrorKind::InvalidData,
            "claudeLoginStatusMissing",
        )),
    }
}

struct ClaudeSession {
    binding: std::path::PathBuf,
    command: PtyCommand,
    // Declared before the lock: the live directory goes away first.
    host: LiveHost,
    _lock: fs::File,
    _checkout_guard: Option<ActivityGuard>,
}

impl AgentRuntime for ClaudeSession {
    fn conversation_identity(&self) -> Option<crate::live::ConversationIdentity> {
        Some(crate::live::ConversationIdentity::Recorded(
            self.binding.clone(),
        ))
    }

    fn turn_status(&self) -> crate::live::TurnStatus {
        self.host.turn_status()
    }
}

impl AgentSession for ClaudeSession {
    fn terminal(&self) -> PtyCommand {
        self.command.clone()
    }

    fn hold_checkout(&mut self, guard: ActivityGuard) {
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
    cwd: &Path,
    previous: &[std::path::PathBuf],
) -> io::Result<(uuid::Uuid, bool)> {
    let parse = |text: &str| {
        uuid::Uuid::parse_str(text.trim()).map_err(|_| {
            crate::i18n::io_message(io::ErrorKind::InvalidData, "invalidClaudeConversation")
        })
    };
    if let Some(requested) = requested {
        let id = parse(requested)?;
        if !transcript_exists(home, id, cwd, previous)? {
            return Err(crate::i18n::io_message(
                io::ErrorKind::NotFound,
                "claudeConversationUnavailable",
            ));
        }
        return Ok((id, true));
    }
    match fs::read_to_string(binding) {
        Ok(saved) => {
            let id = parse(&saved)?;
            let exists = transcript_exists(home, id, cwd, previous)?;
            Ok((id, exists))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok((uuid::Uuid::new_v4(), false)),
        Err(error) => Err(error),
    }
}

/// A conversation exists once Claude wrote `<config>/projects/<dir>/<id>.jsonl`.
/// Before the first message the id is still free for `--session-id`.
fn transcript_exists(
    home: &Path,
    id: uuid::Uuid,
    cwd: &Path,
    previous: &[std::path::PathBuf],
) -> io::Result<bool> {
    use std::io::{BufRead, Read};
    let name = format!("{id}.jsonl");
    let projects = match fs::read_dir(home.join("projects")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    for entry in projects {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let transcript = entry.path().join(&name);
        let file = match fs::symlink_metadata(&transcript) {
            Ok(metadata) if metadata.is_file() => fs::File::open(&transcript)?,
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for row in io::BufReader::new(file.take(1024 * 1024)).lines() {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&row?) else {
                continue;
            };
            let Some(recorded) = value["cwd"].as_str() else {
                continue;
            };
            if Path::new(recorded).canonicalize().as_deref().ok() == Some(cwd)
                || previous
                    .iter()
                    .any(|path| crate::live::same_recorded_path(recorded, path))
            {
                return Ok(true);
            }
            break;
        }
        return Err(crate::i18n::io_message(
            io::ErrorKind::InvalidData,
            "claudeConversationFolderUnverified",
        ));
    }
    Ok(false)
}

fn terminal_command(
    program: &Path,
    home: &Path,
    cwd: Option<&Path>,
    conversation: Option<(&str, bool)>,
    live: Option<&LiveHost>,
) -> PtyCommand {
    let mut command = PtyCommand::new(program).env(CONFIG_DIR, home.as_os_str());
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
    if let Some(data) = crate::preview::data() {
        command = command.env(crate::preview::CHILD_DATA_ENV, data.as_os_str());
    }
    for &name in AMBIENT_AUTH {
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
    use crate::{accounts, provider::tests::assert_capabilities_are_honest};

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
        let program = Path::new(PROGRAM);
        let command = profile_command(program, home);
        assert_eq!(command.get_program(), PROGRAM);
        let envs: std::collections::HashMap<_, _> = command.get_envs().collect();
        assert_eq!(
            envs[std::ffi::OsStr::new(CONFIG_DIR)].map(Path::new),
            Some(home)
        );
        for &name in AMBIENT_AUTH {
            assert_eq!(envs[std::ffi::OsStr::new(name)], None, "{name}");
        }
        let terminal = format!("{:?}", ClaudeAdapter.interactive_terminal(home, program));
        assert!(terminal.contains("/profiles/claude"));
        assert!(terminal.contains("ANTHROPIC_API_KEY"));
        let login = ClaudeAdapter.login_command(home, program).unwrap();
        assert_eq!(login.get_program(), program.as_os_str());
        assert_eq!(login.get_args().collect::<Vec<_>>(), ["auth", "login"]);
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
            Capability::Delegation,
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
        assert!(adapter.open_history(Path::new("/x")).is_err());
    }

    #[test]
    fn a_new_conversation_uses_session_id_and_resumes_after_its_transcript_exists() -> io::Result<()>
    {
        let home = tempfile::tempdir()?;
        let cwd = home.path().canonicalize()?;
        let program = Path::new(PROGRAM);
        let binding = binding_path(home.path(), None);
        let (id, resume) = select_conversation(home.path(), &binding, None, &cwd, &[])?;
        assert!(!resume);
        accounts::write_atomic(&binding, id.to_string().as_bytes())?;

        // Closed before the first message: Claude never wrote a transcript.
        assert_eq!(
            select_conversation(home.path(), &binding, None, &cwd, &[])?,
            (id, false)
        );

        let project = home.path().join("projects").join("-work-repo");
        fs::create_dir_all(&project)?;
        fs::write(
            project.join(format!("{id}.jsonl")),
            serde_json::json!({"cwd":cwd}).to_string(),
        )?;
        assert_eq!(
            select_conversation(home.path(), &binding, None, &cwd, &[])?,
            (id, true)
        );

        let command = format!(
            "{:?}",
            terminal_command(
                program,
                home.path(),
                None,
                Some((&id.to_string(), true)),
                None
            )
        );
        assert!(command.contains(&format!("\"--resume\", \"{id}\"")));
        let command = format!(
            "{:?}",
            terminal_command(
                program,
                home.path(),
                None,
                Some((&id.to_string(), false)),
                None
            )
        );
        assert!(command.contains(&format!("\"--session-id\", \"{id}\"")));
        Ok(())
    }

    #[test]
    fn an_explicit_conversation_is_validated_and_resumed() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let cwd = home.path().canonicalize()?;
        let other = tempfile::tempdir()?;
        let binding = binding_path(home.path(), None);
        let id = uuid::Uuid::new_v4();
        assert!(
            select_conversation(home.path(), &binding, Some(&id.to_string()), &cwd, &[]).is_err()
        );
        let project = home.path().join("projects").join("-test");
        fs::create_dir_all(&project)?;
        let file = project.join(format!("{id}.jsonl"));
        fs::write(&file, serde_json::json!({"cwd":other.path()}).to_string())?;
        assert!(
            select_conversation(home.path(), &binding, Some(&id.to_string()), &cwd, &[]).is_err()
        );
        fs::write(file, serde_json::json!({"cwd":cwd}).to_string())?;
        assert_eq!(
            select_conversation(home.path(), &binding, Some(&id.to_string()), &cwd, &[])?,
            (id, true)
        );
        assert!(select_conversation(home.path(), &binding, Some("../escape"), &cwd, &[]).is_err());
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
        for home in [first.path(), second.path()] {
            let session = ClaudeAdapter.start_session(
                SessionRequest {
                    permission_mode: Default::default(),
                    account: &account(home),
                    conversation: None,
                    checkout: Some(CheckoutRequest {
                        path: work.path(),
                        id: checkout,
                        previous: &[],
                    }),
                    executable: Path::new("/opt/angelos"),
                },
                Path::new(PROGRAM),
            )?;
            let command = format!("{:?}", session.terminal());
            // Each profile only ever sees its own config directory.
            assert!(command.contains(&format!("{:?}", home.as_os_str())));
            let canonical = work.path().canonicalize()?;
            let native = crate::platform::terminal_directory(&canonical);
            assert!(command.contains(&format!("{:?}", native.as_os_str())));
            assert!(!binding_path(home, Some(checkout)).exists());
        }
        Ok(())
    }

    #[test]
    fn unscoped_session_uses_the_platform_home_as_its_working_directory() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let account = account(home.path());
        let expected = std::env::home_dir()
            .unwrap_or_else(|| home.path().to_owned())
            .canonicalize()?;
        let session = ClaudeAdapter.start_session(
            SessionRequest {
                permission_mode: Default::default(),
                account: &account,
                conversation: None,
                checkout: None,
                executable: Path::new("/opt/angelos"),
            },
            Path::new(PROGRAM),
        )?;
        let cwd = crate::platform::terminal_directory(&expected);
        assert!(format!("{:?}", session.terminal()).contains(&format!("{:?}", cwd.as_os_str())));
        Ok(())
    }

    #[test]
    fn a_profile_runs_one_session_at_a_time() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let account = account(home.path());
        let work = tempfile::tempdir()?;
        let checkout = uuid::Uuid::new_v4();
        let request = || SessionRequest {
            permission_mode: Default::default(),
            account: &account,
            conversation: None,
            checkout: Some(crate::provider::CheckoutRequest {
                path: work.path(),
                id: checkout,
                previous: &[],
            }),
            executable: Path::new("/opt/angelos"),
        };
        let program = Path::new(PROGRAM);
        let first = ClaudeAdapter.start_session(request(), program)?;
        let Err(error) = ClaudeAdapter.start_session(request(), program) else {
            panic!("a second session opened for the same profile");
        };
        assert!(matches!(
            error
                .get_ref()
                .and_then(|source| source.downcast_ref::<crate::i18n::UiError>()),
            Some(crate::i18n::UiError::Message {
                key: "profileSessionLocked",
                ..
            })
        ));
        drop(first);
        // A parallel test's fork can hold the released lock until its exec.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            match ClaudeAdapter.start_session(request(), program) {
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

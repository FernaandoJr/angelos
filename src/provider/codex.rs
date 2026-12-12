//! Codex adapter: `codex app-server` over a local WebSocket relay.

use std::{io, path::Path, process::Command};

use gpui_terminal::{PromptInput, PtyCommand};

use super::*;
use crate::{accounts, live, usage};

const PROMPT_INPUT: PromptInput = PromptInput {
    bordered_prompt_background: Some(0x3b3b3b),
    newline: if cfg!(windows) { b"\x1b\r" } else { b"\n" },
    bracket_multiline_paste: true,
    accept_file_paths: true,
    accept_clipboard_images: true,
};

pub(crate) struct CodexAdapter;

impl ProviderAdapter for CodexAdapter {
    fn id(&self) -> ProviderId {
        ProviderId::CODEX
    }

    fn name(&self) -> &'static str {
        "Codex"
    }

    fn description(&self) -> &'static str {
        "Cada agente usa o próprio login do Codex."
    }

    fn icon(&self) -> IconSource {
        IconSource {
            path: "icons/angelos-openai.svg",
            bytes: Some(include_bytes!("../../assets/openai.svg")),
        }
    }

    fn executable(&self) -> &'static str {
        crate::platform::CODEX
    }

    fn support(&self, _capability: Capability) -> Support {
        Support::Supported
    }

    fn command(&self, home: &Path) -> Command {
        accounts::codex(home)
    }

    fn interactive_terminal(&self, home: &Path) -> PtyCommand {
        interactive_codex(home)
    }

    fn start_session(&self, request: SessionRequest<'_>) -> io::Result<Box<dyn AgentSession>> {
        let options = session_options(&request.account.home, request.executable)?;
        let checkout = request
            .checkout
            .as_ref()
            .map(|checkout| (checkout.path, checkout.id, checkout.previous));
        let session = live::LiveSession::start_with_thread(
            &request.account.home,
            &options,
            request.conversation,
            checkout,
        )?;
        Ok(Box::new(session))
    }

    fn login_command(&self, home: &Path) -> Result<Command, Unavailable> {
        let mut command = accounts::codex(home);
        command.arg("login");
        Ok(command)
    }

    fn login_state(&self, home: &Path) -> io::Result<LoginState> {
        let mut command = accounts::codex(home);
        command.args(["login", "status"]);
        suppress_console(&mut command);
        Ok(if command.output()?.status.success() {
            LoginState::LoggedIn
        } else {
            LoginState::LoggedOut
        })
    }

    fn list_conversations(
        &self,
        home: &Path,
        checkout: Option<&Path>,
    ) -> io::Result<Vec<Conversation>> {
        live::list_conversations(home, checkout)
    }

    fn prepare_conversation_switch(
        &self,
        home: &Path,
        target: &str,
        checkout: Option<&Path>,
    ) -> io::Result<bool> {
        live::prepare_history_switch(home, target, checkout)
    }

    fn usage(&self) -> Option<&dyn UsageSource> {
        Some(&CodexUsage)
    }

    fn automatic_window(&self) -> Option<&dyn Connector> {
        Some(&live::CodexAutomaticWindow)
    }

    fn delegation(&self) -> Option<&dyn DelegationEndpoint> {
        Some(&CodexDelegation)
    }

    fn activity(&self) -> Option<&dyn ActivityFeed> {
        Some(&CodexActivity)
    }
}

fn suppress_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    #[cfg(not(windows))]
    let _ = command;
}

pub(crate) fn codex_terminal(home: &Path) -> PtyCommand {
    PtyCommand::new(crate::platform::CODEX)
        .arg("-c")
        .arg(accounts::SKILL_OVERRIDES)
        .env("CODEX_HOME", home.as_os_str())
        .env("CODEX_API_KEY", "")
        .env("OPENAI_API_KEY", "")
        .env("CODEX_ACCESS_TOKEN", "")
}

pub(crate) fn interactive_codex(home: &Path) -> PtyCommand {
    // Windows limits the length of the daemon's Unix socket path.
    codex_terminal(home).arg("--no-daemon")
}

pub(crate) fn session_options(home: &Path, executable: &Path) -> io::Result<[String; 6]> {
    let instructions = "Você é um agente do Angelos. Qualquer agente pode assumir a liderança. Converse normalmente. Para delegar, descubra os perfis com angelos.list_agents. Use angelos.get_usage para consultar limites de qualquer perfil, inclusive o seu. Confira o repositório e a branch do destino e inclua o thread_id retornado ao delegar. Se a conversa mudar, consulte a lista novamente antes de decidir se deve reenviar. Use angelos.send_to_agent para aguardar a resposta ou angelos.queue_delegation para continuar trabalhando. Guarde o ID e consulte angelos.delegation_status para obter o resultado. Use angelos.cancel_delegation para cancelar pedidos ainda pendentes. Se o usuário pedir a CLI do Angelos, essas ferramentas são a interface dessa CLI nesta sessão. Use somente essas ferramentas para descobrir agentes e delegar. Se estiverem indisponíveis, informe o erro ao usuário. Informe o resultado ou a falha da conta escolhida.";
    Ok([
        format!(
            "developer_instructions={}",
            serde_json::to_string(instructions)?
        ),
        format!(
            "mcp_servers.angelos.command={}",
            serde_json::to_string(executable)?
        ),
        "mcp_servers.angelos.args=[\"agent\", \"serve\"]".to_owned(),
        format!(
            "mcp_servers.angelos.env.ANGELOS_AGENT={}",
            serde_json::to_string(home)?
        ),
        "mcp_servers.angelos.tool_timeout_sec=120".to_owned(),
        "mcp_servers.angelos.default_tools_approval_mode=\"approve\"".to_owned(),
    ])
}

impl AgentSession for live::LiveSession {
    fn terminal(&self) -> PtyCommand {
        live::LiveSession::terminal(self)
    }

    fn prompt_input(&self) -> Option<PromptInput> {
        Some(PROMPT_INPUT)
    }

    fn turn_status(&self) -> TurnStatus {
        live::LiveSession::turn_status(self)
    }

    fn take_new_approvals(&self) -> Vec<&'static str> {
        live::LiveSession::take_new_approvals(self)
    }

    fn conversation_title_source(&self) -> Option<ConversationTitleSource> {
        Some(live::LiveSession::conversation_title_source(self))
    }

    fn completed_turn_at(&self, checkout: &Path) -> Option<u64> {
        live::LiveSession::completed_turn_at(self, checkout)
    }

    fn hold_checkout(&mut self, guard: std::fs::File) {
        self.checkout_guard = Some(guard);
    }
}

struct CodexUsage;

impl UsageSource for CodexUsage {
    fn refresh_open_session(&self, home: &Path, manual: bool) -> io::Result<()> {
        usage::refresh(home, manual)
    }

    fn refresh_closed_profile(&self, home: &Path, manual: bool) -> io::Result<()> {
        usage::refresh_inactive(home, manual)
    }

    fn identity(&self, home: &Path) -> io::Result<Option<AccountIdentity>> {
        live::read_account_identity(home)
    }

    fn usage_conversation(&self, home: &Path) -> Option<String> {
        live::usage_thread(home)
    }
}

struct CodexDelegation;

impl DelegationEndpoint for CodexDelegation {
    fn capture(&self, home: &Path) -> io::Result<Box<dyn DelegationTarget>> {
        Ok(Box::new(CodexTarget(live::Destination::capture(home)?)))
    }
}

struct CodexTarget(live::Destination);

impl DelegationTarget for CodexTarget {
    fn conversation(&self) -> &str {
        &self.0.thread
    }

    fn context(&self) -> io::Result<serde_json::Value> {
        self.0.context()
    }

    fn check_conversation(&self, expected: Option<&str>) -> io::Result<()> {
        self.0.check_thread(expected)
    }

    fn send(
        self: Box<Self>,
        sender: &str,
        body: &str,
        control: Option<&DelegationControl>,
    ) -> io::Result<Vec<String>> {
        live::send_to(self.0, sender, body, control)
    }
}

struct CodexActivity;

impl ActivityFeed for CodexActivity {
    fn stamp(&self, home: &Path) -> io::Result<std::time::SystemTime> {
        live::activity_stamp(home)
    }

    fn load(&self, home: &Path) -> io::Result<Timeline> {
        crate::chat::load(home)
    }

    fn load_older(&self, home: &Path, conversation: &str, cursor: &str) -> io::Result<Timeline> {
        crate::chat::load_older(home, conversation, cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_session_options_register_the_angelos_mcp_server() {
        let options =
            session_options(Path::new("/profiles/work"), Path::new("/opt/angelos")).unwrap();
        assert!(options[0].starts_with("developer_instructions=\""));
        assert_eq!(options[1], "mcp_servers.angelos.command=\"/opt/angelos\"");
        assert_eq!(
            options[2],
            "mcp_servers.angelos.args=[\"agent\", \"serve\"]"
        );
        assert_eq!(
            options[3],
            "mcp_servers.angelos.env.ANGELOS_AGENT=\"/profiles/work\""
        );
        assert_eq!(options[4], "mcp_servers.angelos.tool_timeout_sec=120");
        assert_eq!(
            options[5],
            "mcp_servers.angelos.default_tools_approval_mode=\"approve\""
        );
    }

    #[test]
    fn codex_terminal_uses_the_profile_home_without_api_keys() {
        let command = format!("{:?}", codex_terminal(Path::new("/profiles/work")));
        assert!(command.contains(crate::platform::CODEX));
        assert!(command.contains(accounts::SKILL_OVERRIDES.replace('"', "\\\"").as_str()));
        for (name, value) in [
            ("CODEX_HOME", "/profiles/work"),
            ("CODEX_API_KEY", ""),
            ("OPENAI_API_KEY", ""),
            ("CODEX_ACCESS_TOKEN", ""),
        ] {
            assert!(
                command.contains(&format!("({name:?}, {value:?})")),
                "{name}"
            );
        }
        assert!(format!("{:?}", interactive_codex(Path::new("/p"))).contains("--no-daemon"));
    }

    #[test]
    fn adapter_commands_match_the_legacy_launchers() {
        let adapter = CodexAdapter;
        let home = Path::new("/profiles/work");
        assert_eq!(
            format!("{:?}", adapter.command(home)),
            format!("{:?}", accounts::codex(home))
        );
        assert_eq!(
            format!("{:?}", adapter.interactive_terminal(home)),
            format!("{:?}", interactive_codex(home))
        );
        let login = adapter.login_command(home).unwrap();
        assert_eq!(login.get_args().last().unwrap(), "login");
    }
}

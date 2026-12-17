//! Provider contract: the single seam between shared Angelos code (workspace,
//! session routing, MCP, settings) and a concrete agent CLI.
//!
//! Adapters own CLI discovery, launch arguments, auth isolation and protocol
//! translation. Shared code only sees normalized data and explicit capabilities.
//! A provider that lacks a feature answers with a structured [`Unavailable`]
//! instead of a method that pretends to succeed.

use std::{
    borrow::Cow,
    fmt, fs, io,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, OnceLock},
};

use serde::{Deserialize, Serialize};

use crate::{
    accounts::Account,
    automatic_window::Connector,
    chat::Timeline,
    live::{Conversation, ConversationTitleSource, TurnStatus},
    mcp::DelegationControl,
    projects::ActivityGuard,
    usage::AccountIdentity,
};

mod acp;
mod antigravity;
pub(crate) mod catalog;
pub(crate) mod install;
pub(crate) mod claude;
mod claude_live;
mod cli_output;
pub(crate) mod codex;
mod copilot;
mod grok;
mod isolated_home;
mod mcp_config;
mod opencode;

#[cfg(test)]
mod tests;

/// Stable, serializable provider identifier stored with accounts and bindings.
///
/// It is deliberately a string newtype rather than an enum: records written for
/// a provider whose adapter is not installed must round-trip untouched.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(transparent)]
pub struct ProviderId(Cow<'static, str>);

impl ProviderId {
    pub const CODEX: Self = Self::from_static("codex");
    pub const CLAUDE: Self = Self::from_static("claude");

    pub const fn from_static(id: &'static str) -> Self {
        Self(Cow::Borrowed(id))
    }

    pub fn new(id: impl Into<String>) -> Self {
        Self(Cow::Owned(id.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Records written before providers existed belong to Codex.
impl Default for ProviderId {
    fn default() -> Self {
        Self::CODEX
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Capability {
    SignIn,
    ResumeConversation,
    ListConversations,
    Activity,
    Usage,
    AutomaticUsageWindow,
    McpTools,
    Delegation,
}

impl Capability {
    pub const ALL: [Self; 8] = [
        Self::SignIn,
        Self::ResumeConversation,
        Self::ListConversations,
        Self::Activity,
        Self::Usage,
        Self::AutomaticUsageWindow,
        Self::McpTools,
        Self::Delegation,
    ];

    /// Stable machine name, used in diagnostics and MCP payloads.
    pub fn key(self) -> &'static str {
        match self {
            Self::SignIn => "sign_in",
            Self::ResumeConversation => "resume_conversation",
            Self::ListConversations => "list_conversations",
            Self::Activity => "activity",
            Self::Usage => "usage",
            Self::AutomaticUsageWindow => "automatic_usage_window",
            Self::McpTools => "mcp_tools",
            Self::Delegation => "delegation",
        }
    }

    pub(crate) fn label_key(self) -> &'static str {
        match self {
            Self::SignIn => "signIn",
            Self::ResumeConversation => "resumeConversation",
            Self::ListConversations => "listConversations",
            Self::Activity => "activity",
            Self::Usage => "usageAndLimits",
            Self::AutomaticUsageWindow => "automaticUsageWindow",
            Self::McpTools => "useAngelosMcp",
            Self::Delegation => "receiveDelegations",
        }
    }


}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Support {
    Supported,
    Unsupported(&'static str),
}

impl Support {
    pub fn is_supported(self) -> bool {
        matches!(self, Self::Supported)
    }
}

/// Why a provider action cannot run. Existing records stay intact in every case.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Unavailable {
    UnknownProvider(ProviderId),
    CliMissing {
        provider: ProviderId,
        program: String,
    },
    Unsupported {
        provider: ProviderId,
        capability: Capability,
        reason: &'static str,
    },
}

impl Unavailable {
    pub(crate) fn localized(&self, language: crate::i18n::Language) -> String {
        use crate::i18n::{message, translate};
        match self {
            Self::UnknownProvider(id) => message!(language, "unknownProvider", provider = id.to_string()),
            Self::CliMissing { provider, program } => message!(
                language, "providerCliMissing", provider = provider.to_string(), program = program.as_str()
            ),
            Self::Unsupported { provider, capability, reason } => message!(
                language, "unsupportedProviderAction",
                provider = provider.to_string(),
                capability = translate(language, capability.label_key(), None),
                reason = translate(language, reason, None)
            ),
        }
    }
}

impl fmt::Display for Unavailable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.localized(crate::i18n::Language::English))
    }
}

impl std::error::Error for Unavailable {}

impl From<Unavailable> for io::Error {
    fn from(error: Unavailable) -> Self {
        let kind = match error {
            Unavailable::UnknownProvider(_) | Unavailable::CliMissing { .. } => {
                io::ErrorKind::NotFound
            }
            Unavailable::Unsupported { .. } => io::ErrorKind::Unsupported,
        };
        io::Error::new(kind, error)
    }
}

/// Extracts a structured [`Unavailable`] from an I/O error produced by an adapter.
pub fn unavailable_in(error: &io::Error) -> Option<&Unavailable> {
    error.get_ref()?.downcast_ref::<Unavailable>()
}

pub struct CliInfo {
    pub path: PathBuf,
    pub version: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoginState {
    LoggedIn,
    LoggedOut,
}

/// Where a provider's icon lives in the asset catalog.
pub struct IconSource {
    pub path: &'static str,
    /// Embedded bytes when the icon is not part of the shared catalog.
    pub bytes: Option<&'static [u8]>,
}

/// Where a session opens: an optional workspace checkout.
pub struct CheckoutRequest<'a> {
    pub path: &'a Path,
    pub id: uuid::Uuid,
    pub previous: &'a [PathBuf],
}

pub struct SessionRequest<'a> {
    pub(crate) permission_mode: crate::accounts::AgentPermissionMode,
    pub account: &'a Account,
    /// Conversation to open; `None` resumes the saved one or starts fresh.
    pub conversation: Option<&'a str>,
    pub checkout: Option<CheckoutRequest<'a>>,
    /// The Angelos executable, used by providers that wire up its MCP server.
    pub executable: &'a Path,
}

/// A running provider session attached to the embedded terminal.
pub trait AgentSession: Send {
    fn take_quota_failure(&self) -> Option<crate::live::QuotaFailure> {
        None
    }

    fn quota_witness(&self) -> Option<crate::live::QuotaFailure> {
        None
    }

    fn prepare_account_fallback(&mut self, _destination: &Path, _failure: &crate::live::QuotaFailure, _policy: Option<&crate::account_rotation::Policy>) -> io::Result<String> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn confirm_account_fallback(&self, _email: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn account_fallback_stopped(&self) -> bool {
        false
    }

    fn stop_for_sign_in(&mut self) -> io::Result<bool> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn terminal(&self) -> gpui_terminal::PtyCommand;

    /// Input behavior of the provider's TUI; `None` keeps ordinary shell input.
    fn prompt_input(&self) -> Option<gpui_terminal::PromptInput> {
        None
    }

    fn turn_status(&self) -> TurnStatus {
        TurnStatus::Idle
    }

    fn take_new_approvals(&self) -> Vec<&'static str> {
        Vec::new()
    }

    fn conversation_identity(&self) -> Option<crate::live::ConversationIdentity> {
        None
    }

    fn conversation_title_source(&self) -> Option<ConversationTitleSource> {
        None
    }

    fn completed_turn_at(&self, _checkout: &Path) -> Option<u64> {
        None
    }

    /// Confirms that this provider resumed the selected conversation in its new checkout.
    fn confirm_checkout_move(&self) -> io::Result<()> {
        Err(crate::i18n::io_message(io::ErrorKind::Unsupported, "projectChatResumeUnsupported"))
    }

    /// Holds the checkout lock for as long as the session lives.
    fn hold_checkout(&mut self, guard: ActivityGuard);
}

pub trait UsageSource: Send + Sync {
    /// Reads limits through the profile's open Angelos session.
    fn refresh_open_session(&self, home: &Path, manual: bool) -> io::Result<()>;
    /// Reads limits for a profile with no open session.
    fn refresh_closed_profile(&self, home: &Path, manual: bool) -> io::Result<()>;
    fn identity(&self, home: &Path) -> io::Result<Option<AccountIdentity>>;
    /// Providers may have a live session without exposing its token counters.
    fn session_open(&self, home: &Path) -> bool {
        self.usage_conversation(home).is_some()
    }
    /// Conversation whose token usage should be reported, when a session is open.
    fn usage_conversation(&self, home: &Path) -> Option<String>;
}

pub trait DelegationTarget: Send {
    fn conversation(&self) -> &str;
    fn context(&self) -> io::Result<serde_json::Value>;
    fn check_conversation(&self, expected: Option<&str>) -> io::Result<()>;
    fn check_workspace(&self, _chat: uuid::Uuid, _directory: &Path) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "Provider cannot verify the project session."))
    }
    fn send(
        self: Box<Self>,
        sender: &str,
        body: &str,
        control: Option<&DelegationControl>,
    ) -> io::Result<Vec<String>>;
}

pub trait DelegationEndpoint: Send + Sync {
    fn capture(&self, home: &Path) -> io::Result<Box<dyn DelegationTarget>>;

    fn capture_project(&self, home: &Path, _chat: uuid::Uuid) -> io::Result<Box<dyn DelegationTarget>> {
        self.capture(home)
    }
}

pub trait ActivityFeed: Send + Sync {
    fn stamp(&self, home: &Path, chat: uuid::Uuid) -> io::Result<std::time::SystemTime>;
    fn load(&self, home: &Path, chat: uuid::Uuid) -> io::Result<Timeline>;
    fn load_older(&self, home: &Path, chat: uuid::Uuid, conversation: &str, cursor: &str) -> io::Result<Timeline>;
}

pub trait ProviderAdapter: Send + Sync {
    fn can_move_conversation(&self) -> bool {
        false
    }

    fn id(&self) -> ProviderId;
    fn name(&self) -> &'static str;
    /// One sentence for the Providers settings page.
    fn description_key(&self) -> &'static str;
    fn icon(&self) -> IconSource;
    /// Program name looked up on `PATH`.
    fn executable(&self) -> &'static str;
    fn support(&self, capability: Capability) -> Support;

    /// Prepares a freshly created profile directory.
    fn prepare_profile(&self, _home: &Path) -> io::Result<()> {
        Ok(())
    }

    /// Plain interactive CLI in the embedded terminal, outside a tracked session.
    fn interactive_terminal(&self, home: &Path, program: &Path) -> gpui_terminal::PtyCommand;

    fn start_session(
        &self,
        request: SessionRequest<'_>,
        program: &Path,
    ) -> io::Result<Box<dyn AgentSession>>;

    /// Sign-in command for the profile. Sign-in is the only way to authenticate it.
    fn login_command(&self, _home: &Path, _program: &Path) -> Result<Command, Unavailable> {
        Err(self.unsupported(Capability::SignIn))
    }

    fn login_state(&self, home: &Path) -> io::Result<LoginState>;

    fn list_conversations(
        &self,
        _home: &Path,
        _checkout: Option<&Path>,
    ) -> io::Result<Vec<Conversation>> {
        Err(self.unsupported(Capability::ListConversations).into())
    }

    /// Prepares the live session for switching to `target`; `true` means restart it.
    /// Part of the conversation history feature (`ListConversations`).
    fn prepare_conversation_switch(
        &self,
        _home: &Path,
        _target: &str,
        _checkout: Option<&Path>,
    ) -> io::Result<bool> {
        Err(self.unsupported(Capability::ResumeConversation).into())
    }

    fn account_identity(&self, home: &Path) -> io::Result<Option<AccountIdentity>> {
        self.usage().map_or(Ok(None), |source| source.identity(home))
    }

    fn usage(&self) -> Option<&dyn UsageSource> {
        None
    }

    fn automatic_window(&self) -> Option<&dyn Connector> {
        None
    }

    fn delegation(&self) -> Option<&dyn DelegationEndpoint> {
        None
    }

    fn activity(&self) -> Option<&dyn ActivityFeed> {
        None
    }

    /// Handles a CLI hook invocation (`angelos agent hook <provider>`).
    fn handle_hook(&self, _input: &mut dyn io::Read) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "O provedor não usa hooks.",
        ))
    }

    fn unsupported(&self, capability: Capability) -> Unavailable {
        let reason = match self.support(capability) {
            Support::Unsupported(reason) => reason,
            Support::Supported => "providerActionUnavailable",
        };
        Unavailable::Unsupported {
            provider: self.id(),
            capability,
            reason,
        }
    }

    fn installer(&self) -> Option<install::Installer> {
        None
    }

    /// Finds the CLI on `PATH`.
    fn locate(&self) -> Result<PathBuf, Unavailable> {
        let program = self.executable();
        find_in_path(program).ok_or_else(|| Unavailable::CliMissing {
            provider: self.id(),
            program: program.to_owned(),
        })
    }

    /// Finds the CLI and reads its version for display.
    fn detect(&self) -> Result<CliInfo, Unavailable> {
        let path = self.locate()?;
        let (program, script) = cli_invocation(&path);
        let mut command = Command::new(program);
        command.args(script);
        let version =
            cli_output::capture(command.arg("--version"), std::time::Duration::from_secs(15))
                .ok()
                .filter(|(status, _)| status.success())
                .and_then(|(_, output)| self.parse_version(&String::from_utf8_lossy(&output)));
        Ok(CliInfo { path, version })
    }

    fn parse_version(&self, output: &str) -> Option<String> {
        let output = output.trim();
        (!output.is_empty()).then(|| output.to_owned())
    }
}

#[cfg(windows)]
fn find_npm_cli(shim: &str, entry: &str) -> Option<PathBuf> {
    find_in_path("node.exe")?;
    let shim = find_in_path(shim)?;
    let directory = shim.parent()?;
    [directory.join("node_modules"), directory.join("..")]
        .into_iter()
        .map(|modules| modules.join(entry))
        .find(|path| path.is_file())
        .and_then(|path| path.canonicalize().ok())
        .map(|path| crate::platform::terminal_directory(&path).to_owned())
}

fn terminal_for_cli(path: &Path) -> gpui_terminal::PtyCommand {
    let (program, script) = cli_invocation(path);
    let terminal = gpui_terminal::PtyCommand::new(program);
    match script {
        Some(script) => terminal.arg(script),
        None => terminal,
    }
}

fn cli_invocation(path: &Path) -> (PathBuf, Option<&Path>) {
    #[cfg(windows)]
    if path.extension().is_some_and(|ext| ext == "js") {
        let node = find_in_path("node.exe").unwrap_or_else(|| PathBuf::from("node.exe"));
        return (node, Some(path));
    }
    (path.to_owned(), None)
}

pub fn find_in_path(program: &str) -> Option<PathBuf> {
    let program = Path::new(program);
    if program.components().count() > 1 {
        return std::path::absolute(program)
            .ok()
            .filter(|path| executable_file(path));
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(program))
        .find(|candidate| executable_file(candidate))
}

fn executable_file(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return false;
        }
    }
    metadata.is_file()
}

#[derive(Default)]
pub struct Registry {
    adapters: Vec<Arc<dyn ProviderAdapter>>,
}

impl Registry {
    pub fn builtin() -> Self {
        let mut registry = Self::default();
        for adapter in [
            Arc::new(codex::CodexAdapter) as Arc<dyn ProviderAdapter>,
            Arc::new(claude::ClaudeAdapter),
            Arc::new(opencode::OpenCode),
            Arc::new(grok::Grok),
            Arc::new(copilot::Copilot),
            Arc::new(antigravity::Antigravity),
        ] {
            registry
                .register(adapter)
                .expect("built-in provider ids are unique");
        }
        registry
    }

    pub fn register(&mut self, adapter: Arc<dyn ProviderAdapter>) -> Result<(), ProviderId> {
        let id = adapter.id();
        if self.adapters.iter().any(|existing| existing.id() == id) {
            return Err(id);
        }
        self.adapters.push(adapter);
        Ok(())
    }

    pub fn adapters(&self) -> impl Iterator<Item = &Arc<dyn ProviderAdapter>> {
        self.adapters.iter()
    }

    pub fn resolve(&self, id: &ProviderId) -> Result<&Arc<dyn ProviderAdapter>, Unavailable> {
        self.adapters
            .iter()
            .find(|adapter| &adapter.id() == id)
            .ok_or_else(|| Unavailable::UnknownProvider(id.clone()))
    }

    /// Resolves the adapter and requires `capability`, so shared code never
    /// reaches an unsupported action.
    pub fn require(
        &self,
        id: &ProviderId,
        capability: Capability,
    ) -> Result<&Arc<dyn ProviderAdapter>, Unavailable> {
        let adapter = self.resolve(id)?;
        match adapter.support(capability) {
            Support::Supported => Ok(adapter),
            Support::Unsupported(_) => Err(adapter.unsupported(capability)),
        }
    }

    pub fn supports(&self, id: &ProviderId, capability: Capability) -> bool {
        self.resolve(id)
            .is_ok_and(|adapter| adapter.support(capability).is_supported())
    }

    pub fn start_session(&self, request: SessionRequest<'_>) -> io::Result<Box<dyn AgentSession>> {
        let adapter = self.resolve(&request.account.provider)?;
        let program = adapter.locate()?;
        adapter.start_session(request, &program)
    }
}

/// Entry point of `angelos agent hook <provider>`. Hooks must never disturb the
/// CLI that runs them, so failures are logged and swallowed.
pub fn run_hook(provider: Option<String>) -> io::Result<()> {
    let result = provider
        .map(ProviderId::new)
        .ok_or_else(|| io::Error::other("Informe o provedor do hook."))
        .and_then(|id| Ok(registry().resolve(&id)?.clone()))
        .and_then(|adapter| adapter.handle_hook(&mut io::stdin()));
    if let Err(error) = result {
        crate::diagnostics::event(
            "provider.hook.failed",
            serde_json::json!({"error_kind": format!("{:?}", error.kind())}),
        );
    }
    Ok(())
}

/// Instructions that teach an agent how to use the Angelos MCP tools.
pub(crate) const AGENT_INSTRUCTIONS: &str = "Você é um agente do Angelos. Qualquer agente pode assumir a liderança. Converse normalmente. Para delegar, descubra os chats do projeto atual com angelos.list_agents. Para outro projeto, consulte angelos.list_projects e passe project_id a angelos.list_agents. Use o chat_id retornado para escolher a conversa exata. Use angelos.get_usage para consultar limites de qualquer perfil, inclusive o seu. Confira o repositório e a branch do destino e inclua o thread_id retornado ao delegar. Se a conversa mudar, consulte a lista novamente antes de decidir se deve reenviar. Se o chat estiver fechado e aceitar delegações, use chat_id e open_if_closed=true em angelos.send_to_agent para abrir a conversa em segundo plano. Use angelos.send_to_agent para aguardar a resposta ou angelos.queue_delegation para continuar trabalhando. Guarde o ID e consulte angelos.delegation_status para obter o resultado. Use angelos.cancel_delegation para cancelar pedidos ainda pendentes. Se o usuário pedir a CLI do Angelos, essas ferramentas são a interface dessa CLI nesta sessão. Use somente essas ferramentas para descobrir agentes e delegar. Se estiverem indisponíveis, informe o erro ao usuário. Informe o resultado ou a falha da conta escolhida.";

/// The registry of built-in adapters.
pub fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(Registry::builtin)
}

/// Provider title or the raw id for providers without an installed adapter.
pub fn display_name(id: &ProviderId) -> String {
    registry()
        .resolve(id)
        .map_or_else(|_| id.to_string(), |adapter| adapter.name().to_owned())
}

//! Codex adapter: `codex app-server` over a local WebSocket relay.

use std::{io, path::Path, process::Command};

use gpui_terminal::{PromptInput, PtyCommand};

use super::*;
use crate::{live, usage};

#[path = "codex_sign_in.rs"]
pub(crate) mod sign_in;

pub(crate) const PROGRAM: &str = if cfg!(windows) { "codex.exe" } else { "codex" };
const SKILL_OVERRIDES: &str =
    r#"skills.config=[{name="orca-cli",enabled=false},{name="orca-computer-use",enabled=false}]"#;
const AMBIENT_CREDENTIALS: [&str; 3] = ["CODEX_API_KEY", "OPENAI_API_KEY", "CODEX_ACCESS_TOKEN"];

pub(crate) const PROMPT_INPUT: PromptInput = PromptInput {
    bordered_prompt_background: Some(0x3b3b3b),
    // Codex's fallback fill for submitted prompts (also xterm color 238).
    history_prompt_background: Some(0x444444),
    newline: if cfg!(windows) { b"\x1b\r" } else { b"\n" },
    bracket_multiline_paste: true,
    accept_file_paths: true,
    accept_clipboard_images: true,
};

pub(crate) struct CodexAdapter;

impl ProviderAdapter for CodexAdapter {
    fn can_move_conversation(&self) -> bool {
        true
    }

    fn metadata(&self) -> &'static ProviderMetadata {
        static METADATA: ProviderMetadata = ProviderMetadata {
            id: ProviderId::CODEX,
            name: "Codex",
            description_key: "codexDescription",
            icon_path: "icons/angelos-openai.svg",
            icon_bytes: Some(include_bytes!("../../assets/openai.svg")),
            executable: PROGRAM,
            documentation: Some("https://learn.chatgpt.com/docs/codex/cli"),
            setup: Some("https://github.com/openai/codex#install-and-run-codex-cli"),
        };
        &METADATA
    }

    fn support(&self, _capability: Capability) -> Support {
        Support::Supported
    }

    fn interactive_terminal(&self, home: &Path, program: &Path) -> PtyCommand {
        interactive_codex(program, home)
    }

    fn start_session(
        &self,
        request: SessionRequest<'_>,
        program: &Path,
    ) -> io::Result<Box<dyn AgentSession>> {
        let mut options = Vec::from(session_options(&request.account.home, request.executable)?);
        if let Some(data) = crate::preview::data() {
            options.push(format!(
                "mcp_servers.angelos.env.{}={}",
                crate::preview::CHILD_DATA_ENV,
                serde_json::to_string(data)?,
            ));
        }
        if let Some(checkout) = &request.checkout {
            options.push(format!(
                "mcp_servers.angelos.env.ANGELOS_PROJECT_CHAT=\"{}\"",
                checkout.id
            ));
        }
        let checkout = request
            .checkout
            .as_ref()
            .map(|checkout| (checkout.path, checkout.id, checkout.previous));
        let session = live::LiveSession::start_with_thread(
            program,
            &request.account.home,
            &options,
            request.conversation,
            checkout,
            request.permission_mode,
        )?;
        Ok(Box::new(session))
    }

    fn login_command(&self, home: &Path, program: &Path) -> Result<Command, Unavailable> {
        let mut command = profile_command(program, home);
        command.arg("login");
        Ok(command)
    }

    fn login_state(&self, home: &Path) -> io::Result<LoginState> {
        let mut command = profile_command(&self.locate()?, home);
        let (status, _) = cli_output::capture(
            command.args(["login", "status"]),
            std::time::Duration::from_secs(15),
        )?;
        Ok(if status.success() {
            LoginState::LoggedIn
        } else {
            LoginState::LoggedOut
        })
    }

    fn open_history(&self, home: &Path) -> io::Result<Box<dyn ConversationHistory>> {
        Ok(Box::new(live::RolloutHistory::new(home.to_owned())))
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
}

pub(crate) fn profile_command(program: &Path, home: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .args(["-c", SKILL_OVERRIDES])
        .env("CODEX_HOME", home);
    for key in AMBIENT_CREDENTIALS {
        command.env_remove(key);
    }
    command
}

pub(crate) fn codex_terminal(program: &Path, home: &Path) -> PtyCommand {
    let command = PtyCommand::new(program)
        .arg("-c")
        .arg(SKILL_OVERRIDES)
        .env("CODEX_HOME", home.as_os_str());
    AMBIENT_CREDENTIALS
        .into_iter()
        .fold(command, |command, key| command.env(key, ""))
}

pub(crate) fn interactive_codex(program: &Path, home: &Path) -> PtyCommand {
    // Windows limits the length of the daemon's Unix socket path.
    codex_terminal(program, home).arg("--no-daemon")
}

pub(crate) fn session_options(home: &Path, executable: &Path) -> io::Result<[String; 6]> {
    let instructions = AGENT_INSTRUCTIONS;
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

impl AgentRuntime for live::LiveSession {
    fn take_quota_failure(&self) -> Option<live::QuotaFailure> {
        live::LiveSession::take_quota_failure(self)
    }

    fn current_quota_failure(&self) -> Option<crate::live::QuotaFailure> {
        live::LiveSession::current_quota_failure(self)
    }

    fn quota_witness(&self) -> Option<live::QuotaFailure> {
        live::LiveSession::quota_witness(self)
    }

    fn prepare_account_fallback(
        &mut self,
        destination: &Path,
        failure: &live::QuotaFailure,
        policy: Option<&crate::account_rotation::Policy>,
    ) -> io::Result<live::AccountHandoff> {
        live::LiveSession::prepare_account_fallback(self, destination, failure, policy)
    }

    fn confirm_account_fallback(
        &self,
        email: &str,
        unfinished: bool,
    ) -> io::Result<Option<live::AccountContinuation>> {
        live::LiveSession::confirm_account_fallback(self, email, unfinished)
    }

    fn account_fallback_stopped(&self) -> bool {
        live::LiveSession::account_fallback_stopped(self)
    }

    fn stop_for_sign_in(&mut self) -> io::Result<bool> {
        live::LiveSession::stop_for_sign_in(self)
    }

    fn confirm_checkout_move(&self) -> io::Result<()> {
        live::LiveSession::confirm_checkout_move(self)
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

    fn conversation_identity(&self) -> Option<crate::live::ConversationIdentity> {
        live::LiveSession::conversation_identity(self)
    }

    fn conversation_title_source(&self) -> Option<ConversationTitleSource> {
        Some(live::LiveSession::conversation_title_source(self))
    }

    fn completed_turn_at(&self, checkout: &Path) -> Option<u64> {
        live::LiveSession::completed_turn_at(self, checkout)
    }
}

impl AgentSession for live::LiveSession {
    fn terminal(&self) -> PtyCommand {
        live::LiveSession::terminal(self)
    }

    fn hold_checkout(&mut self, guard: ActivityGuard) {
        self.checkout_guard = Some(guard);
    }
}

struct CodexUsage;

impl UsageSource for CodexUsage {
    fn refresh_open_session(&self, home: &Path, manual: bool) -> io::Result<()> {
        refresh_usage(home, manual, live::read_rate_limits)
    }

    fn refresh_closed_profile(&self, home: &Path, manual: bool) -> io::Result<()> {
        refresh_usage(home, manual, live::read_inactive_profile_limits)
    }

    fn identity(&self, home: &Path) -> io::Result<Option<AccountIdentity>> {
        live::read_account_identity(home)
    }

    fn session_open(&self, home: &Path) -> bool {
        live::account_session_open(home)
    }

    fn usage_conversation(&self, home: &Path) -> Option<String> {
        live::usage_thread(home)
    }
}

struct CodexDelegation;

pub(crate) fn refresh_usage(
    home: &Path,
    manual: bool,
    read: impl FnOnce(&Path) -> io::Result<serde_json::Value>,
) -> io::Result<()> {
    usage::refresh_with(home, manual, |home| {
        let response = read(home)?;
        let groups = &response["rateLimitsByLimitId"];
        let mut result = decode_sparse_usage(primary_rate_limits(&response))?;
        result.other_limits = groups
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(id, _)| id.as_str() != "codex")
            .filter_map(|(id, value)| {
                let pair: usage::LimitPair = serde_json::from_value(value.clone()).ok()?;
                pair.windows().next()?;
                Some((id.to_owned(), pair))
            })
            .collect();
        Ok(result)
    })
}

fn primary_rate_limits(response: &serde_json::Value) -> &serde_json::Value {
    response["rateLimitsByLimitId"]
        .get("codex")
        .unwrap_or(&response["rateLimits"])
}

#[cfg(test)]
fn reserve_has_quota(response: &serde_json::Value, now: u64) -> io::Result<bool> {
    reserve_meets_policy(response, now, None)
}

pub(crate) fn reserve_meets_policy(
    response: &serde_json::Value,
    now: u64,
    policy: Option<&crate::account_rotation::Policy>,
) -> io::Result<bool> {
    let limits = decode_sparse_usage(primary_rate_limits(response))?.pair;
    if let Some(policy) = policy {
        return Ok(policy.reserve_score(limits.windows(), now).is_some());
    }
    Ok(limits.windows().next().is_some()
        && limits.windows().all(|window| {
            window.resets_at.is_none_or(|reset| reset > now)
                && window
                    .precise_used_percent
                    .unwrap_or(f64::from(window.used_percent))
                    < 100.0
        }))
}

#[test]
fn live_reserve_check_applies_the_same_weekly_exhaustion_rule_as_ranking() -> io::Result<()> {
    use serde_json::json;

    let snapshot = |weekly_reset| {
        json!({"rateLimitsByLimitId": {"codex": {
            "primary": {"usedPercent": 10, "windowDurationMins": 300, "resetsAt": 300},
            "secondary": {"usedPercent": 100, "windowDurationMins": 10080, "resetsAt": weekly_reset}
        }}})
    };
    let policy = crate::account_rotation::Policy::default();
    assert!(!reserve_meets_policy(&snapshot(201), 200, Some(&policy))?);
    assert!(reserve_meets_policy(&snapshot(200), 200, Some(&policy))?);
    Ok(())
}

#[test]
fn reserve_requires_a_nonexpired_window_with_remaining_quota() -> io::Result<()> {
    use serde_json::json;

    let snapshot = |used, resets| {
        json!({
            "rateLimitsByLimitId": {"codex": {"primary": {"usedPercent": used, "resetsAt": resets}}}
        })
    };
    assert!(reserve_has_quota(&snapshot(45, 200), 100)?);
    assert!(!reserve_has_quota(&snapshot(100, 200), 100)?);
    assert!(!reserve_has_quota(&snapshot(45, 100), 100)?);
    assert!(!reserve_has_quota(&json!({"rateLimits":{}}), 100)?);
    Ok(())
}

pub(crate) fn decode_sparse_usage(
    snapshot: &serde_json::Value,
) -> io::Result<usage::LimitObservation> {
    Ok(usage::LimitObservation {
        primary_id: "codex".into(),
        pair: serde_json::from_value(snapshot.clone())?,
        other_limits: Default::default(),
    })
}

impl DelegationEndpoint for CodexDelegation {
    fn capture(&self, home: &Path) -> io::Result<Box<dyn DelegationTarget>> {
        Ok(Box::new(CodexTarget(live::Destination::capture(
            home, None,
        )?)))
    }
    fn capture_project(
        &self,
        home: &Path,
        chat: uuid::Uuid,
    ) -> io::Result<Box<dyn DelegationTarget>> {
        Ok(Box::new(CodexTarget(live::Destination::capture(
            home,
            Some(chat),
        )?)))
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

    fn check_workspace(&self, chat: uuid::Uuid, directory: &Path) -> io::Result<()> {
        self.0.check_workspace(chat, directory)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_command_isolates_the_profile() {
        let home = Path::new("/profiles/work");
        let command = profile_command(Path::new(PROGRAM), home);
        assert_eq!(command.get_program(), PROGRAM);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["-c", SKILL_OVERRIDES]
        );
        let envs: std::collections::HashMap<_, _> = command.get_envs().collect();
        assert_eq!(
            envs[std::ffi::OsStr::new("CODEX_HOME")].map(Path::new),
            Some(home),
        );
        for removed in AMBIENT_CREDENTIALS {
            assert_eq!(envs[std::ffi::OsStr::new(removed)], None, "{removed}");
        }
    }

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
        let program = Path::new(PROGRAM);
        let command = format!("{:?}", codex_terminal(program, Path::new("/profiles/work")));
        assert!(command.contains(PROGRAM));
        assert!(command.contains(SKILL_OVERRIDES.replace('"', "\\\"").as_str()));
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
        assert!(
            format!("{:?}", interactive_codex(program, Path::new("/p"))).contains("--no-daemon")
        );
    }

    #[test]
    fn adapter_commands_match_the_legacy_launchers() {
        let adapter = CodexAdapter;
        let home = Path::new("/profiles/work");
        let program = Path::new(PROGRAM);
        assert_eq!(
            format!("{:?}", adapter.interactive_terminal(home, program)),
            format!("{:?}", interactive_codex(program, home))
        );
        assert_eq!(
            adapter
                .login_command(home, program)
                .unwrap()
                .get_args()
                .last()
                .unwrap(),
            "login"
        );
    }
}

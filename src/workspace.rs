mod account_rotation;
mod archive;
mod checkout_terminal;
mod codex_sign_in;
mod git_panel;
mod history;
mod initialization;
mod navigation_save;
mod onboarding;
mod profile_runtime;
mod profile_settings;
mod project_chat_launch;
mod project_preferences;
mod projects;
mod session_watch;
mod tabs;
mod terminal_controls;
mod update_flow;
mod usage_watch;
mod worktrees;

pub(crate) use codex_sign_in::CodexSignIn;

use crate::diagnostics;
use serde_json::json;
use std::{env, io, path::PathBuf};

use gpui_kit::component::input::{InputEvent, InputState, NumberStep, TextareaState};
use gpui_kit::*;
use gpui_terminal::{PtyCommand, PtyTransport, TerminalBuilder, TerminalEvent, TerminalView};
use uuid::Uuid;

use crate::{
    accounts::{self, Account, AccountId, WorkspaceState},
    automatic_window::CheckRecord,
    i18n::UiError,
    live,
    provider::{self, AgentRuntime, AgentSession, Capability, ProviderId},
    settings::SettingsPage,
    updates::{self, UpdateCheck, UpdateCheckSource},
    usage::{self, ProfileUsage},
};

pub(crate) type Terminal = TerminalView<TerminalTransport>;

pub(crate) enum TerminalTransport {
    Local(PtyTransport),
    Host(crate::terminal_host::HostTransport),
}

impl gpui_terminal::Transport for TerminalTransport {
    fn write(&mut self, bytes: &[u8]) -> gpui_terminal::Result<()> {
        match self {
            Self::Local(transport) => transport.write(bytes),
            Self::Host(transport) => transport.write(bytes),
        }
    }

    fn resize(&mut self, size: gpui_terminal::GridSize) -> gpui_terminal::Result<()> {
        match self {
            Self::Local(transport) => transport.resize(size),
            Self::Host(transport) => transport.resize(size),
        }
    }

    fn terminate(&mut self) -> gpui_terminal::Result<()> {
        match self {
            Self::Local(transport) => transport.terminate(),
            Self::Host(transport) => transport.terminate(),
        }
    }

    fn process_id(&self) -> Option<u32> {
        match self {
            Self::Local(transport) => transport.process_id(),
            Self::Host(transport) => transport.process_id(),
        }
    }
}

pub(crate) enum TerminalTitle {
    Named(String),
    Shell {
        key: &'static str,
        folder: Option<String>,
    },
}

impl TerminalTitle {
    pub(crate) fn localized(&self, language: crate::i18n::Language) -> String {
        use crate::i18n::{message, translate};

        match self {
            Self::Named(name) => name.clone(),
            Self::Shell { key, folder } => {
                let shell = translate(language, key, None);
                match folder {
                    Some(folder) => message!(
                        language,
                        "terminalInFolder",
                        shell = shell,
                        folder = folder.as_str()
                    ),
                    None => shell,
                }
            }
        }
    }
}

struct CheckoutTerminal {
    project: Uuid,
    checkout: PathBuf,
    directory: PathBuf,
    _guard: Option<crate::projects::ActivityGuard>,
}

actions!(
    angelos,
    [
        CloseTab,
        SearchAgents,
        ToggleSidebar,
        ShowAccounts,
        CreateWorkspace,
        FindTerminal,
        SplitTerminalRight,
        SplitTerminalDown,
        FocusOtherTerminal,
        ExpandTerminal,
        PreviousWorkspace,
        NextWorkspace
    ]
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    ProjectChat { project: Uuid, chat: Uuid },
    Terminal(Uuid),
}

pub(crate) use crate::project_sessions::SplitDirection;

pub(crate) struct TerminalSplit {
    pub(crate) owner: Tab,
    pub(crate) view: Entity<Terminal>,
    pub(crate) direction: SplitDirection,
    pub(crate) ratio: f32,
    pub(crate) expanded: Option<bool>,
    hosted: Option<(Option<Uuid>, Uuid)>,
}

pub(crate) enum AgentState {
    Starting {
        _task: Task<()>,
    },
    Ready {
        terminal: Entity<Terminal>,
        live: Box<dyn AgentRuntime>,
        conversation_title: Option<String>,
        turn_status: live::TurnStatus,
        _subscription: Subscription,
    },
    Failed(UiError),
}

enum UsageRefresh {
    All,
    Provider(ProviderId),
    Profile(AccountId),
}

pub(crate) struct Workspace {
    terminal_checkout_guards: std::collections::HashMap<Uuid, CheckoutTerminal>,
    pub(crate) expanded_projects: std::collections::HashSet<Uuid>,
    pub(crate) show_archived: bool,
    pub(crate) archive_batch: Option<(Uuid, Vec<crate::projects::ArchiveCandidate>)>,
    pub(crate) branch_removal: Option<(Uuid, Uuid)>,
    pub(crate) archived_checkouts: Vec<crate::projects::ManagedCheckout>,
    pub(crate) archive_busy: bool,
    pub(crate) project_dialog_open: bool,
    pub(crate) clone_open: bool,
    pub(crate) clone_inputs: [Entity<InputState>; 2],
    pub(crate) clone_in_progress: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) selected_project: Option<Uuid>,
    pub(crate) git_panel: git_panel::GitPanelState,
    pub(crate) projects: Vec<crate::projects::Project>,
    pub(crate) project_agents: std::collections::HashMap<Uuid, AgentState>,
    stopping_hosted_chats: std::collections::HashSet<Uuid>,
    project_chat_paths: std::collections::HashMap<Uuid, PathBuf>,
    pub(crate) project_sessions: Option<crate::project_sessions::ProjectSessions>,
    pub(crate) worktree_branch: Entity<InputState>,
    pub(crate) worktree_name: Entity<InputState>,
    pub(crate) worktree_base: Entity<InputState>,
    pub(crate) worktree_form: Option<Uuid>,
    pub(crate) worktree_review: Option<crate::projects::CheckoutCreation>,
    pub(crate) use_existing_branch: bool,
    pub(crate) worktree_creating: bool,
    pub(crate) editing_project: Option<Uuid>,
    pub(crate) project_preferences_inputs: [Entity<InputState>; 4],
    pub(crate) project_identity_inputs: [Entity<InputState>; 3],
    pub(crate) saving_project: bool,
    pub(crate) default_inputs: [Entity<InputState>; 3],
    pub(crate) hide_external_worktrees: Option<bool>,
    pub(crate) project_scan: Option<bool>,
    pub(crate) project_agent: Option<AccountId>,
    archive_counts: std::collections::HashMap<Uuid, usize>,
    scan_task: Option<Task<()>>,
    project_refreshes: std::collections::HashMap<Uuid, Uuid>,
    pub(crate) project_worktrees:
        std::collections::HashMap<Uuid, Vec<crate::projects::ManagedCheckout>>,
    project_checkouts: std::collections::HashMap<Uuid, Result<Vec<crate::git::Checkout>, String>>,
    pub(crate) history_search: Entity<InputState>,
    history: history::HistoryState,
    pub(crate) settings_page: Option<SettingsPage>,
    onboarding: Option<onboarding::Onboarding>,
    onboarding_handoff: Option<std::time::Instant>,
    onboarding_system_preferences: Option<crate::onboarding::SystemPreferences>,
    #[cfg(feature = "whatsapp")]
    pub(crate) whatsapp: Option<crate::whatsapp::Bridge>,
    #[cfg(feature = "whatsapp")]
    pub(crate) whatsapp_status: crate::whatsapp::Snapshot,
    pub(crate) project_identity: crate::project_identity::Editor,
    pub(crate) terminal_font_picker: Option<Entity<crate::settings::TerminalFontPicker>>,
    pub(crate) settings_search: Entity<InputState>,
    pub(crate) ui_zoom_input: Entity<InputState>,
    pub(crate) rotation_threshold_input: Entity<InputState>,
    pub(crate) rotation_selector_widths:
        std::rc::Rc<std::cell::RefCell<std::collections::HashMap<&'static str, Pixels>>>,
    pub(crate) terminal_zoom_input: Entity<InputState>,
    pub(crate) usage_schedule_error: Option<UiError>,
    pub(crate) expanded_provider_account: Option<AccountId>,
    pub(crate) deleting_provider_account: Option<AccountId>,
    pub(crate) usage_schedule_input: Option<Entity<InputState>>,
    pub(crate) editing_usage_window_target: bool,
    pub(crate) usage_schedule_history: std::collections::HashMap<AccountId, Vec<CheckRecord>>,
    usage_schedule_running: std::collections::HashSet<AccountId>,
    pub(crate) local_profile_name: Entity<InputState>,
    pub(crate) local_profile_email: Entity<InputState>,
    local_profile_save: Option<Task<()>>,
    pub(crate) local_profile_photo: Option<std::sync::Arc<Image>>,
    pub(crate) local_profile_photo_pending: bool,
    pub(crate) local_profile_error: Option<crate::local_profile::ProfileError>,
    pub(crate) update_check: UpdateCheck,
    pub(crate) update_transfer: updates::Transfer,
    pub(crate) update_target: Option<updates::install::Target>,
    pub(crate) update_feedback: Option<&'static str>,
    pub(crate) update_restart_args: Vec<std::ffi::OsString>,
    update_exit_gate: Option<std::process::ChildStdin>,
    pub(crate) browser_logins: std::collections::HashMap<AccountId, Option<bool>>,
    pub(crate) codex_sign_ins: std::collections::HashMap<AccountId, CodexSignIn>,
    pub(crate) profile_checks:
        std::collections::HashMap<AccountId, Option<Result<ProfileHealth, UiError>>>,
    pub(crate) usage: std::collections::HashMap<AccountId, ProfileUsage>,
    pub(crate) usage_refreshing: bool,
    pub(crate) usage_provider: Option<crate::provider::ProviderId>,
    usage_poll_running: bool,
    usage_manual: Option<UsageRefresh>,
    usage_wake: Option<futures_channel::oneshot::Sender<()>>,
    pub(crate) usage_now: u64,
    pub(crate) rotation_attempts:
        std::collections::HashMap<Uuid, crate::account_rotation::RotationAttempt>,
    pub(crate) accounts: Vec<Account>,
    pub(crate) layout: WorkspaceState,
    navigation_writes: std::sync::Arc<navigation_save::NavigationWrites>,
    navigation_save_task: Option<Task<()>>,
    pub(crate) theme_inbox: crate::theme_ai::Inbox,
    pub(crate) loading_theme_request: Option<uuid::Uuid>,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: Option<Tab>,
    navigation: tabs::TabNavigation,
    pub(crate) snippet_name: Entity<InputState>,
    pub(crate) snippet_text: Entity<TextareaState>,
    pub(crate) snippet_project_only: bool,
    pub(crate) terminal_find: Entity<InputState>,
    pub(crate) terminal_find_target: Option<Entity<Terminal>>,
    pub(crate) terminal_find_case: bool,
    pub(crate) terminal_find_regex: bool,
    pub(crate) terminal_find_error: Option<gpui_terminal::FindError>,
    pub(crate) terminal_match: Option<(usize, usize)>,
    pub(crate) split_terminals: Vec<TerminalSplit>,
    pub(crate) terminals: Vec<(Uuid, TerminalTitle, Result<Entity<Terminal>, UiError>)>,
    pub(crate) account_name: Entity<InputState>,
    pub(crate) search: Entity<InputState>,
    pub(crate) rename_account_name: Entity<InputState>,
    /// Provider chosen for the account being added.
    adding_provider: Option<ProviderId>,
    pub(crate) saving_account: bool,
    provider_cli: std::collections::HashMap<ProviderId, profile_settings::ProviderCli>,
    pub(crate) error: Option<UiError>,
    pub(crate) focus: FocusHandle,
    pub(crate) narrow_sidebar_open: bool,
}

impl Workspace {
    pub(crate) fn bind_keys(cx: &mut App) {
        cx.bind_keys([
            KeyBinding::new("ctrl-shift-d", SplitTerminalRight, Some("Angelos")),
            KeyBinding::new("alt-shift-d", SplitTerminalDown, Some("Angelos")),
            KeyBinding::new("ctrl-shift-j", FocusOtherTerminal, Some("Angelos")),
            KeyBinding::new("ctrl-shift-m", ExpandTerminal, Some("Angelos")),
            KeyBinding::new("ctrl-f", FindTerminal, Some("Angelos")),
            KeyBinding::new("ctrl-n", CreateWorkspace, Some("Angelos")),
            KeyBinding::new("ctrl-shift-up", PreviousWorkspace, Some("Angelos")),
            KeyBinding::new("ctrl-shift-down", NextWorkspace, Some("Angelos")),
            KeyBinding::new("ctrl-shift-w", CloseTab, Some("Angelos")),
            KeyBinding::new("ctrl-k", SearchAgents, Some("Angelos")),
            KeyBinding::new("ctrl-b", ToggleSidebar, Some("Angelos")),
            KeyBinding::new("ctrl-,", ShowAccounts, Some("Angelos")),
            KeyBinding::new("ctrl-,", ShowAccounts, Some("AngelosSettings")),
        ]);
    }

    fn watch_notifications(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        use crate::i18n::{Language, message};
        use gpui_kit::component::{WindowExt, notification::Notification};
        cx.spawn_in(window, async move |this, cx| {
            let mut cursor = crate::delegations::NotificationCursor::default();
            let mut last_failure = None;
            loop {
                let Ok(enabled) = this.update_in(cx, |this, _, _| {
                    this.layout.notify_delegation_success || this.layout.notify_delegation_failure
                }) else {
                    break;
                };
                let (next, result) = cx
                    .background_spawn(async move {
                        let result = cursor.poll(enabled, std::time::SystemTime::now());
                        (cursor, result)
                    })
                    .await;
                cursor = next;
                let failure = result.as_ref().err().map(io::Error::kind);
                if failure != last_failure {
                    if let Some(kind) = failure {
                        diagnostics::event(
                            "workspace.delegation.read_failed",
                            json!({"kind": format!("{kind:?}")}),
                        );
                    }
                    last_failure = failure;
                }
                if let Ok(rows) = result {
                    let _ = this.update_in(cx, |this, window, cx| {
                        let language = Language::resolve(this.layout.language);
                        let agent = message!(language, "genericAgent");
                        for row in rows {
                            let name = row.recipient.as_deref().unwrap_or(&agent);
                            let note = match row.outcome {
                                Some(true) if this.layout.notify_delegation_success => {
                                    Notification::success(message!(
                                        language,
                                        "delegationCompletedFor",
                                        name = name
                                    ))
                                }
                                Some(false) if this.layout.notify_delegation_failure => {
                                    Notification::error(message!(
                                        language,
                                        "delegationFailedFor",
                                        name = name
                                    ))
                                }
                                _ => continue,
                            };
                            window.push_notification(note, cx);
                            diagnostics::event(
                                "workspace.delegation.notification",
                                json!({"call": row.trace, "ok": row.outcome}),
                            );
                        }
                    });
                }
                let _ = this.update_in(cx, |this, window, cx| {
                    let language = Language::resolve(this.layout.language);
                    let agent = message!(language, "genericAgent");
                    for (chat, state) in &this.project_agents {
                        let AgentState::Ready { live, .. } = state else {
                            continue;
                        };
                        let approvals = live.take_new_approvals();
                        if !this.layout.notify_approval_pending {
                            continue;
                        }
                        let account = this
                            .project_sessions
                            .as_ref()
                            .and_then(|state| {
                                state
                                    .projects
                                    .values()
                                    .find_map(|session| session.chats().get(chat))
                            })
                            .and_then(|binding| this.agent(&binding.account));
                        for kind in approvals {
                            let name =
                                account.map_or(agent.as_str(), |account| account.name.as_str());
                            window.push_notification(
                                Notification::warning(message!(
                                    language,
                                    "agentAwaitingApproval",
                                    name = name,
                                    kind = crate::i18n::translate(language, kind, None)
                                )),
                                cx,
                            );
                            diagnostics::event(
                                "workspace.approval.notification",
                                json!({"chat": chat, "kind": kind}),
                            );
                        }
                    }
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(3))
                    .await;
            }
        })
    }

    #[cfg(windows)]
    pub(crate) fn has_active_agent_turns(&self) -> bool {
        self.project_agents.values().any(|state| {
            matches!(
                state,
                AgentState::Ready { live, .. } if live.turn_status() == live::TurnStatus::Working
            )
        })
    }

    fn watch_requested_chat_opens(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let Ok(data) = crate::platform::data_dir() else {
                return;
            };
            let mut accepted = std::collections::HashSet::new();
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(400))
                    .await;
                let data = data.clone();
                let requests = cx
                    .background_spawn(async move { crate::mcp::pending_chat_opens(&data) })
                    .await;
                accepted.retain(|path| requests.iter().any(|(request, _)| request == path));
                let Ok(failures) = this.update_in(cx, |this, window, cx| {
                    let mut failures = Vec::new();
                    for (path, request) in requests {
                        let valid = this
                            .project_chat_account(request.project, request.chat)
                            .is_some_and(|account| {
                                account.id == request.account
                                    && provider::registry()
                                        .supports(&account.provider, Capability::Delegation)
                            });
                        let failure = if !valid {
                            Some("The destination project chat is no longer available.".into())
                        } else {
                            if !this.archive_busy
                                && !this.codex_sign_ins.contains_key(&request.account)
                                && accepted.insert(path.clone())
                            {
                                this.start_project_chat(request.project, request.chat, window, cx);
                            }
                            match this.project_agents.get(&request.chat) {
                                Some(AgentState::Failed(error)) => Some(error.localized(
                                    crate::i18n::Language::resolve(this.layout.language),
                                )),
                                _ => None,
                            }
                        };
                        if let Some(error) = failure {
                            failures.push((path, error));
                        }
                    }
                    failures
                }) else {
                    break;
                };
                if !failures.is_empty() {
                    cx.background_spawn(async move {
                        for (path, error) in failures {
                            if let Ok(mut file) = tempfile::NamedTempFile::new_in(&path) {
                                use std::io::Write as _;
                                if file.write_all(error.as_bytes()).is_ok() {
                                    let _ = file.persist(path.join("failure"));
                                }
                            }
                        }
                    })
                    .await;
                }
            }
        })
    }

    pub(crate) fn schedule_workspace_scans(&mut self, cx: &mut Context<Self>) {
        // Dropping the previous task also invalidates any results from its old preferences.
        self.scan_task = None;
        self.archive_counts.clear();
        let projects = self
            .projects
            .iter()
            .filter(|project| {
                project.has_git() && project.scan_enabled(self.layout.scan_workspaces)
            })
            .cloned()
            .map(|project| project.with_defaults(&self.layout.project_defaults))
            .collect::<Vec<_>>();
        if projects.is_empty() {
            return;
        }
        self.scan_task = Some(cx.spawn(async move |this, cx| {
            loop {
                for project in &projects {
                    let id = project.id;
                    let target = project.clone();
                    let started = std::time::Instant::now();
                    let count = cx
                        .background_spawn(async move {
                            target.archive_count(&crate::platform::data_dir()?)
                        })
                        .await;
                    if this
                        .update(cx, |this, cx| {
                            diagnostics::event(
                                "projects.archive.scan",
                                json!({
                                    "project": id, "elapsed_ms": started.elapsed().as_millis(),
                                    "ok": count.is_ok(), "eligible": count.as_ref().ok()
                                }),
                            );
                            if let Ok(n) = count {
                                this.archive_counts.insert(id, n);
                            } else {
                                this.archive_counts.remove(&id);
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(3600))
                    .await;
            }
        }));
    }

    fn watch_git_turns(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let mut seen = 0;
            let mut last_scan = std::time::Instant::now();
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(700))
                    .await;
                let Ok(scan) = this.update_in(cx, |this, window, cx| {
                    if this.git_panel.mutating || !this.git_panel.open {
                        return None;
                    }
                    let git_panel::GitPreview {
                        request,
                        project,
                        path,
                        result: Some(_),
                    } = this.git_panel.preview.as_ref()?
                    else {
                        return None;
                    };
                    let stamp = this
                        .project_agents
                        .values()
                        .filter_map(|state| match state {
                            AgentState::Ready { live, .. } => live.completed_turn_at(path),
                            _ => None,
                        })
                        .max()
                        .unwrap_or(0);
                    if stamp > seen {
                        seen = stamp;
                        last_scan = std::time::Instant::now();
                        this.reload_git_preview(window, cx);
                        return None;
                    }
                    // Keep the visible diff usable while checking for edits from external tools.
                    (last_scan.elapsed().as_secs() >= 10).then(|| {
                        (
                            *request,
                            project.clone(),
                            path.clone(),
                            this.git_panel.diff_file.clone(),
                        )
                    })
                }) else {
                    break;
                };
                let Some((request, project, path, file)) = scan else {
                    continue;
                };
                let project_id = project.id;
                let result = cx
                    .background_spawn(async move {
                        project
                            .resolve_checkout(&path)
                            .and_then(|checkout| crate::git::changes(&checkout, file.as_deref()))
                            .map_err(crate::i18n::UiError::from)
                    })
                    .await;
                last_scan = std::time::Instant::now();
                if this
                    .update_in(cx, |this, _, cx| {
                        if let Some(preview) = &mut this.git_panel.preview
                            && preview.request == request
                            && preview.result.as_ref() != Some(&result)
                        {
                            diagnostics::event(
                                "projects.git.external_refresh",
                                json!({"project": project_id, "ok": result.is_ok()}),
                            );
                            preview.result = Some(result);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
    }

    pub(crate) fn agent(&self, id: &AccountId) -> Option<&Account> {
        self.accounts.iter().find(|account| &account.id == id)
    }

    pub(crate) fn persist(&mut self, cx: &mut Context<Self>) {
        self.queue_navigation_save(false, cx);
    }

    pub(crate) fn project_chat_account(&self, project: Uuid, chat: Uuid) -> Option<&Account> {
        let binding = self.project_chat_binding(project, chat)?;
        if !binding.enabled || self.deleting_provider_account.as_ref() == Some(&binding.account) {
            return None;
        }
        self.agent(&binding.account)
    }

    fn project_chat_binding(
        &self,
        project: Uuid,
        chat: Uuid,
    ) -> Option<&crate::project_sessions::ProjectChat> {
        self.project_sessions
            .as_ref()?
            .projects
            .get(&project)?
            .chats()
            .get(&chat)
    }

    pub(crate) fn open_project_chat(
        &mut self,
        project: Uuid,
        chat: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.project_chat_account(project, chat).is_none() {
            return;
        }
        let tab = Tab::ProjectChat { project, chat };
        if !self.tabs.contains(&tab) {
            self.tabs.push(tab.clone());
        }
        self.activate(tab, window, cx);
    }

    pub(crate) fn new_chat_in_worktree(
        &mut self,
        project: Uuid,
        chat: Uuid,
        worktree: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self
            .project_chat_account(project, chat)
            .map(|account| account.id.clone())
        else {
            return;
        };
        let mut new_chat = None;
        let saved = self.edit_project_sessions(|state| {
            new_chat = state
                .projects
                .get_mut(&project)
                .map(|session| session.new_chat(account, Some(worktree)));
        });
        if saved && let Some(chat) = new_chat {
            self.open_project_chat(project, chat, window, cx);
        }
    }

    fn stop_project_chat(&mut self, chat: Uuid, cx: &mut Context<Self>) {
        self.project_chat_paths.remove(&chat);
        if let Some(AgentState::Ready { live, .. }) = self.project_agents.remove(&chat) {
            cx.background_spawn(async move { drop(live) }).detach();
        }
    }

    fn clear_hosted_chat(&mut self, project: Uuid, chat: Uuid, instance: Uuid) -> bool {
        if self
            .project_chat_binding(project, chat)
            .and_then(|binding| binding.host_instance)
            != Some(instance)
        {
            return true;
        }
        self.edit_project_sessions(|state| {
            if let Some(binding) = state
                .projects
                .get_mut(&project)
                .and_then(|session| session.chat_mut(&chat))
            {
                binding.host_instance = None;
            }
        })
    }

    fn close_hosted_chat(
        &mut self,
        project: Uuid,
        chat: Uuid,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(binding) = self.project_chat_binding(project, chat) else {
            return;
        };
        let Some(instance) = binding.host_instance else {
            return;
        };
        let scope = crate::terminal_host::OpenAgent::for_chat(
            project,
            chat,
            binding,
            self.layout.agent_permission_mode,
        );
        if !self.stopping_hosted_chats.insert(chat) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(
                    async move { crate::terminal_host::PreparedAgent::stop_saved(scope) },
                )
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.stopping_hosted_chats.remove(&chat);
                match result {
                    Ok(()) => {
                        if this.clear_hosted_chat(project, chat, instance)
                            && this.tabs.contains(&Tab::ProjectChat { project, chat })
                        {
                            this.start_project_chat(project, chat, window, cx);
                        }
                    }
                    Err(error) => this.set_io_error(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn focus_account_chat(
        &mut self,
        account: &AccountId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(project) = self.selected_project else {
            return false;
        };
        if let Some(Tab::ProjectChat { chat, .. }) = self.active
            && self
                .project_chat_account(project, chat)
                .is_some_and(|active| &active.id == account)
        {
            self.open_project_chat(project, chat, window, cx);
            return true;
        }
        let Some(session) = self
            .project_sessions
            .as_ref()
            .and_then(|state| state.projects.get(&project))
        else {
            return false;
        };
        let mut chats = session
            .chats()
            .iter()
            .filter(|(_, binding)| binding.enabled && &binding.account == account);
        let chat = match (chats.next(), chats.next()) {
            (Some((&id, _)), None) => id,
            _ => return false,
        };
        self.open_project_chat(project, chat, window, cx);
        true
    }

    pub(crate) fn hide_project_chat(
        &mut self,
        project: Uuid,
        chat: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_project_chat(project, chat, false, window, cx);
    }

    pub(crate) fn confirm_remove_project_chat(
        &mut self,
        project: Uuid,
        chat: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let title = crate::i18n::message!(language, "delete");
        let detail = crate::i18n::message!(language, "removeProjectChatDetail");
        let cancel = crate::i18n::message!(language, "cancel");
        let answer = window.prompt(
            PromptLevel::Warning,
            &title,
            Some(&detail),
            &[title.as_str(), cancel.as_str()],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.dismiss_project_chat(project, chat, true, window, cx);
                });
            }
        })
        .detach();
    }

    fn dismiss_project_chat(
        &mut self,
        project: Uuid,
        chat: Uuid,
        remove: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.edit_project_sessions(|state| {
            if let Some(session) = state.projects.get_mut(&project) {
                if remove {
                    session.remove_chat(chat);
                } else {
                    session.disable_chat(chat);
                }
            }
        }) {
            return;
        }
        self.close(Tab::ProjectChat { project, chat }, window, cx);
        cx.notify();
    }

    pub(crate) fn save_project_account_selection(
        &mut self,
        project: Uuid,
        changes: &std::collections::BTreeMap<AccountId, bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.projects.iter().any(|entry| entry.id == project)
            || changes.keys().any(|id| self.agent(id).is_none())
        {
            self.error = Some(UiError::message("projectUnavailable"));
            cx.notify();
            return false;
        }
        if changes.is_empty() {
            return true;
        }

        let mut closed = Vec::new();
        let saved = self.edit_project_sessions(|state| {
            let session = state.projects.entry(project).or_default();
            for (account, enabled) in changes {
                if *enabled {
                    session.enable_account(account.clone());
                } else {
                    let ids: Vec<_> = session
                        .chats()
                        .iter()
                        .filter_map(|(id, chat)| {
                            (chat.enabled && &chat.account == account).then_some(*id)
                        })
                        .collect();
                    for chat in ids {
                        session.disable_chat(chat);
                        closed.push(chat);
                    }
                }
            }
        });
        if saved {
            for chat in closed {
                self.close(Tab::ProjectChat { project, chat }, window, cx);
            }
        }
        cx.notify();
        saved
    }

    fn edit_project_sessions(
        &mut self,
        edit: impl FnOnce(&mut crate::project_sessions::ProjectSessions),
    ) -> bool {
        let Some(mut next) = self.project_sessions.clone() else {
            return false;
        };
        edit(&mut next);
        match self.navigation_writes.commit_sessions(&next) {
            Ok(()) => {
                self.project_sessions = Some(next);
                true
            }
            Err(error) => {
                self.set_io_error(error);
                false
            }
        }
    }

    fn set_io_error(&mut self, error: io::Error) {
        self.error = Some(error.into());
    }

    pub(crate) fn settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.settings", json!({}));
        if self.settings_page.take().is_some() {
            if self.onboarding_open() {
                self.return_to_onboarding(window, cx);
                return;
            }
            if let Some(tab) = self.active.clone() {
                self.activate(tab, window, cx);
            } else {
                self.focus.focus(window, cx);
                cx.notify();
            }
        } else {
            self.show_settings_page(SettingsPage::General, window, cx);
        }
    }

    pub(crate) fn show_settings_page(
        &mut self,
        page: SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_page = Some(page);
        if self.onboarding_open() {
            self.suspend_onboarding(window, cx);
        }
        self.load_project_settings(window, cx);
        if page == SettingsPage::Terminal {
            self.prepare_terminal_font_picker(window, cx);
        } else if page == SettingsPage::Providers {
            self.refresh_provider_cli(window, cx);
        }
        self.settings_search.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus_handle(cx).focus(window, cx);
        });
        cx.notify();
    }

    /// Opens the add-account dialog for the selected provider.
    pub(crate) fn toggle_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.toggle_sidebar", json!({}));
        if window.viewport_size().width < crate::theme::ui_rem(720.).to_pixels(window.rem_size()) {
            self.narrow_sidebar_open = !self.narrow_sidebar_open;
            cx.notify();
            return;
        }
        self.layout.sidebar_collapsed = !self.layout.sidebar_collapsed;
        self.persist(cx);
    }

    pub(crate) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.focus_search", json!({}));
        if window.viewport_size().width < crate::theme::ui_rem(720.).to_pixels(window.rem_size()) {
            self.narrow_sidebar_open = true;
            cx.notify();
        } else if self.layout.sidebar_collapsed {
            self.toggle_sidebar(window, cx);
        }
        self.search
            .update(cx, |input, cx| input.focus_handle(cx).focus(window, cx));
    }
}
fn start_agent(
    account: &Account,
    thread: Option<&str>,
    checkout: Option<(&std::path::Path, Uuid, &[PathBuf])>,
    permission_mode: accounts::AgentPermissionMode,
) -> io::Result<Box<dyn AgentSession>> {
    provider::registry().start_session(provider::SessionRequest {
        account,
        permission_mode,
        conversation: thread,
        checkout: checkout.map(|(path, id, previous)| provider::CheckoutRequest {
            path,
            id,
            previous,
        }),
        executable: &env::current_exe()?,
    })
}
fn terminal(
    hosted: Option<crate::terminal_host::Launch>,
    command: PtyCommand,
    style: gpui_terminal::TerminalStyle,
    prompt_input: Option<gpui_terminal::PromptInput>,
    cx: &mut App,
) -> Result<Entity<Terminal>, UiError> {
    connect_terminal(
        |sink| {
            if let Some(launch) = hosted {
                crate::terminal_host::HostTransport::spawn(launch, command, sink)
                    .map(TerminalTransport::Host)
            } else {
                PtyTransport::spawn(&command, sink)
                    .map(TerminalTransport::Local)
                    .map_err(|error| io::Error::other(error.to_string()))
            }
        },
        style,
        prompt_input,
        cx,
    )
}

fn connect_terminal(
    transport: impl FnOnce(gpui_terminal::TerminalSink) -> io::Result<TerminalTransport>,
    style: gpui_terminal::TerminalStyle,
    prompt_input: Option<gpui_terminal::PromptInput>,
    cx: &mut App,
) -> Result<Entity<Terminal>, UiError> {
    TerminalBuilder::new()
        .connect(transport)
        .map(|terminal| {
            cx.new(|cx| {
                let view = TerminalView::new(terminal, style, cx)
                    .with_host_shortcuts(crate::welcome::workspace_shortcut);
                match prompt_input {
                    Some(capabilities) => view.with_prompt_editing(capabilities),
                    None => view,
                }
            })
        })
        .map_err(|error| UiError::with_arg("terminalOpenFailed", "detail", error.to_string()))
}

pub(crate) struct ProfileHealth {
    version: String,
    login: Option<provider::LoginState>,
}

impl ProfileHealth {
    pub(crate) fn localized(&self, language: crate::i18n::Language) -> String {
        use crate::i18n::{message, translate};

        let status = match self.login {
            None => "cliManagedLogin",
            Some(provider::LoginState::LoggedIn) => "profileSignedIn",
            Some(provider::LoginState::LoggedOut) => "profileSignedOut",
        };
        message!(
            language,
            "profileVersionAndStatus",
            version = self.version.as_str(),
            status = translate(language, status, None),
        )
    }
}

fn profile_health(provider: &ProviderId, home: &std::path::Path) -> io::Result<ProfileHealth> {
    let adapter = provider::registry().resolve(provider)?;
    let version = adapter.detect()?.version.ok_or_else(|| {
        io::Error::other(UiError::with_arg(
            "profileCliVersionUnavailable",
            "provider",
            adapter.metadata().name.to_owned(),
        ))
    })?;
    let login = adapter
        .support(Capability::SignIn)
        .is_supported()
        .then(|| adapter.login_state(home))
        .transpose()?;
    Ok(ProfileHealth { version, login })
}

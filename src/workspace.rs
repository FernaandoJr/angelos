mod account_rotation;
mod archive;
mod checkout_terminal;
mod codex_sign_in;
mod git_panel;
mod navigation_save;
mod profile_settings;
mod project_chat_launch;
mod project_preferences;
mod projects;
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
    live::{self, Conversation},
    provider::{self, AgentSession, Capability, ProviderId},
    settings::SettingsPage,
    updates::{self, UpdateCheck, UpdateCheckSource},
    usage::{self, ProfileUsage},
};

pub(crate) type Terminal = TerminalView<PtyTransport>;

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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SplitDirection {
    Right,
    Down,
}

pub(crate) struct TerminalSplit {
    pub(crate) owner: Tab,
    pub(crate) view: Entity<Terminal>,
    pub(crate) direction: SplitDirection,
    pub(crate) ratio: f32,
    pub(crate) expanded: Option<bool>,
    _guard: Option<crate::projects::ActivityGuard>,
}

pub(crate) enum AgentState {
    Starting {
        _task: Task<()>,
    },
    Ready {
        terminal: Entity<Terminal>,
        live: Box<dyn AgentSession>,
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
    pub(crate) archive_counts: std::collections::HashMap<Uuid, usize>,
    scan_task: Option<Task<()>>,
    project_refreshes: std::collections::HashMap<Uuid, Uuid>,
    pub(crate) project_worktrees:
        std::collections::HashMap<Uuid, Vec<crate::projects::ManagedCheckout>>,
    pub(crate) project_checkouts:
        std::collections::HashMap<Uuid, Result<Vec<crate::git::Checkout>, String>>,
    pub(crate) history_search: Entity<InputState>,
    pub(crate) history_loading: bool,
    pub(crate) history_rows: Vec<(AccountId, Result<Vec<Conversation>, UiError>)>,
    pub(crate) settings_page: Option<SettingsPage>,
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
    pub(crate) rotation_attempts: std::collections::HashMap<Uuid, (AccountId, u64)>,
    pub(crate) accounts: Vec<Account>,
    pub(crate) layout: WorkspaceState,
    navigation_writes: std::sync::Arc<navigation_save::NavigationWrites>,
    navigation_save_task: Option<Task<()>>,
    pub(crate) theme_inbox: crate::theme_ai::Inbox,
    pub(crate) loading_theme_request: Option<uuid::Uuid>,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: Option<Tab>,
    active_project_tabs: std::collections::HashMap<Option<Uuid>, Tab>,
    tab_history: Vec<Tab>,
    tab_history_cursor: usize,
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
    pub(crate) adding_provider: Option<ProviderId>,
    pub(crate) provider_cli:
        std::collections::HashMap<ProviderId, Result<(PathBuf, Option<String>), UiError>>,
    pub(crate) installing_cli: std::collections::HashSet<ProviderId>,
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

    pub(crate) fn new(homes: Vec<PathBuf>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let (accounts, mut layout, error) = match accounts::accounts() {
            Ok(accounts) => match accounts::load_workspace(&accounts) {
                Ok(layout) => (accounts, layout, None),
                Err(error) => (
                    accounts,
                    WorkspaceState::default(),
                    Some(UiError::context("workspaceLoadFailed", error)),
                ),
            },
            Err(error) => (
                Vec::new(),
                WorkspaceState {
                    language: accounts::saved_language(),
                    ..WorkspaceState::default()
                },
                Some(UiError::context("accountsLoadFailed", error)),
            ),
        };
        crate::theme::install(
            layout
                .custom_themes
                .resolve(layout.appearance, window.appearance()),
            cx,
        );
        let account_name = cx.new(|cx| InputState::new(window, cx));
        let rename_account_name = cx.new(|cx| InputState::new(window, cx));
        let git_commit_message = cx.new(|cx| InputState::new(window, cx));
        let clone_inputs = std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        let project_preferences_inputs =
            std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        let project_identity_inputs =
            std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        if let Some(family) = &layout.terminal_font_family
            && !cx.text_system().all_font_names().contains(family)
        {
            layout.terminal_font_family = None;
        }
        let defaults = &layout.project_defaults;
        let default_inputs = [
            defaults.base.clone(),
            defaults
                .worktree_root
                .as_ref()
                .map(|path| path.display().to_string()),
            defaults.branch_prefix.clone(),
        ]
        .map(|value| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_value(value.unwrap_or_default(), window, cx);
                input
            })
        });
        let worktree_branch = cx.new(|cx| InputState::new(window, cx));
        let worktree_name = cx.new(|cx| InputState::new(window, cx));
        let worktree_base = cx.new(|cx| InputState::new(window, cx));
        worktree_base.update(cx, |input, cx| input.set_value("HEAD", window, cx));
        let search = cx.new(|cx| InputState::new(window, cx));
        let history_search = cx.new(|cx| InputState::new(window, cx));
        let settings_search = cx.new(|cx| InputState::new(window, cx));
        let mut new_zoom_input = || {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx).validate(|value, _| {
                    value.len() <= 3 && value.bytes().all(|byte| byte.is_ascii_digit())
                });
                input.set_step(None::<NumberStep>, window, cx);
                input
            })
        };
        let ui_zoom_input = new_zoom_input();
        let terminal_zoom_input = new_zoom_input();
        let rotation_threshold_input = cx.new(|cx| {
            let percent = layout
                .account_rotation
                .get(&ProviderId::CODEX)
                .and_then(|policy| policy.remaining)
                .unwrap_or(25);
            let mut input = InputState::new(window, cx).validate(|value, _| {
                value.len() <= 3 && value.bytes().all(|byte| byte.is_ascii_digit())
            });
            input.set_value(percent.to_string(), window, cx);
            input
        });
        let local_profile_name = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(layout.local_profile_name.clone(), window, cx);
            input
        });
        let local_profile_email = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(layout.local_profile_email.clone(), window, cx);
            input
        });
        let tabs = Vec::new();
        let active = None;
        let projects = crate::projects::list().unwrap_or_else(|error| {
            diagnostics::event(
                "projects.load.failed",
                json!({"kind": format!("{:?}", error.kind())}),
            );
            Vec::new()
        });
        let project_sessions = crate::platform::data_dir()
            .and_then(|data| crate::project_sessions::ProjectSessions::load(&data))
            .map_err(|error| {
                diagnostics::event(
                    "projects.sessions.load_failed",
                    json!({"error": error.to_string()}),
                );
            })
            .ok();
        let selected_project = project_sessions
            .as_ref()
            .and_then(|state| state.selected_project)
            .or(layout.selected_project)
            .filter(|id| projects.iter().any(|project| project.id == *id));
        let entity = cx.new(|cx| {
            cx.observe_window_appearance(window, |this: &mut Self, window, cx| {
                if this.layout.appearance == crate::theme::Appearance::System {
                    this.refresh_theme(window, cx);
                }
            })
            .detach();
            cx.observe(&history_search, |_, _, cx| cx.notify()).detach();
            cx.observe(&settings_search, |_, _, cx| cx.notify())
                .detach();
            cx.observe(&search, |_, _, cx| cx.notify()).detach();
            Self {
                theme_inbox: Default::default(),
                loading_theme_request: None,
                terminal_checkout_guards: Default::default(),
                expanded_projects: selected_project.into_iter().collect(),
                show_archived: false,
                archive_batch: None,
                branch_removal: None,
                archived_checkouts: Vec::new(),
                archive_busy: false,
                project_dialog_open: false,
                clone_open: false,
                clone_inputs,
                clone_in_progress: None,
                selected_project,
                editing_project: None,
                project_preferences_inputs,
                project_identity_inputs,
                saving_project: false,
                default_inputs,
                hide_external_worktrees: None,
                project_scan: None,
                project_agent: None,
                archive_counts: Default::default(),
                scan_task: None,
                git_panel: git_panel::GitPanelState {
                    preview: None,
                    mutating: false,
                    open: layout
                        .git_panel_open
                        .unwrap_or(layout.selected_checkout.is_some()),
                    diff_file: None,
                    commit_message: git_commit_message,
                },
                worktree_branch,
                worktree_name,
                worktree_base,
                worktree_form: None,
                worktree_review: None,
                use_existing_branch: false,
                worktree_creating: false,
                project_refreshes: Default::default(),
                project_checkouts: Default::default(),
                project_worktrees: Default::default(),
                projects,
                project_sessions,
                project_agents: Default::default(),
                project_chat_paths: Default::default(),
                focus: cx.focus_handle(),
                settings_page: None,
                project_identity: Default::default(),
                terminal_font_picker: None,
                settings_search,
                ui_zoom_input,
                rotation_threshold_input,
                rotation_selector_widths: Default::default(),
                terminal_zoom_input,
                usage_schedule_error: None,
                expanded_provider_account: None,
                deleting_provider_account: None,
                usage_schedule_input: None,
                editing_usage_window_target: false,
                usage_schedule_history: Default::default(),
                usage_schedule_running: Default::default(),
                local_profile_name,
                local_profile_email,
                local_profile_save: None,
                local_profile_photo: crate::local_profile::load_photo(),
                local_profile_photo_pending: false,
                local_profile_error: None,
                update_check: UpdateCheck::default(),
                update_transfer: updates::Transfer::default(),
                update_target: None,
                update_feedback: None,
                update_restart_args: Vec::new(),
                update_exit_gate: None,
                history_search,
                history_loading: false,
                history_rows: Vec::new(),
                browser_logins: Default::default(),
                codex_sign_ins: Default::default(),
                profile_checks: Default::default(),
                usage: Default::default(),
                usage_refreshing: false,
                usage_provider: None,
                usage_poll_running: false,
                usage_manual: None,
                usage_wake: None,
                usage_now: usage::now(),
                rotation_attempts: Default::default(),
                narrow_sidebar_open: false,
                accounts,
                layout,
                navigation_writes: Default::default(),
                navigation_save_task: None,
                tabs,
                tab_history: active.iter().cloned().collect(),
                tab_history_cursor: 0,
                active,
                active_project_tabs: Default::default(),
                snippet_name: cx.new(|cx| InputState::new(window, cx)),
                snippet_text: cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 6)),
                snippet_project_only: false,
                terminal_find: cx.new(|cx| InputState::new(window, cx)),
                terminal_find_target: None,
                terminal_find_case: false,
                terminal_find_regex: false,
                terminal_find_error: None,
                terminal_match: None,
                split_terminals: Vec::new(),
                terminals: Vec::new(),
                account_name,
                search,
                rename_account_name,
                adding_provider: None,
                provider_cli: Default::default(),
                installing_cli: Default::default(),
                error,
            }
        });
        entity.update(cx, |this, cx| {
            this.update_input_placeholders(window, cx);
            cx.subscribe_in(
                &this.rotation_threshold_input,
                window,
                |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.save_rotation_threshold(window, cx);
                    }
                },
            )
            .detach();
            this.bind_zoom_inputs(window, cx);
            let search_owner = cx.weak_entity();
            cx.intercept_keystrokes(move |event, window, cx| {
                if event.keystroke.key.as_str() != "escape" {
                    return;
                }
                let handled = search_owner
                    .update(cx, |this, cx| {
                        if this.terminal_find_target.is_some()
                            && this
                                .terminal_find
                                .read(cx)
                                .focus_handle(cx)
                                .is_focused(window)
                        {
                            this.close_terminal_search(window, cx);
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if handled {
                    cx.stop_propagation();
                }
            })
            .detach();
            for input in [
                this.local_profile_name.clone(),
                this.local_profile_email.clone(),
            ] {
                cx.subscribe(&input, |this, _, event, cx| match event {
                    InputEvent::Change => {
                        this.local_profile_save = Some(cx.spawn(async move |this, cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(400))
                                .await;
                            let _ = this.update(cx, |this, cx| this.save_local_profile(cx));
                        }));
                    }
                    InputEvent::Blur | InputEvent::PressEnter { .. } => {
                        this.local_profile_save = None;
                        this.save_local_profile(cx);
                    }
                    _ => {}
                })
                .detach();
            }
            let emoji_search = this.project_identity_inputs[2].clone();
            cx.subscribe(&emoji_search, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.project_identity
                        .emoji_scroll
                        .scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            })
            .detach();
            let input = this.terminal_find.clone();
            cx.subscribe(&input, |this, _, event, cx| match event {
                InputEvent::Change => this.find_terminal_text(false, true, cx),
                InputEvent::PressEnter { shift, .. } => this.find_terminal_text(*shift, false, cx),
                _ => {}
            })
            .detach();
            Self::watch_usage(window, cx).detach();
            Self::watch_usage_schedule(window, cx).detach();
            Self::watch_conversation_titles(window, cx).detach();
            Self::watch_turn_status(window, cx).detach();
            Self::watch_rotation_requests(window, cx).detach();
            crate::project_identity::watch_github_avatars(window, cx);
            Self::watch_requested_chat_opens(window, cx).detach();
            Self::watch_git_turns(window, cx).detach();
            this.schedule_workspace_scans(cx);
            Self::watch_notifications(window, cx).detach();
            Self::watch_theme_inbox(window, cx).detach();
            this.check_updates(UpdateCheckSource::Startup, window, cx);
            this.refresh_provider_cli(window, cx);
            if let Some(project) = this
                .projects
                .iter()
                .find(|project| Some(project.id) == this.selected_project)
                .cloned()
            {
                this.refresh_project(project.clone(), window, cx);
                if this.git_panel.open
                    && let Some(path) = this.layout.selected_checkout.clone()
                {
                    let path = project.current_checkout(&path).to_owned();
                    this.layout.selected_checkout = Some(path.clone());
                    this.refresh_git_preview(project, path, None, window, cx);
                }
            }
            for (index, home) in homes.iter().enumerate() {
                let provider = this
                    .accounts
                    .iter()
                    .find(|account| &account.home == home)
                    .map(|account| account.provider.clone())
                    .unwrap_or_default();
                if let Ok(adapter) = provider::registry().resolve(&provider)
                    && let Ok(program) = adapter.locate()
                {
                    this.open_terminal(
                        TerminalTitle::Named(format!("{} {}", adapter.name(), index + 1)),
                        adapter.interactive_terminal(home, &program),
                        window,
                        cx,
                    );
                }
            }
            if !this
                .active
                .as_ref()
                .is_some_and(|active| this.visible_tabs().any(|tab| tab == active))
            {
                let active = this.visible_tabs().next().cloned();
                this.active = active;
            }
            this.restore_project_tabs(window, cx);
            if this.active.is_none() {
                this.focus.focus(window, cx);
            }
        });
        entity
    }

    fn watch_notifications(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        use crate::i18n::{Language, message};
        use gpui_kit::component::{WindowExt, notification::Notification};
        cx.spawn_in(window, async move |this, cx| {
            let mut cursor = crate::delegations::NotificationCursor::default();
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
                                    .find_map(|session| session.chats.get(chat))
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

    fn watch_turn_status(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                if this
                    .update_in(cx, |this, window, cx| {
                        let mut changed = false;
                        let mut quota_failures = std::collections::HashMap::new();
                        for (chat, state) in &mut this.project_agents {
                            if let AgentState::Ready {
                                live, turn_status, ..
                            } = state
                            {
                                let latest = live.turn_status();
                                changed |= *turn_status != latest;
                                *turn_status = latest;
                                if !this.archive_busy
                                    && latest != live::TurnStatus::Working
                                    && let Some(failure) = live.take_quota_failure()
                                {
                                    quota_failures.insert(*chat, failure);
                                }
                            }
                        }
                        if !quota_failures.is_empty() {
                            for (project, chat, _) in this.rotation_chats(None) {
                                if let Some(failure) = quota_failures.remove(&chat) {
                                    this.switch_project_chat_account(
                                        project, chat, failure, window, cx,
                                    );
                                }
                            }
                        }
                        if changed {
                            this.evaluate_cached_rotation(window, cx);
                        }
                        if changed {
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

    fn watch_conversation_titles(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let mut cached = std::collections::HashMap::new();
            loop {
                let Ok(sources) = this.update_in(cx, |this, _, _| {
                    let agents = &this.project_agents;
                    this.project_sessions
                        .iter()
                        .flat_map(|state| &state.projects)
                        .flat_map(|(project, session)| {
                            session.chats.keys().filter_map(move |chat| {
                                let AgentState::Ready { terminal, live, .. } = agents.get(chat)?
                                else {
                                    return None;
                                };
                                Some((
                                    *project,
                                    *chat,
                                    terminal.entity_id(),
                                    live.conversation_title_source(),
                                    live.conversation_identity(),
                                ))
                            })
                        })
                        .collect::<Vec<_>>()
                }) else {
                    break;
                };
                let (next, observations) = cx
                    .background_spawn(async move {
                        let mut next = std::collections::HashMap::new();
                        let mut observations = Vec::with_capacity(sources.len());
                        let mut indexes = live::ConversationTitleIndexes::default();
                        for (project, chat, entity, title_source, identity) in sources {
                            let mut title: live::ConversationTitle =
                                cached.remove(&entity).unwrap_or_default();
                            if let Some(source) = title_source {
                                let _ = source.refresh(&mut title, &mut indexes);
                            }
                            let thread = identity.and_then(|source| source.read().ok().flatten());
                            observations.push((project, chat, entity, title.title.clone(), thread));
                            next.insert(entity, title);
                        }
                        (next, observations)
                    })
                    .await;
                cached = next;
                let _ = this.update_in(cx, |this, _, cx| {
                    let mut changes = Vec::new();
                    for (project, chat, entity, title, thread) in observations {
                        if let Some(AgentState::Ready {
                            terminal,
                            conversation_title,
                            ..
                        }) = this.project_agents.get_mut(&chat)
                            && terminal.entity_id() == entity
                        {
                            if *conversation_title != title {
                                *conversation_title = title;
                                cx.notify();
                            }
                            if let Some(thread) = thread
                                && this
                                    .project_sessions
                                    .as_ref()
                                    .and_then(|state| state.projects.get(&project))
                                    .and_then(|session| session.chats.get(&chat))
                                    .is_some_and(|binding| binding.thread.as_ref() != Some(&thread))
                            {
                                changes.push((project, chat, thread));
                            }
                        }
                    }
                    if !changes.is_empty() {
                        this.edit_project_sessions(|state| {
                            for (project, chat, thread) in changes {
                                if let Some(binding) = state
                                    .projects
                                    .get_mut(&project)
                                    .and_then(|session| session.chats.get_mut(&chat))
                                {
                                    binding.thread = Some(thread);
                                }
                            }
                        });
                        cx.notify();
                    }
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(3))
                    .await;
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
            .filter(|project| project.scan_enabled(self.layout.scan_workspaces))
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
        if let Err(error) = self.save_layout() {
            self.error = Some(UiError::context("workspaceSaveFailed", error));
        }
        cx.notify();
    }

    fn save_layout(&mut self) -> std::io::Result<()> {
        self.layout.git_panel_open = Some(self.git_panel.open);
        self.layout.selected_project = self.selected_project;
        if self
            .project_sessions
            .as_ref()
            .is_some_and(|state| state.selected_project != self.selected_project)
        {
            let selected = self.selected_project;
            self.edit_project_sessions(|state| state.selected_project = selected);
        }
        self.save_workspace_layout()
    }

    pub(crate) fn activate(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.contains(&tab) && self.tab_history.get(self.tab_history_cursor) != Some(&tab) {
            self.tab_history.truncate(self.tab_history_cursor + 1);
            self.tab_history.push(tab.clone());
            self.tab_history_cursor = self.tab_history.len() - 1;
        }
        self.activate_tab(tab, window, cx);
    }

    pub(crate) fn tab_history_index(&self, forward: bool) -> Option<usize> {
        let available = |index: &usize| {
            let tab = &self.tab_history[*index];
            self.active.as_ref() != Some(tab) && self.visible_tabs().any(|visible| visible == tab)
        };
        if forward {
            ((self.tab_history_cursor + 1)..self.tab_history.len()).find(available)
        } else {
            (0..self.tab_history_cursor).rev().find(available)
        }
    }

    pub(crate) fn navigate_tab_history(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.tab_history_index(forward) {
            self.tab_history_cursor = index;
            self.activate_tab(self.tab_history[index].clone(), window, cx);
        }
    }

    fn activate_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.clone_open = false;
        self.editing_project = None;
        self.worktree_form = None;
        self.worktree_review = None;
        self.show_archived = false;
        self.archive_batch = None;
        self.branch_removal = None;
        diagnostics::event("workspace.activate", json!({"tab": format!("{tab:?}")}));
        if !self.tabs.contains(&tab) {
            return;
        }
        self.settings_page = None;
        self.terminal_find_target = None;
        self.terminal_match = None;
        self.active = Some(tab.clone());
        if let Tab::ProjectChat { project, chat } = &tab {
            self.selected_project = Some(*project);
            self.expanded_projects.insert(*project);
            if let Some(session) = self
                .project_sessions
                .as_mut()
                .and_then(|state| state.projects.get_mut(project))
            {
                session.open_chat(*chat);
            }
            if !self.project_agents.contains_key(chat) {
                self.start_project_chat(*project, *chat, window, cx);
            }
        }
        self.sync_active_checkout(window, cx);
        self.active_project_tabs
            .insert(self.selected_project, tab.clone());
        if let Tab::Terminal(id) = &tab
            && let Some(project) = self.selected_project
        {
            if let Some(state) = self.project_sessions.as_mut() {
                let session = state.projects.entry(project).or_default();
                if session.tabs.iter().any(|tab| tab.id == *id) {
                    session.active_tab = Some(*id);
                }
            }
        }
        let terminal = self.main_terminal(&tab);
        if let Some(terminal) = terminal {
            terminal.focus_handle(cx).focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        self.queue_navigation_save(window, cx);
    }

    fn tab_checkout(&self, tab: &Tab) -> Option<(Uuid, &std::path::Path)> {
        match tab {
            Tab::ProjectChat { project, chat } => self
                .project_chat_paths
                .get(chat)
                .map(|path| (*project, path.as_path())),
            Tab::Terminal(id) => self
                .terminal_checkout_guards
                .get(id)
                .map(|terminal| (terminal.project, terminal.checkout.as_path())),
        }
    }

    pub(crate) fn tab_checkout_label(&self, tab: &Tab) -> Option<String> {
        let (id, path) = self.tab_checkout(tab)?;
        let project = self.projects.iter().find(|project| project.id == id)?;
        let folder = path.file_name()?.to_str()?;
        if path == project.primary_checkout || Uuid::parse_str(folder).is_ok() {
            Some(project.name.clone())
        } else {
            Some(format!("{} / {folder}", project.name))
        }
    }

    pub(crate) fn visible_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().filter(|tab| {
            let project = match tab {
                Tab::ProjectChat { project, .. } => Some(*project),
                _ => self.tab_checkout(tab).map(|(id, _)| id),
            };
            project == self.selected_project
        })
    }

    fn sync_active_checkout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let binding = self.active.as_ref().and_then(|tab| self.tab_checkout(tab));
        if matches!(self.active, Some(Tab::ProjectChat { .. })) && binding.is_none() {
            self.layout.selected_checkout = None;
            self.git_panel.preview = None;
            self.git_panel.diff_file = None;
            return;
        }
        if self.active.is_none() {
            self.layout.selected_checkout = None;
            self.git_panel.preview = None;
            self.git_panel.diff_file = None;
            return;
        }
        let Some((project, path)) = binding.and_then(|(id, path)| {
            self.projects
                .iter()
                .find(|project| project.id == id)
                .cloned()
                .map(|project| {
                    let path = project.current_checkout(path).to_owned();
                    (project, path)
                })
        }) else {
            self.selected_project = None;
            self.layout.selected_checkout = None;
            self.git_panel.preview = None;
            self.git_panel.diff_file = None;
            return;
        };
        self.selected_project = Some(project.id);
        self.expanded_projects.insert(project.id);
        if self.git_panel.open {
            if !self
                .git_panel
                .preview
                .as_ref()
                .is_some_and(|preview| preview.project.id == project.id && preview.path == path)
            {
                self.inspect_checkout(project, path, window, cx);
            }
        } else {
            self.layout.selected_checkout = Some(path);
        }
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
            .chats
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
            .chats
            .iter()
            .filter(|(_, binding)| binding.enabled && &binding.account == account);
        let chat = match (chats.next(), chats.next()) {
            (Some((&id, _)), None) => id,
            _ => return false,
        };
        self.open_project_chat(project, chat, window, cx);
        true
    }

    pub(crate) fn close(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.close", json!({"tab": format!("{tab:?}")}));
        let Some(index) = self.tabs.iter().position(|other| *other == tab) else {
            return;
        };
        self.tabs.remove(index);
        self.active_project_tabs.retain(|_, active| active != &tab);
        self.split_terminals.retain(|split| split.owner != tab);
        if let Tab::ProjectChat { project, chat } = &tab {
            self.edit_project_sessions(|state| {
                if let Some(session) = state.projects.get_mut(project)
                    && let Some(id) = session.tabs.iter().find_map(|tab| {
                        (tab.content
                            == crate::project_sessions::ProjectTabContent::Chat { chat: *chat })
                        .then_some(tab.id)
                    })
                {
                    session.close_tab(id);
                }
            });
            self.stop_project_chat(*chat, cx);
        }
        if let Tab::Terminal(id) = tab {
            self.terminals.retain(|row| row.0 != id);
            if let Some(terminal) = self.terminal_checkout_guards.remove(&id) {
                self.edit_project_sessions(|state| {
                    if let Some(session) = state.projects.get_mut(&terminal.project) {
                        session.close_tab(id);
                    }
                });
            }
        }
        if self.active.as_ref() == Some(&tab) {
            let next = self.visible_tabs().last().cloned();
            if let Some(next) = next {
                self.activate(next, window, cx);
                return;
            }
            self.active = None;
            self.sync_active_checkout(window, cx);
            self.focus.focus(window, cx);
        }
        self.persist(cx);
    }

    pub(crate) fn check_profile(&mut self, id: AccountId, window: &Window, cx: &mut Context<Self>) {
        if self.codex_sign_ins.contains_key(&id) {
            return;
        }
        if self.profile_checks.get(&id).is_some_and(Option::is_none) {
            return;
        }
        let Some((home, provider)) = self
            .agent(&id)
            .map(|account| (account.home.clone(), account.provider.clone()))
        else {
            return;
        };
        self.profile_checks.insert(id.clone(), None);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { profile_health(&provider, &home) })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                diagnostics::event(
                    "workspace.profile.check",
                    json!({"profile": id, "ok": result.is_ok()}),
                );
                this.profile_checks
                    .insert(id, Some(result.map_err(UiError::from)));
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn login(&mut self, id: &AccountId, window: &Window, cx: &mut Context<Self>) {
        if self.browser_logins.get(id) == Some(&None) || self.codex_sign_ins.contains_key(id) {
            return;
        }
        let Some((home, provider)) = self
            .agent(id)
            .map(|account| (account.home.clone(), account.provider.clone()))
        else {
            return;
        };
        if self.deleting_provider_account.as_ref() == Some(id) {
            return;
        }
        diagnostics::event("workspace.login", json!({"profile": id}));
        if provider == ProviderId::CODEX {
            self.start_codex_sign_in(id.clone(), home, window, cx);
            return;
        }
        let command = provider::registry()
            .require(&provider, Capability::SignIn)
            .and_then(|adapter| {
                let program = adapter.locate()?;
                adapter.login_command(&home, &program)
            });
        let mut command = match command {
            Ok(command) => command,
            Err(error) => {
                self.error = Some(UiError::Provider(error));
                self.browser_logins.insert(id.clone(), Some(false));
                cx.notify();
                return;
            }
        };
        self.browser_logins.insert(id.clone(), None);
        cx.notify();
        let id = id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    #[cfg(windows)]
                    {
                        use std::os::windows::process::CommandExt;
                        command.creation_flags(0x08000000);
                    }
                    command
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status()
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                let ok = result.as_ref().is_ok_and(|status| status.success());
                diagnostics::event(
                    "workspace.login.finished",
                    json!({
                        "profile": id,
                        "ok": ok,
                        "exit_code": result.as_ref().ok().and_then(|status| status.code()),
                        "error_kind": result.err().map(|error| format!("{:?}", error.kind())),
                    }),
                );
                if this.agent(&id).is_some() {
                    this.browser_logins.insert(id, Some(ok));
                    if ok {
                        this.request_usage_refresh(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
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
                        .chats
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
impl Workspace {
    pub(crate) fn load_history(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.history_loading {
            return;
        }
        self.history_loading = true;
        let profiles: Vec<_> = self
            .accounts
            .iter()
            .map(|account| {
                (
                    account.id.clone(),
                    account.home.clone(),
                    account.provider.clone(),
                    None::<PathBuf>,
                )
            })
            .collect();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let rows = cx
                .background_spawn(async move {
                    profiles
                        .into_iter()
                        .map(|(id, home, provider, checkout)| {
                            (
                                id,
                                list_conversations(&provider, &home, checkout.as_deref())
                                    .map_err(UiError::from),
                            )
                        })
                        .collect()
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.history_rows = rows;
                this.history_loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn history_chat(&self, id: &AccountId, thread: &str) -> Option<(Uuid, Uuid)> {
        let state = self.project_sessions.as_ref()?;
        let mut matches = state
            .projects
            .iter()
            .filter(|(project, _)| self.projects.iter().any(|entry| entry.id == **project))
            .flat_map(|(project, session)| {
                session.chats.iter().filter_map(move |(chat, binding)| {
                    (binding.enabled
                        && &binding.account == id
                        && binding.thread.as_deref() == Some(thread))
                    .then_some((*project, *chat))
                })
            });
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    pub(crate) fn open_history(
        &mut self,
        id: AccountId,
        thread: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((project, chat)) = self.history_chat(&id, &thread) {
            self.open_project_chat(project, chat, window, cx);
        }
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
    command: PtyCommand,
    style: gpui_terminal::TerminalStyle,
    prompt_input: Option<gpui_terminal::PromptInput>,
    cx: &mut App,
) -> Result<Entity<Terminal>, UiError> {
    TerminalBuilder::new()
        .connect(|sink| PtyTransport::spawn(&command, sink))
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

fn list_conversations(
    provider: &ProviderId,
    home: &std::path::Path,
    checkout: Option<&std::path::Path>,
) -> io::Result<Vec<Conversation>> {
    provider::registry()
        .require(provider, Capability::ListConversations)?
        .list_conversations(home, checkout)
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
            adapter.name().to_owned(),
        ))
    })?;
    let login = adapter
        .support(Capability::SignIn)
        .is_supported()
        .then(|| adapter.login_state(home))
        .transpose()?;
    Ok(ProfileHealth { version, login })
}

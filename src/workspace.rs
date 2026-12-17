use crate::diagnostics;
use serde_json::json;
use std::{env, io, path::PathBuf};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

use gpui_kit::component::input::{
    InputEvent, InputState, NumberInputEvent, NumberStep, StepAction, TextareaState,
};
use gpui_kit::*;
use gpui_terminal::{PtyCommand, PtyTransport, TerminalBuilder, TerminalEvent, TerminalView};
use uuid::Uuid;

use crate::{
    accounts::{self, Account, AccountId, WorkspaceState},
    automatic_window::{self, CheckRecord},
    chat::Timeline,
    i18n::UiError,
    live::{self, Conversation},
    provider::{self, AgentSession, Capability, ProviderId},
    settings::SettingsPage,
    updates::{self, UpdateCheck, UpdateCheckSource},
    usage::{self, ProfileUsage},
};

pub(crate) type Terminal = TerminalView<PtyTransport>;

#[derive(Default)]
pub(crate) struct CodexSignIn {
    cancelled: Arc<AtomicBool>,
    pub(crate) browser_url: Option<String>,
    pub(crate) replacement: Option<provider::codex::sign_in::Replacement>,
    pub(crate) publishing: bool,
}

pub(crate) enum TerminalTitle {
    Named(String),
    Shell { key: &'static str, folder: Option<String> },
}

impl TerminalTitle {
    pub(crate) fn localized(&self, language: crate::i18n::Language) -> String {
        use crate::i18n::{message, translate};

        match self {
            Self::Named(name) => name.clone(),
            Self::Shell { key, folder } => {
                let shell = translate(language, key, None);
                match folder {
                    Some(folder) => message!(language, "terminalInFolder", shell = shell, folder = folder.as_str()),
                    None => shell,
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
enum ZoomSurface {
    Interface,
    Terminal,
}

fn adjusted_zoom(current: u16, step: i8) -> u16 {
    if step == 0 {
        100
    } else {
        (current as i16 + i16::from(step) * 10).clamp(75, 160) as u16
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Inspector {
    History,
}

#[derive(Default)]
pub(crate) struct SessionDetails {
    pub(crate) timeline: Option<Timeline>,
    pub(crate) error: Option<UiError>,
    task: Option<Task<()>>,
}

enum UsageRefresh {
    All,
    Provider(ProviderId),
}

pub(crate) struct Workspace {
    terminal_checkout_guards: std::collections::HashMap<Uuid, CheckoutTerminal>,
    pub(crate) expanded_projects: std::collections::HashSet<Uuid>,
    pub(crate) show_archived: bool,
    pub(crate) archive_confirmation: Option<(Uuid, crate::projects::ManagedCheckout)>,
    pub(crate) archive_batch: Option<(Uuid, Vec<crate::projects::ArchiveCandidate>)>,
    pub(crate) branch_removal: Option<(Uuid, Uuid)>,
    pub(crate) archived_checkouts: Vec<crate::projects::ManagedCheckout>,
    pub(crate) archive_busy: bool,
    pub(crate) project_dialog_open: bool,
    pub(crate) clone_open: bool,
    pub(crate) clone_inputs: [Entity<InputState>; 2],
    pub(crate) clone_in_progress: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) selected_project: Option<Uuid>,
    pub(crate) git_preview: Option<(
        Uuid,
        crate::projects::Project,
        PathBuf,
        Option<Result<crate::git::Changes, crate::i18n::UiError>>,
    )>,
    pub(crate) git_mutating: bool,
    pub(crate) git_panel_open: bool,
    pub(crate) git_diff_file: Option<PathBuf>,
    pub(crate) git_commit_message: Entity<InputState>,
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
    pub(crate) project_worktrees: std::collections::HashMap<Uuid, Vec<crate::projects::ManagedCheckout>>,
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
    pub(crate) profile_checks: std::collections::HashMap<AccountId, Option<Result<ProfileHealth, UiError>>>,
    pub(crate) usage: std::collections::HashMap<AccountId, ProfileUsage>,
    pub(crate) usage_refreshing: bool,
    pub(crate) usage_provider: Option<crate::provider::ProviderId>,
    usage_poll_running: bool,
    usage_manual: Option<UsageRefresh>,
    pub(crate) usage_now: u64,
    pub(crate) inspector: Option<Inspector>,
    inspector_watch: Option<Task<()>>,
    pub(crate) details: std::collections::HashMap<Uuid, SessionDetails>,
    pub(crate) accounts: Vec<Account>,
    pub(crate) layout: WorkspaceState,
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
    pub(crate) provider_cli: std::collections::HashMap<ProviderId, Result<(PathBuf, Option<String>), UiError>>,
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
        crate::theme::install(layout.custom_themes.resolve(layout.appearance, window.appearance()), cx);
        let account_name = cx.new(|cx| InputState::new(window, cx));
        let rename_account_name = cx.new(|cx| InputState::new(window, cx));
        let git_commit_message = cx.new(|cx| InputState::new(window, cx));
        let clone_inputs = std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        let project_preferences_inputs = std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        let project_identity_inputs = std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        if let Some(family) = &layout.terminal_font_family
            && !cx.text_system().all_font_names().contains(family)
        {
            layout.terminal_font_family = None;
        }
        let defaults = &layout.project_defaults;
        let default_inputs = [
            defaults.base.clone(),
            defaults.worktree_root.as_ref().map(|path| path.display().to_string()),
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
                // Route the stepper through the same zoom logic as the shortcuts.
                input.set_step(None::<NumberStep>, window, cx);
                input
            })
        };
        let ui_zoom_input = new_zoom_input();
        let terminal_zoom_input = new_zoom_input();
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
                diagnostics::event("projects.sessions.load_failed", json!({"error": error.to_string()}));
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
            }).detach();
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
                archive_confirmation: None,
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
                git_preview: None,
                git_mutating: false,
                git_panel_open: layout
                    .git_panel_open
                    .unwrap_or(layout.selected_checkout.is_some()),
                git_diff_file: None,
                git_commit_message,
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
                usage_now: usage::now(),
                inspector: None,
                inspector_watch: None,
                narrow_sidebar_open: false,
                details: Default::default(),
                accounts,
                layout,
                tabs,
                tab_history: active.iter().cloned().collect(),
                tab_history_cursor: 0,
                active,
                active_project_tabs: Default::default(),
                snippet_name: cx.new(|cx| InputState::new(window, cx)),
                snippet_text: cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .auto_grow(2, 6)
                }),
                snippet_project_only: false,
                terminal_find: cx
                    .new(|cx| InputState::new(window, cx)),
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
            for surface in [ZoomSurface::Interface, ZoomSurface::Terminal] {
                let input = this.zoom_input(surface).clone();
                let current = this.zoom_percent(surface, cx);
                this.set_zoom_percent(surface, current, window, cx);
                cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        let percent = this.entered_zoom_percent(surface, cx);
                        this.set_zoom_percent(surface, percent, window, cx);
                    }
                }).detach();
                cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
                    let step = match event {
                        NumberInputEvent::Step(StepAction::Decrement) => -1,
                        NumberInputEvent::Step(StepAction::Increment) => 1,
                    };
                    let percent = adjusted_zoom(this.entered_zoom_percent(surface, cx), step);
                    this.set_zoom_percent(surface, percent, window, cx);
                }).detach();
            }
            let zoom_owner = cx.weak_entity();
            cx.intercept_keystrokes(move |event, window, cx| {
                let Some(step) = crate::welcome::zoom_step(&event.keystroke) else {
                    return;
                };
                if zoom_owner
                    .update(cx, |this, cx| this.zoom_focused_surface(step, window, cx))
                    .unwrap_or(false)
                {
                    cx.stop_propagation();
                }
            })
            .detach();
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
            for input in [this.local_profile_name.clone(), this.local_profile_email.clone()] {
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
                    this.project_identity.emoji_scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            }).detach();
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
                if this.git_panel_open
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
            if !this.active.as_ref().is_some_and(|active| this.visible_tabs().any(|tab| tab == active)) {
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
                                    Notification::success(message!(language, "delegationCompletedFor", name = name))
                                }
                                Some(false) if this.layout.notify_delegation_failure => {
                                    Notification::error(message!(language, "delegationFailedFor", name = name))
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
                        let account = this.project_sessions.as_ref().and_then(|state| {
                            state.projects.values().find_map(|session| session.chats.get(chat))
                        }).and_then(|binding| this.agent(&binding.account));
                        for kind in approvals {
                            let name = account.map_or(agent.as_str(), |account| account.name.as_str());
                            window.push_notification(
                                Notification::warning(message!(
                                    language, "agentAwaitingApproval", name = name,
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
        self.project_agents.values().any(|state| matches!(
            state,
            AgentState::Ready { live, .. } if live.turn_status() == live::TurnStatus::Working
        ))
    }

    fn watch_requested_chat_opens(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let Ok(data) = crate::platform::data_dir() else { return };
            let mut accepted = std::collections::HashSet::new();
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
                let data = data.clone();
                let requests = cx.background_spawn(async move { crate::mcp::pending_chat_opens(&data) }).await;
                accepted.retain(|path| requests.iter().any(|(request, _)| request == path));
                let Ok(failures) = this.update_in(cx, |this, window, cx| {
                    let mut failures = Vec::new();
                    for (path, request) in requests {
                        let valid = this.project_chat_account(request.project, request.chat)
                            .is_some_and(|account| account.id == request.account
                                && provider::registry().supports(&account.provider, Capability::Delegation));
                        let failure = if !valid {
                            Some("The destination project chat is no longer available.".into())
                        } else {
                            if !this.archive_busy && accepted.insert(path.clone()) {
                                this.start_project_chat(request.project, request.chat, window, cx);
                            }
                            match this.project_agents.get(&request.chat) {
                                Some(AgentState::Failed(error)) => Some(error.localized(crate::i18n::Language::resolve(this.layout.language))),
                                _ => None,
                            }
                        };
                        if let Some(error) = failure {
                            failures.push((path, error));
                        }
                    }
                    failures
                }) else { break };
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
                    }).await;
                }
            }
        })
    }

    fn watch_turn_status(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
                if this.update_in(cx, |this, window, cx| {
                    let mut changed = false;
                    let mut quota_failures = std::collections::HashMap::new();
                    for (chat, state) in &mut this.project_agents {
                        if let AgentState::Ready { live, turn_status, .. } = state {
                            let latest = live.turn_status();
                            changed |= *turn_status != latest;
                            *turn_status = latest;
                            if latest != live::TurnStatus::Working
                                && let Some(failure) = live.take_quota_failure()
                            {
                                quota_failures.insert(*chat, failure);
                            }
                        }
                    }
                    if !quota_failures.is_empty() {
                        for tab in this.tabs.clone() {
                            if let Tab::ProjectChat { project, chat } = tab
                                && let Some(failure) = quota_failures.remove(&chat)
                            {
                                this.switch_project_chat_account(project, chat, failure, window, cx);
                            }
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                }).is_err() {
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
                    this.project_sessions.iter().flat_map(|state| &state.projects)
                        .flat_map(|(project, session)| {
                            session.chats.keys().filter_map(move |chat| {
                                let AgentState::Ready { terminal, live, .. } = agents.get(chat)? else { return None };
                                Some((*project, *chat, terminal.entity_id(), live.conversation_title_source(), live.conversation_identity()))
                            })
                        }).collect::<Vec<_>>()
                }) else { break };
                let (next, observations) = cx.background_spawn(async move {
                    let mut next = std::collections::HashMap::new();
                    let mut observations = Vec::with_capacity(sources.len());
                    for (project, chat, entity, title_source, identity) in sources {
                        let mut title: live::ConversationTitle = cached.remove(&entity).unwrap_or_default();
                        if let Some(source) = title_source {
                            let _ = source.refresh(&mut title);
                        }
                        let thread = identity.and_then(|source| source.read().ok().flatten());
                        observations.push((project, chat, entity, title.title.clone(), thread));
                        next.insert(entity, title);
                    }
                    (next, observations)
                }).await;
                cached = next;
                let _ = this.update_in(cx, |this, _, cx| {
                    let mut changes = Vec::new();
                    for (project, chat, entity, title, thread) in observations {
                        if let Some(AgentState::Ready { terminal, conversation_title, .. }) = this.project_agents.get_mut(&chat)
                            && terminal.entity_id() == entity
                        {
                            if *conversation_title != title {
                                *conversation_title = title;
                                cx.notify();
                            }
                            if let Some(thread) = thread
                                && this.project_sessions.as_ref()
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
                                if let Some(binding) = state.projects.get_mut(&project).and_then(|session| session.chats.get_mut(&chat)) {
                                    binding.thread = Some(thread);
                                }
                            }
                        });
                        cx.notify();
                    }
                });
                cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
            }
        })
    }

    fn watch_usage_schedule(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        let started_at = usage::now();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                if this.update_in(cx, |this, window, cx| {
                    this.check_usage_schedules(started_at, window, cx);
                }).is_err() {
                    break;
                }
                cx.background_executor().timer(std::time::Duration::from_secs(10)).await;
            }
        })
    }

    fn check_usage_schedules(&mut self, started_at: u64, window: &Window, cx: &mut Context<Self>) {
        let now = chrono::Local::now();
        for account in &self.accounts {
            let id = &account.id;
            if self.deleting_provider_account.as_ref() == Some(id) || self.codex_sign_ins.contains_key(id) {
                continue;
            }
            let Ok(adapter) = provider::registry()
                .require(&account.provider, Capability::AutomaticUsageWindow)
                .cloned()
            else {
                continue;
            };
            let Some(policy) = adapter.automatic_window().map(|window| window.policy()) else {
                continue;
            };
            let Some(&target) = self.layout.usage_window_targets.get(id) else { continue };
            let Some(&enabled_at) = self.layout.automatic_usage_windows.get(id) else { continue };
            let Some(slot) = automatic_window::due_slot(
                now, target, policy.short_minutes, started_at.max(enabled_at),
            ) else { continue };
            if self.usage_schedule_history.get(id).is_some_and(|records| {
                records.iter().any(|record| !record.immediate && record.slot == slot && !record.retry)
            }) || !self.usage_schedule_running.insert(id.clone()) {
                continue;
            }
            let ready = self.account_has_live_chat(id);
            let id = id.clone();
            let home = account.home.clone();
            cx.spawn_in(window, async move |this, cx| {
                let result = cx.background_spawn(async move {
                    let window = adapter.automatic_window().ok_or_else(|| io::Error::other("Janela automática indisponível."))?;
                    automatic_window::check_scheduled(window, &home, slot, ready)
                }).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.usage_schedule_running.remove(&id);
                    match result {
                        Ok(records) => {
                            if this.usage_schedule_history.get(&id) != Some(&records) {
                                this.usage_schedule_history.insert(id, records);
                                window.refresh();
                                cx.notify();
                            }
                        }
                        Err(error) => {
                            diagnostics::event("usage.scheduled_window.history_failed", json!({
                                "profile": id, "error_kind": format!("{:?}", error.kind())
                            }));
                        }
                    }
                });
            }).detach();
        }
    }

    fn watch_usage(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let mut attempted = std::collections::HashMap::new();
            let mut failures = std::collections::HashMap::new();
            let mut identities = std::collections::HashMap::new();
            loop {
                let now = usage::now();
                let Ok((profiles, manual)) = this.update_in(cx, |this, _, _| {
                    let profiles = this
                        .accounts
                        .iter()
                        .filter(|account| this.deleting_provider_account.as_ref() != Some(&account.id)
                            && !this.codex_sign_ins.contains_key(&account.id))
                        .map(|account| {
                            let ready = this.account_has_live_chat(&account.id);
                            (
                                account.id.clone(),
                                account.home.clone(),
                                account.provider.clone(),
                                ready,
                                (!this.layout.usage_window_targets.contains_key(&account.id))
                                    .then(|| this.layout.automatic_usage_windows.get(&account.id).copied())
                                    .flatten(),
                            )
                        })
                        .collect::<Vec<_>>();
                    this.usage_poll_running = true;
                    (profiles, std::mem::take(&mut this.usage_manual))
                }) else {
                    break;
                };
                let manual_refresh = manual.is_some();
                let (latest, attempts, errors, account_identities, window_history) = cx
                    .background_spawn(async move {
                        let mut latest = std::collections::HashMap::new();
                        let mut window_history = Vec::new();
                        for (id, home, provider, ready, automatic_window) in profiles {
                            let manual = match &manual {
                                Some(UsageRefresh::All) => true,
                                Some(UsageRefresh::Provider(target)) => target == &provider,
                                None => false,
                            };
                            let Ok(adapter) = provider::registry().resolve(&provider) else { continue };
                            let source = adapter.usage();
                            let due = attempted.get(&id).is_none_or(|at: &u64| {
                                now.saturating_sub(*at) >= usage::REFRESH_SECONDS
                            });
                            if manual || (!manual_refresh && due) {
                                attempted.insert(id.clone(), now);
                                if let Ok(identity) = adapter.account_identity(&home) {
                                    identities.insert(id.clone(), identity);
                                }
                                if let Some(source) = source {
                                    let result = {
                                        if ready {
                                            source.refresh_open_session(&home, manual)
                                        } else {
                                            source.refresh_closed_profile(&home, manual)
                                        }
                                    };
                                    match result {
                                        Ok(()) => {
                                            failures.remove(&id);
                                        }
                                        Err(error) => {
                                            failures.insert(id.clone(), error.to_string());
                                        }
                                    }
                                    if let Some(enabled_at) = automatic_window
                                        && let Some(connector) = adapter.automatic_window()
                                        && let Some(records) = automatic_window::run_due(connector, &home, enabled_at)
                                    {
                                        window_history.push((id.clone(), records));
                                    }
                                }
                            }
                            let thread = source.filter(|_| ready).and_then(|source| source.usage_conversation(&home));
                            let mut value = usage::read(&home, thread.as_deref());
                            value.identity = identities.get(&id).cloned().flatten();
                            value.error = failures.get(&id).cloned();
                            latest.insert(id, value);
                        }
                        identities.retain(|id, _| latest.contains_key(id));
                        attempted.retain(|id, _| latest.contains_key(id));
                        failures.retain(|id, _| latest.contains_key(id));
                        (latest, attempted, failures, identities, window_history)
                    })
                    .await;
                attempted = attempts;
                failures = errors;
                identities = account_identities;
                if this
                    .update_in(cx, |this, window, cx| {
                        this.usage_poll_running = false;
                        let minute_changed = this.usage_now / 60 != now / 60;
                        let history_changed = !window_history.is_empty();
                        this.usage_schedule_history.extend(window_history);
                        if history_changed {
                            window.refresh();
                        }
                        if manual_refresh {
                            this.usage_refreshing = false;
                        }
                        if this.usage != latest || minute_changed || manual_refresh || history_changed {
                            this.usage = latest;
                            this.usage_now = now;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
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
                    if this.git_mutating || !this.git_panel_open {
                        return None;
                    }
                    let (id, project, path, Some(_)) = this.git_preview.as_ref()? else {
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
                            *id,
                            project.clone(),
                            path.clone(),
                            this.git_diff_file.clone(),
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
                        if let Some((id, _, _, preview)) = &mut this.git_preview
                            && *id == request
                            && preview.as_ref() != Some(&result)
                        {
                            diagnostics::event(
                                "projects.git.external_refresh",
                                json!({"project": project_id, "ok": result.is_ok()}),
                            );
                            *preview = Some(result);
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

    pub(crate) fn request_usage_refresh(&mut self, cx: &mut Context<Self>) {
        self.request_scoped_usage_refresh(None, cx);
    }

    pub(crate) fn request_scoped_usage_refresh(&mut self, provider: Option<ProviderId>, cx: &mut Context<Self>) {
        if self.usage_refreshing {
            return;
        }
        diagnostics::event("workspace.usage.refresh", json!({"provider": provider.as_ref()}));
        self.usage_refreshing = true;
        self.usage_manual = Some(provider.map_or(UsageRefresh::All, UsageRefresh::Provider));
        cx.notify();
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
        self.layout.git_panel_open = Some(self.git_panel_open);
        self.layout.selected_project = self.selected_project;
        if self.project_sessions.as_ref().is_some_and(|state| state.selected_project != self.selected_project) {
            let selected = self.selected_project;
            self.edit_project_sessions(|state| state.selected_project = selected);
        }
        accounts::save_workspace(&self.layout)
    }

    pub(crate) fn activate(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.contains(&tab)
            && self.tab_history.get(self.tab_history_cursor) != Some(&tab)
        {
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
        self.archive_confirmation = None;
        self.archive_batch = None;
        self.branch_removal = None;
        diagnostics::event("workspace.activate", json!({"tab": format!("{tab:?}")}));
        if !self.tabs.contains(&tab) {
            return;
        }
        self.settings_page = None;
        if self.active.as_ref() != Some(&tab) {
            self.inspector = None;
            self.inspector_watch = None;
        }
        self.terminal_find_target = None;
        self.terminal_match = None;
        self.active = Some(tab.clone());
        if let Tab::ProjectChat { project, chat } = &tab {
            self.selected_project = Some(*project);
            self.expanded_projects.insert(*project);
            self.edit_project_sessions(|state| {
                if let Some(session) = state.projects.get_mut(project) {
                    session.open_chat(*chat);
                }
            });
            if !self.project_agents.contains_key(chat) {
                self.start_project_chat(*project, *chat, window, cx);
            }
        }
        self.sync_active_checkout(window, cx);
        self.active_project_tabs.insert(self.selected_project, tab.clone());
        if let Tab::Terminal(id) = &tab
            && let Some(project) = self.selected_project
        {
            self.edit_project_sessions(|state| {
                let session = state.projects.entry(project).or_default();
                if session.tabs.iter().any(|tab| tab.id == *id) {
                    session.active_tab = Some(*id);
                }
            });
        }
        let terminal = self.main_terminal(&tab);
        if let Some(terminal) = terminal {
            terminal.focus_handle(cx).focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        self.persist(cx);
    }

    fn tab_checkout(&self, tab: &Tab) -> Option<(Uuid, &std::path::Path)> {
        match tab {
            Tab::ProjectChat { project, chat } => self.project_chat_paths.get(chat).map(|path| (*project, path.as_path())),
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
            self.git_preview = None;
            self.git_diff_file = None;
            return;
        }
        if self.active.is_none() {
            self.layout.selected_checkout = None;
            self.git_preview = None;
            self.git_diff_file = None;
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
            self.git_preview = None;
            self.git_diff_file = None;
            return;
        };
        self.selected_project = Some(project.id);
        self.expanded_projects.insert(project.id);
        if self.git_panel_open {
            if !self
                .git_preview
                .as_ref()
                .is_some_and(|(_, current, current_path, _)| {
                    current.id == project.id && *current_path == path
                })
            {
                self.inspect_checkout(project, path, window, cx);
            }
        } else {
            self.layout.selected_checkout = Some(path);
        }
    }

    pub(crate) fn project_chat_account(&self, project: Uuid, chat: Uuid) -> Option<&Account> {
        let binding = self.project_sessions.as_ref()?.projects.get(&project)?.chats.get(&chat)?;
        if !binding.enabled || self.deleting_provider_account.as_ref() == Some(&binding.account) {
            return None;
        }
        self.agent(&binding.account)
    }

    pub(crate) fn open_project_chat(&mut self, project: Uuid, chat: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        if self.project_chat_account(project, chat).is_none() {
            return;
        }
        let tab = Tab::ProjectChat { project, chat };
        if !self.tabs.contains(&tab) {
            self.tabs.push(tab.clone());
        }
        self.activate(tab, window, cx);
    }

    pub(crate) fn start_project_chat(&mut self, project: Uuid, chat: Uuid, window: &Window, cx: &mut Context<Self>) {
        self.launch_project_chat(project, chat, None, None, window, cx);
    }

    pub(crate) fn move_project_chat(&mut self, project: Uuid, chat: Uuid, worktree: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        self.launch_project_chat(project, chat, Some(worktree), None, window, cx);
        if matches!(self.project_agents.get(&chat), Some(AgentState::Starting { .. })) {
            self.open_project_chat(project, chat, window, cx);
        }
    }

    pub(crate) fn new_chat_in_worktree(&mut self, project: Uuid, chat: Uuid, worktree: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.project_chat_account(project, chat).map(|account| account.id.clone()) else {
            return;
        };
        let mut new_chat = None;
        let saved = self.edit_project_sessions(|state| {
            new_chat = state.projects.get_mut(&project).map(|session| session.new_chat(account, Some(worktree)));
        });
        if saved && let Some(chat) = new_chat {
            self.open_project_chat(project, chat, window, cx);
        }
    }

    pub(crate) fn set_project_chat_fallback(
        &mut self, project: Uuid, chat: Uuid, reserve: Option<AccountId>, cx: &mut Context<Self>,
    ) {
        if matches!(self.project_agents.get(&chat), Some(AgentState::Starting { .. })) {
            return;
        }
        self.edit_project_sessions(|state| {
            if let Some(binding) = state.projects.get_mut(&project).and_then(|session| session.chats.get_mut(&chat)) {
                binding.fallback_account = reserve;
            }
        });
        cx.notify();
    }

    fn switch_project_chat_account(
        &mut self, project: Uuid, chat: Uuid, failure: live::QuotaFailure, window: &Window, cx: &mut Context<Self>,
    ) {
        let Some(binding) = self.project_sessions.as_ref().and_then(|state| state.projects.get(&project))
            .and_then(|session| session.chats.get(&chat)) else { return };
        let Some(reserve) = binding.fallback_account.as_ref() else { return };
        let Some(account) = self.agent(reserve).filter(|account| {
            account.id != binding.account && account.provider == provider::ProviderId::CODEX
                && self.deleting_provider_account.as_ref() != Some(&account.id)
                && !self.codex_sign_ins.contains_key(&account.id)
        }).cloned() else {
            self.error = Some(UiError::message("projectChatFallbackUnavailable"));
            cx.notify();
            return;
        };
        self.launch_project_chat(project, chat, None, Some((account, failure)), window, cx);
    }

    fn launch_project_chat(&mut self, project: Uuid, chat: Uuid, target: Option<Uuid>, fallback: Option<(Account, live::QuotaFailure)>, window: &Window, cx: &mut Context<Self>) {
        let busy = match self.project_agents.get(&chat) {
            Some(AgentState::Starting { .. }) => true,
            Some(AgentState::Ready { live, .. }) => (target.is_none() && fallback.is_none()) || live.turn_status() == live::TurnStatus::Working,
            _ => false,
        };
        if self.archive_busy || busy {
            if target.is_some() {
                self.error = Some(UiError::message("projectChatWaitForIdle"));
                cx.notify();
            }
            return;
        }
        let Some(account) = self.project_chat_account(project, chat).cloned() else {
            return;
        };
        if self.codex_sign_ins.contains_key(&account.id) {
            self.error = Some(UiError::message("codexSignInInProgress"));
            cx.notify();
            return;
        }
        let Some(repository) = self.projects.iter().find(|entry| entry.id == project).cloned() else {
            return;
        };
        let repository = repository.with_defaults(&self.layout.project_defaults);
        let binding = self.project_sessions.as_ref().unwrap().projects[&project].chats[&chat].clone();
        if target.is_some() && target == binding.worktree {
            return;
        }
        if target.is_some() && binding.worktree.is_some()
            && !provider::registry().resolve(&account.provider)
                .is_ok_and(|adapter| adapter.can_move_conversation())
        {
            self.error = Some(UiError::message("projectChatResumeUnsupported"));
            cx.notify();
            return;
        }
        let tab = Tab::ProjectChat { project, chat };
        if fallback.is_none() {
            self.split_terminals.retain(|split| split.owner != tab);
        }
        let (mut previous_live, previous_view) = match self.project_agents.remove(&chat) {
            Some(AgentState::Ready { live, terminal, turn_status, conversation_title, _subscription }) => {
                (Some(live), fallback.as_ref().map(|_| (terminal, turn_status, conversation_title, _subscription)))
            }
            _ => (None, None),
        };
        let previous_path = self.project_chat_paths.remove(&chat);
        let permissions = self.layout.agent_permission_mode;
        let account_id = account.id.clone();
        let switched_account = fallback.as_ref().map(|(destination, failure)| (destination.id.clone(), failure.thread.clone()));
        let task = cx.spawn_in(window, async move |this, cx| {
            let (result, recoverable) = cx.background_spawn(async move {
                let result = (|| {
                    let data = crate::platform::data_dir()?;
                    let guard = repository.session_guard(&data)?;
                    let worktree = match target.or(binding.worktree) {
                        Some(id) if target != Some(chat) => repository.managed_checkout(&data, id)?,
                        _ => repository.ensure_chat_checkout(&data, chat)?,
                    };
                    if worktree.phase != crate::projects::CheckoutPhase::Ready {
                        return Err(crate::i18n::io_message(io::ErrorKind::NotFound, "gitCheckoutUnavailable"));
                    }
                    let path = repository.resolve_checkout(&worktree.path)?;
                    let mut previous = repository.previous_checkout_paths(&path).to_vec();
                    if target.is_some()
                        && let Some(old) = binding.worktree
                    {
                        previous.push(repository.managed_checkout(&data, old)?.path);
                    }
                    let fallback_identity = if let Some((destination, failure)) = &fallback {
                        let source = previous_live.as_mut().ok_or(io::ErrorKind::NotFound)?;
                        Some(source.prepare_account_fallback(&destination.home, failure)?)
                    } else {
                        None
                    };
                    drop(previous_live.take());
                    // Each provider checkpoints the conversation under this chat ID.
                    // The project index is updated asynchronously for discovery and history.
                    let (launch_account, thread) = fallback.as_ref().map_or((&account, None), |(destination, failure)| {
                        (destination, Some(failure.thread.as_str()))
                    });
                    let mut live = start_agent(launch_account, thread, Some((&path, chat, &previous)), permissions)?;
                    if let Some(email) = fallback_identity {
                        live.confirm_account_fallback(&email)?;
                    } else if target.is_some() && binding.worktree.is_some() {
                        live.confirm_checkout_move()?;
                    }
                    live.hold_checkout(guard);
                    Ok::<_, io::Error>((worktree.id, path, live))
                })();
                let recoverable = if fallback.is_some()
                    && previous_live.as_ref().is_some_and(|live| !live.account_fallback_stopped())
                {
                    previous_live.take()
                } else {
                    None
                };
                (result, recoverable)
            }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.projects.iter().any(|entry| entry.id == project)
                    || !this.project_chat_account(project, chat).is_some_and(|account| account.id == account_id)
                {
                    this.stop_project_chat(chat, cx);
                    cx.background_spawn(async move { drop((result, recoverable)) }).detach();
                    return;
                }
                let result = match (result, recoverable, previous_view) {
                    (Err(error), Some(live), Some((terminal, turn_status, conversation_title, _subscription))) => {
                        if let Some(path) = previous_path {
                            this.project_chat_paths.insert(chat, path);
                        }
                        if this.active.as_ref() == Some(&tab) && this.settings_page.is_none() {
                            terminal.focus_handle(cx).focus(window, cx);
                        }
                        this.project_agents.insert(chat, AgentState::Ready { live, terminal, turn_status, conversation_title, _subscription });
                        this.error = Some(UiError::context("projectChatFallbackFailed", error));
                        cx.notify();
                        return;
                    }
                    (result, _, _) => result,
                };
                if switched_account.as_ref().is_some_and(|(id, _)| {
                    this.agent(id).is_none() || this.deleting_provider_account.as_ref() == Some(id)
                        || this.codex_sign_ins.contains_key(id)
                }) {
                    this.project_agents.remove(&chat);
                    cx.background_spawn(async move { drop(result) }).detach();
                    this.error = Some(UiError::message("projectChatFallbackUnavailable"));
                    if this.tabs.contains(&tab) {
                        this.start_project_chat(project, chat, window, cx);
                    }
                    cx.notify();
                    return;
                }
                let state = match result {
                    Ok((worktree, path, live)) => {
                        match terminal(live.terminal().env("ANGELOS_PROJECT_CHAT", chat.to_string()), this.terminal_view_style(cx), live.prompt_input(), cx) {
                            Ok(terminal) => {
                                let saved = this.edit_project_sessions(|state| {
                                    if let Some(binding) = state.projects.get_mut(&project).and_then(|session| session.chats.get_mut(&chat)) {
                                        binding.worktree = Some(worktree);
                                        if let Some((id, thread)) = &switched_account {
                                            binding.account = id.clone();
                                            binding.thread = Some(thread.clone());
                                            binding.fallback_account = None;
                                        }
                                    }
                                });
                                if !saved {
                                    drop(terminal);
                                    cx.background_spawn(async move { drop(live) }).detach();
                                    let error = this.error.clone().unwrap_or_else(|| UiError::message("conversationProjectUnavailable"));
                                    this.project_agents.remove(&chat);
                                    if switched_account.is_some() && this.tabs.contains(&tab) {
                                        this.start_project_chat(project, chat, window, cx);
                                    } else {
                                        this.project_agents.insert(chat, AgentState::Failed(error));
                                    }
                                    cx.notify();
                                    return;
                                }
                                this.project_chat_paths.insert(chat, path);
                                if let Some(entry) = this.projects.iter().find(|entry| entry.id == project).cloned() {
                                    this.refresh_project(entry, window, cx);
                                }
                                if this.active.as_ref() == Some(&tab) && this.settings_page.is_none() {
                                    this.sync_active_checkout(window, cx);
                                    terminal.focus_handle(cx).focus(window, cx);
                                }
                                let subscription = cx.subscribe_in(&terminal, window, move |this, terminal, event, _, cx| {
                                    if matches!(event, TerminalEvent::Exited(_))
                                        && matches!(this.project_agents.get(&chat), Some(AgentState::Ready { terminal: active, .. }) if active.entity_id() == terminal.entity_id())
                                    {
                                        this.stop_project_chat(chat, cx);
                                        let name = crate::i18n::message!(crate::i18n::Language::resolve(this.layout.language), "genericAgent");
                                        this.project_agents.insert(chat, AgentState::Failed(UiError::with_arg("agentSessionEnded", "name", name)));
                                        cx.notify();
                                    }
                                });
                                AgentState::Ready {
                                    terminal,
                                    turn_status: live.turn_status(),
                                    live,
                                    conversation_title: None,
                                    _subscription: subscription,
                                }
                            }
                            Err(error) => AgentState::Failed(error),
                        }
                    }
                    Err(error) => AgentState::Failed(error.into()),
                };
                if (target.is_some() || switched_account.is_some()) && let AgentState::Failed(error) = state {
                    this.project_agents.remove(&chat);
                    let key = if switched_account.is_some() { "projectChatFallbackFailed" } else { "projectChatMoveFailed" };
                    this.error = Some(UiError::context(key, error));
                    if this.tabs.contains(&tab) {
                        this.start_project_chat(project, chat, window, cx);
                    }
                    cx.notify();
                    return;
                }
                this.project_agents.insert(chat, state);
                cx.notify();
            });
        });
        self.project_agents.insert(chat, AgentState::Starting { _task: task });
        cx.notify();
    }

    fn stop_project_chat(&mut self, chat: Uuid, cx: &mut Context<Self>) {
        self.project_chat_paths.remove(&chat);
        self.details.remove(&chat);
        if let Some(AgentState::Ready { live, .. }) = self.project_agents.remove(&chat) {
            cx.background_spawn(async move { drop(live) }).detach();
        }
    }

    fn account_has_live_chat(&self, account: &AccountId) -> bool {
        self.project_sessions.as_ref().is_some_and(|state| state.projects.values().any(|session| {
            session.chats.iter().any(|(chat, binding)| {
                &binding.account == account && matches!(self.project_agents.get(chat), Some(AgentState::Ready { .. }))
            })
        }))
    }

    pub(crate) fn focus_account_chat(&mut self, account: &AccountId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(project) = self.selected_project else { return false };
        if let Some(Tab::ProjectChat { chat, .. }) = self.active
            && self.project_chat_account(project, chat).is_some_and(|active| &active.id == account)
        {
            self.open_project_chat(project, chat, window, cx);
            return true;
        }
        let Some(session) = self.project_sessions.as_ref().and_then(|state| state.projects.get(&project)) else {
            return false;
        };
        let mut chats = session.chats.iter().filter(|(_, binding)| binding.enabled && &binding.account == account);
        let chat = match (chats.next(), chats.next()) {
            (Some((&id, _)), None) => id,
            _ => return false,
        };
        self.open_project_chat(project, chat, window, cx);
        true
    }

    pub(crate) fn close(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event(
            "workspace.close",
            json!({"tab": format!("{tab:?}")}),
        );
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
                        (tab.content == crate::project_sessions::ProjectTabContent::Chat { chat: *chat }).then_some(tab.id)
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

    pub(crate) fn open_terminal(
        &mut self,
        name: TerminalTitle,
        command: PtyCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.archive_busy {
            return;
        }
        let id = Uuid::new_v4();
        self.add_terminal(id, name, command, cx);
        self.activate(Tab::Terminal(id), window, cx);
    }

    fn add_terminal(
        &mut self,
        id: Uuid,
        name: TerminalTitle,
        command: PtyCommand,
        cx: &mut Context<Self>,
    ) {
        self.terminals.push((
            id,
            name,
            terminal(command, self.terminal_view_style(cx), None, cx),
        ));
        self.tabs.push(Tab::Terminal(id));
    }

    pub(crate) fn open_split_terminal(
        &mut self,
        direction: SplitDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active.clone() else {
            return;
        };
        if self.split_terminals.iter().any(|split| split.owner == tab) {
            return;
        }
        if self.archive_busy {
            return;
        }
        let mut command = self.shell_command().1;
        let mut guard = None;
        if let Some(path) = self.layout.selected_checkout.as_ref()
            && let Some(project) = self
                .projects
                .iter()
                .find(|p| Some(p.id) == self.selected_project)
        {
            let checkout = crate::platform::data_dir().and_then(|data| {
                let guard = project.session_guard(&data)?;
                Ok((project.resolve_checkout(path)?, guard))
            });
            match checkout {
                Ok((path, activity)) => {
                    command = command.cwd(crate::platform::terminal_directory(&path));
                    guard = Some(activity);
                }
                Err(error) => {
                    self.set_io_error(error);
                    cx.notify();
                    return;
                }
            }
        }
        match terminal(command, self.terminal_view_style(cx), None, cx) {
            Ok(view) => {
                view.focus_handle(cx).focus(window, cx);
                self.split_terminals.push(TerminalSplit {
                    owner: tab,
                    view,
                    direction,
                    ratio: 0.5,
                    expanded: None,
                    _guard: guard,
                });
                self.error = None;
            }
            Err(error) => self.error = Some(error.into()),
        }
        cx.notify();
    }

    pub(crate) fn main_terminal(&self, tab: &Tab) -> Option<&Entity<Terminal>> {
        match tab {
            Tab::ProjectChat { chat, .. } => match self.project_agents.get(chat) {
                Some(AgentState::Ready { terminal, .. }) => Some(terminal),
                _ => None,
            },
            Tab::Terminal(id) => self
                .terminals
                .iter()
                .find(|row| row.0 == *id)
                .and_then(|row| row.2.as_ref().ok()),
        }
    }

    pub(crate) fn open_terminal_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active.as_ref() else {
            return;
        };
        let focused_aux = self.split_terminals.iter().find(|split| {
            &split.owner == tab
                && (split.expanded == Some(true) || split.view.focus_handle(cx).is_focused(window))
        });
        let view = focused_aux
            .map(|split| &split.view)
            .or_else(|| self.main_terminal(tab));
        if let Some(view) = view {
            self.terminal_find_target = Some(view.clone());
            self.find_terminal_text(false, true, cx);
            self.terminal_find
                .read(cx)
                .focus_handle(cx)
                .focus(window, cx);
        }
    }

    pub(crate) fn close_terminal_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.terminal_find_target.take() {
            let focus = view.focus_handle(cx);
            window.defer(cx, move |window, cx| focus.focus(window, cx));
            cx.notify();
        }
    }

    pub(crate) fn find_terminal_text(
        &mut self,
        backwards: bool,
        restart: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.terminal_find_target.as_ref() else {
            return;
        };
        let query = self.terminal_find.read(cx).value();
        let result = view.update(cx, |view, cx| {
            view.find_text(
                &query,
                backwards,
                self.terminal_find_regex,
                self.terminal_find_case,
                restart,
                cx,
            )
        });
        match result {
            Ok(found) => {
                self.terminal_match = found;
                self.terminal_find_error = None;
            }
            Err(error) => {
                self.terminal_match = None;
                self.terminal_find_error = Some(error);
            }
        }
        cx.notify();
    }

    pub(crate) fn change_split_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active.as_ref() else {
            return;
        };
        let Some(split) = self
            .split_terminals
            .iter_mut()
            .find(|split| &split.owner == tab)
        else {
            return;
        };
        let main = split.view.focus_handle(cx).is_focused(window);
        if split.expanded.is_some() {
            split.expanded = Some(!main);
        }
        let auxiliary = split.view.clone();
        let view = if main {
            self.main_terminal(tab).cloned()
        } else {
            Some(auxiliary)
        };
        if let Some(view) = view {
            view.focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn toggle_expanded_terminal(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(split) = self
            .split_terminals
            .iter_mut()
            .find(|split| self.active.as_ref() == Some(&split.owner))
        {
            split.expanded = if split.expanded.is_some() {
                None
            } else {
                Some(split.view.focus_handle(cx).is_focused(window))
            };
            cx.notify();
        }
    }

    pub(crate) fn close_split_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active.clone() else {
            return;
        };
        if let Some(index) = self
            .split_terminals
            .iter()
            .position(|split| split.owner == tab)
        {
            self.split_terminals.remove(index);
            self.activate(tab, window, cx);
        }
    }

    pub(crate) fn ui_zoom(&self) -> u16 {
        self.layout.ui_zoom_percent.unwrap_or(100).clamp(75, 160)
    }

    fn zoom_input(&self, surface: ZoomSurface) -> &Entity<InputState> {
        match surface {
            ZoomSurface::Interface => &self.ui_zoom_input,
            ZoomSurface::Terminal => &self.terminal_zoom_input,
        }
    }

    fn zoom_percent(&self, surface: ZoomSurface, cx: &App) -> u16 {
        match surface {
            ZoomSurface::Interface => self.ui_zoom(),
            ZoomSurface::Terminal => self.terminal_zoom(cx),
        }
    }

    fn entered_zoom_percent(&self, surface: ZoomSurface, cx: &App) -> u16 {
        self.zoom_input(surface)
            .read(cx)
            .value()
            .parse()
            .unwrap_or_else(|_| self.zoom_percent(surface, cx))
            .clamp(75, 160)
    }

    fn set_zoom_percent(
        &mut self,
        surface: ZoomSurface,
        percent: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let percent = percent.clamp(75, 160);
        let input = self.zoom_input(surface);
        let text = percent.to_string();
        if input.read(cx).value().as_str() != text {
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        if self.zoom_percent(surface, cx) != percent {
            match surface {
                ZoomSurface::Interface => {
                    self.layout.ui_zoom_percent = Some(percent);
                    self.persist(cx);
                }
                ZoomSurface::Terminal => {
                    self.layout.terminal_zoom_percent = Some(percent);
                    self.layout.terminal_font_size = None;
                    self.apply_terminal_preferences(cx);
                }
            }
        }
    }

    fn zoom_focused_surface(&mut self, step: i8, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.settings_page.is_none()
            && !self.project_dialog_open
            && let Some(tab) = self.active.as_ref()
        {
            let auxiliary = self
                .split_terminals
                .iter()
                .find(|split| &split.owner == tab)
                .map(|split| &split.view);
            let terminal = auxiliary
                .into_iter()
                .chain(self.main_terminal(tab))
                .find(|view| view.focus_handle(cx).is_focused(window));
            if let Some(view) = terminal {
                view.update(cx, |terminal, cx| terminal.zoom_font(step, cx));
                return true;
            }
        }
        self.set_zoom_percent(ZoomSurface::Interface, adjusted_zoom(self.ui_zoom(), step), window, cx);
        true
    }

    pub(crate) fn terminal_view_style(&self, cx: &App) -> gpui_terminal::TerminalStyle {
        let mut style = crate::theme::terminal_style(
            self.layout.terminal_font_family.as_deref(),
            self.terminal_zoom(cx),
            !self.layout.terminal_independent_palette,
            cx,
        );
        style.link_click = match self.layout.terminal_link_click {
            accounts::TerminalLinkClick::Menu => gpui_terminal::LinkClick::Menu,
            accounts::TerminalLinkClick::Open => gpui_terminal::LinkClick::Open,
            accounts::TerminalLinkClick::Modifier => gpui_terminal::LinkClick::Modifier,
        };
        let language = crate::i18n::Language::resolve(self.layout.language);
        style.link_browser_label = crate::i18n::message!(language, "terminalLinkBrowser").into();
        style.link_modifier_hint = crate::i18n::message!(language, "terminalLinkCtrlClick").into();
        style.link_copy_label = crate::i18n::message!(language, "terminalLinkCopy").into();
        style.link_settings_label = crate::i18n::message!(language, "terminalLinkSettings").into();
        style.paste_requires_protection = crate::i18n::message!(language, "terminalProtectedPasteRequired").into();
        style.file_path_rejected = crate::i18n::message!(language, "terminalFilePathRejected").into();
        style.image_limit = crate::i18n::message!(language, "terminalImageLimit").into();
        style.preparing_image = crate::i18n::message!(language, "terminalPreparingImage").into();
        style.image_failed = crate::i18n::message!(language, "terminalImageFailed").into();
        style.input_failed = crate::i18n::message!(language, "terminalInputFailed").into();
        style.clipboard_writes = self.layout.terminal_clipboard_writes;
        style.padding = crate::theme::ui_rem(8.);
        style
    }

    pub(crate) fn terminal_zoom(&self, cx: &App) -> u16 {
        self.layout.terminal_zoom_percent.unwrap_or_else(|| {
            self.layout.terminal_font_size.map_or(100, |size| {
                let base = gpui_kit::component::Theme::global(cx).mono_font_size.as_f32();
                (100. * f32::from(size.clamp(10, 24)) / base).round() as u16
            })
        }).clamp(75, 160)
    }

    pub(crate) fn apply_terminal_preferences(&mut self, cx: &mut Context<Self>) {
        self.refresh_terminal_styles(cx);
        self.persist(cx);
    }

    pub(crate) fn refresh_terminal_styles(&mut self, cx: &mut Context<Self>) {
        let style = self.terminal_view_style(cx);
        for terminal in self
            .project_agents
            .values()
            .filter_map(|state| match state {
                AgentState::Ready { terminal, .. } => Some(terminal),
                _ => None,
            })
            .chain(self.split_terminals.iter().map(|split| &split.view))
            .chain(
                self.terminals
                    .iter()
                    .filter_map(|(_, _, result)| result.as_ref().ok()),
            )
        {
            terminal.update(cx, |terminal, cx| terminal.set_style(style.clone(), cx));
        }
        cx.notify();
    }

    pub(crate) fn terminal_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(project) = self.projects.iter().find(|p| Some(p.id) == self.selected_project).cloned() {
            let path = self.layout.selected_checkout.clone().unwrap_or_else(|| project.primary_checkout.clone());
            self.launch_checkout_terminal(project, path, false, window, cx);
        } else {
            let (key, command) = self.shell_command();
            self.open_terminal(TerminalTitle::Shell { key, folder: None }, command, window, cx);
        }
    }

    fn shell_command(&self) -> (&'static str, PtyCommand) {
        #[cfg(windows)]
        let (label, command) = if self.layout.terminal_cmd {
            ("commandPromptShell", PtyCommand::new("cmd.exe").arg("/Q"))
        } else {
            (
                "powerShellName",
                PtyCommand::new("powershell.exe").arg("-NoLogo"),
            )
        };
        #[cfg(not(windows))]
        let (label, command) = ("terminal", PtyCommand::new(crate::platform::shell()));
        (label, command)
    }

    pub(crate) fn check_updates(
        &mut self,
        source: UpdateCheckSource,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.update_check, UpdateCheck::Checking)
            || !matches!(self.update_transfer, updates::Transfer::Idle)
        {
            return;
        }
        self.update_check = UpdateCheck::Checking;
        diagnostics::event("workspace.updates.check", json!({"startup": source == UpdateCheckSource::Startup}));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (result, target) = cx
                .background_spawn(async { (updates::check(), updates::install::Target::detect().ok()) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                use gpui_kit::component::{WindowExt, notification::Notification};

                let language = crate::i18n::Language::resolve(this.layout.language);
                this.update_target = target;
                this.update_check = match result {
                    Ok(Some(release)) => {
                        diagnostics::event(
                            "workspace.updates.available",
                            json!({"version": release.tag_name}),
                        );
                        if source != UpdateCheckSource::Settings {
                            let workspace = cx.weak_entity();
                            let can_download = target.is_some_and(|target| release.package(target).is_some());
                            window.push_notification(
                                Notification::info(crate::i18n::message!(language, "versionAvailable", version = release.tag_name.as_str()))
                                .title(crate::i18n::message!(language, "angelosUpdate"))
                                .action(move |_, _, cx| {
                                    let language = workspace
                                        .upgrade()
                                        .map(|entity| crate::i18n::Language::resolve(entity.read(cx).layout.language))
                                        .unwrap_or(language);
                                    let workspace = workspace.clone();
                                    crate::ui::action_button("view-available-update")
                                        .label(crate::i18n::translate(language, if can_download { "updateDownload" } else { "viewUpdate" }, None))
                                        .on_click(cx.listener(move |toast, _, window, cx| {
                                            let _ = workspace.update(cx, |this, cx| {
                                                this.show_settings_page(
                                                    SettingsPage::Updates,
                                                    window,
                                                    cx,
                                                );
                                                if can_download {
                                                    this.download_update(window, cx);
                                                }
                                            });
                                            toast.dismiss(window, cx);
                                        }))
                                }),
                                cx,
                            );
                        }
                        UpdateCheck::Available(release)
                    }
                    Ok(None) => {
                        diagnostics::event("workspace.updates.current", json!({}));
                        if source == UpdateCheckSource::ProfileMenu {
                            window.push_notification(Notification::success(crate::i18n::message!(language, "upToDate")), cx);
                        }
                        UpdateCheck::Current
                    }
                    Err(error) => {
                        diagnostics::event("workspace.updates.failed", json!({"reason": error}));
                        if source == UpdateCheckSource::ProfileMenu {
                            window.push_notification(
                                Notification::warning(crate::i18n::translate(language, error, None))
                                    .title(crate::i18n::message!(language, "updateCheckFailed")),
                                cx,
                            );
                        }
                        UpdateCheck::Failed(error)
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn download_update(&mut self, window: &Window, cx: &mut Context<Self>) {
        use std::sync::{Arc, atomic::Ordering};

        if !matches!(self.update_transfer, updates::Transfer::Idle) {
            return;
        }
        let (UpdateCheck::Available(release), Some(target)) =
            (&self.update_check, self.update_target)
        else {
            return;
        };
        let Some(asset) = release.package(target) else {
            return;
        };
        let tag = release.tag_name.clone();
        let progress = Arc::new(updates::install::Progress::new(asset.size()));
        self.update_feedback = None;
        self.update_transfer = updates::Transfer::Downloading(progress.clone());
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                if !this
                    .update_in(cx, |this, _, cx| {
                        let active =
                            matches!(this.update_transfer, updates::Transfer::Downloading(_));
                        if active {
                            cx.notify();
                        }
                        active
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();

        cx.spawn_in(window, async move |this, cx| {
            let worker = progress.clone();
            let result = cx
                .background_spawn(async move {
                    updates::install::download(&tag, asset, target, &worker)
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.update_transfer = updates::Transfer::Idle;
                if !progress.cancelled.load(Ordering::Relaxed) {
                    match result {
                        Ok(staged) => this.update_transfer = updates::Transfer::Ready(staged),
                        Err(error) => {
                            diagnostics::event(
                                "workspace.updates.download.failed",
                                json!({"error": error.to_string()}),
                            );
                            this.update_feedback = Some("updateDownloadFailed");
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.update_transfer, updates::Transfer::Ready(_)) {
            return;
        }
        if self.has_active_agent_turns() {
            let language = crate::i18n::Language::resolve(self.layout.language);
            let warning = crate::i18n::message!(language, "updateActiveAgents");
            let install = crate::i18n::message!(language, "updateInstall");
            let cancel = crate::i18n::message!(language, "cancel");
            let answer = window.prompt(
                PromptLevel::Warning,
                &warning,
                None,
                &[install.as_str(), cancel.as_str()],
                cx,
            );
            cx.spawn_in(window, async move |this, cx| {
                if answer.await == Ok(0) {
                    let _ = this.update_in(cx, |this, window, cx| this.begin_update(window, cx));
                }
            })
            .detach();
        } else {
            self.begin_update(window, cx);
        }
    }

    fn begin_update(&mut self, window: &Window, cx: &mut Context<Self>) {
        use std::io::Write;

        let updates::Transfer::Ready(_) = self.update_transfer else {
            return;
        };
        let updates::Transfer::Ready(staged) =
            std::mem::replace(&mut self.update_transfer, updates::Transfer::Installing)
        else {
            unreachable!()
        };
        let args = self.update_restart_args.clone();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(async move { staged.start(args) }).await;
            let _ = this.update_in(cx, |this, _, cx| {
                let result = result.and_then(|mut gate| {
                    this.save_layout()?;
                    gate.write_all(&[1])?;
                    this.update_exit_gate = Some(gate);
                    Ok(())
                });
                match result {
                    Ok(()) => cx.quit(),
                    Err(error) => {
                        diagnostics::event(
                            "workspace.updates.handoff.failed",
                            json!({"error": error.to_string()}),
                        );
                        this.update_transfer = updates::Transfer::Idle;
                        this.update_feedback = Some("updateInstallFailed");
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn show_update_result(
        &mut self,
        success: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::{WindowExt, notification::Notification};
        let language = crate::i18n::Language::resolve(self.layout.language);
        let message = crate::i18n::translate(
            language,
            if success {
                "updateInstalled"
            } else {
                "updateInstallFailed"
            },
            None,
        );
        let toast = if success {
            Notification::success(message)
        } else {
            Notification::warning(message)
        };
        window.push_notification(toast, cx);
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
        if self.browser_logins.get(id) == Some(&None) {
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

    fn codex_sign_in_chats(&self, id: &AccountId) -> Vec<(Uuid, Uuid)> {
        self.project_sessions.iter().flat_map(|state| &state.projects)
            .flat_map(|(project, session)| session.chats.iter().filter_map(|(chat, binding)| {
                (&binding.account == id).then_some((*project, *chat))
            })).collect()
    }

    fn start_codex_sign_in(&mut self, id: AccountId, home: PathBuf, window: &Window, cx: &mut Context<Self>) {
        let attempt = CodexSignIn::default();
        let cancelled = attempt.cancelled.clone();
        let task_flag = cancelled.clone();
        self.codex_sign_ins.insert(id.clone(), attempt);
        self.browser_logins.insert(id.clone(), None);
        self.error = None;
        cx.notify();
        let (browser, url) = std::sync::mpsc::channel::<String>();
        let browser_id = id.clone();
        let browser_attempt = cancelled.clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                match url.try_recv() {
                    Ok(url) => {
                        let _ = this.update_in(cx, |this, _, cx| {
                            if let Some(attempt) = this.codex_sign_ins.get_mut(&browser_id)
                                .filter(|attempt| Arc::ptr_eq(&attempt.cancelled, &browser_attempt))
                                && !attempt.cancelled.load(Ordering::Acquire)
                            {
                                cx.open_url(&url);
                                attempt.browser_url = Some(url);
                                cx.notify();
                            }
                        });
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                    }
                }
            }
        }).detach();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(async move {
                provider::codex::sign_in::authenticate(&home, &task_flag, browser)
            }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(attempt) = this.codex_sign_ins.get_mut(&id)
                    .filter(|attempt| Arc::ptr_eq(&attempt.cancelled, &cancelled)) else { return };
                attempt.browser_url = None;
                if cancelled.load(Ordering::Acquire) {
                    this.codex_sign_ins.remove(&id);
                    this.browser_logins.remove(&id);
                } else {
                    match result {
                        Ok(replacement) => {
                            let needs_confirmation = replacement.needs_confirmation();
                            attempt.replacement = Some(replacement);
                            if !needs_confirmation {
                                this.confirm_codex_sign_in(id.clone(), window, cx);
                            }
                        }
                        Err(error) => {
                            this.codex_sign_ins.remove(&id);
                            this.browser_logins.insert(id, Some(false));
                            this.set_io_error(error);
                        }
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    pub(crate) fn cancel_codex_sign_in(&mut self, id: &AccountId, cx: &mut Context<Self>) {
        let Some(attempt) = self.codex_sign_ins.get(id).filter(|attempt| !attempt.publishing) else { return };
        attempt.cancelled.store(true, Ordering::Release);
        if attempt.replacement.is_some() {
            self.codex_sign_ins.remove(id);
            self.browser_logins.remove(id);
        }
        cx.notify();
    }

    pub(crate) fn confirm_codex_sign_in(&mut self, id: AccountId, window: &Window, cx: &mut Context<Self>) {
        let Some(attempt) = self.codex_sign_ins.get_mut(&id) else { return };
        let Some(replacement) = attempt.replacement.take() else { return };
        attempt.publishing = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let mut restart = Vec::new();
            let result = loop {
                let Ok(chats) = this.update_in(cx, |this, _, _| {
                    if this.usage_poll_running || this.usage_schedule_running.contains(&id)
                        || this.profile_checks.get(&id).is_some_and(Option::is_none)
                    {
                        return None;
                    }
                    let chats = this.codex_sign_in_chats(&id);
                    if chats.iter().any(|(_, chat)| match this.project_agents.get(chat) {
                        Some(AgentState::Starting { .. }) => true,
                        Some(AgentState::Ready { live, .. }) => live.turn_status() == live::TurnStatus::Working,
                        _ => false,
                    }) {
                        return None;
                    }
                    Some(chats.into_iter().find(|(_, chat)| matches!(this.project_agents.get(chat), Some(AgentState::Ready { .. }))))
                }) else { return };
                let Some(chat) = chats else {
                    cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
                    continue;
                };
                let Some((project, chat)) = chat else {
                    break cx.background_spawn(async move { replacement.publish() }).await;
                };
                let Ok(Some(AgentState::Ready { mut live, terminal, turn_status, conversation_title, _subscription })) =
                    this.update_in(cx, |this, _, cx| {
                        let state = this.project_agents.remove(&chat);
                        cx.notify();
                        state
                    })
                else { continue };
                let (stopped, live) = cx.background_spawn(async move {
                    let result = live.stop_for_sign_in();
                    match result {
                        Ok(true) => (Ok(true), None),
                        result => (result, Some(live)),
                    }
                }).await;
                if let Some(live) = live {
                    let _ = this.update_in(cx, |this, _, cx| {
                        if this.tabs.contains(&Tab::ProjectChat { project, chat }) {
                            this.project_agents.insert(chat, AgentState::Ready { live, terminal, turn_status, conversation_title, _subscription });
                            cx.notify();
                        } else {
                            cx.background_spawn(async move { drop(live) }).detach();
                        }
                    });
                }
                match stopped {
                    Ok(true) => restart.push((project, chat)),
                    Ok(false) => cx.background_executor().timer(std::time::Duration::from_millis(250)).await,
                    Err(error) => break Err(error),
                }
            };
            let _ = this.update_in(cx, |this, window, cx| {
                diagnostics::event("workspace.login.finished", json!({
                    "profile": id,
                    "ok": result.is_ok(),
                    "error_kind": result.as_ref().err().map(|error| format!("{:?}", error.kind())),
                }));
                this.codex_sign_ins.remove(&id);
                this.browser_logins.insert(id.clone(), Some(result.is_ok()));
                match result {
                    Ok(()) => {
                        this.usage.remove(&id);
                        this.profile_checks.remove(&id);
                        this.usage_manual = Some(UsageRefresh::All);
                        this.usage_refreshing = true;
                    }
                    Err(error) => this.set_io_error(error),
                }
                for (project, chat) in restart {
                    this.stop_project_chat(chat, cx);
                    if this.tabs.contains(&Tab::ProjectChat { project, chat }) {
                        this.start_project_chat(project, chat, window, cx);
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    pub(crate) fn hide_project_chat(&mut self, project: Uuid, chat: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_project_chat(project, chat, false, window, cx);
    }

    pub(crate) fn confirm_remove_project_chat(&mut self, project: Uuid, chat: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let title = crate::i18n::message!(language, "delete");
        let detail = crate::i18n::message!(language, "removeProjectChatDetail");
        let cancel = crate::i18n::message!(language, "cancel");
        let answer = window.prompt(PromptLevel::Warning, &title, Some(&detail), &[title.as_str(), cancel.as_str()], cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.dismiss_project_chat(project, chat, true, window, cx);
                });
            }
        }).detach();
    }

    fn dismiss_project_chat(&mut self, project: Uuid, chat: Uuid, remove: bool, window: &mut Window, cx: &mut Context<Self>) {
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
                    let ids: Vec<_> = session.chats.iter()
                        .filter_map(|(id, chat)| (chat.enabled && &chat.account == account).then_some(*id))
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
        match crate::platform::data_dir().and_then(|data| next.save(&data)) {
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

    pub(crate) fn save_project_defaults(&mut self, window: &Window, cx: &mut Context<Self>) {
        let [base, root, prefix] = self.default_inputs.each_ref().map(|input| {
            let text = input.read(cx).value().trim().to_owned();
            (!text.is_empty()).then_some(text)
        });
        let root = root.map(PathBuf::from);
        if root.as_ref().is_some_and(|path| !path.is_absolute()) {
            self.error = Some(UiError::message("absoluteWorktreeFolder"));
            cx.notify();
            return;
        }
        self.error = None;
        self.layout.project_defaults.base = base;
        self.layout.project_defaults.worktree_root = root;
        self.layout.project_defaults.branch_prefix = prefix;
        self.worktree_review = None;
        self.persist(cx);
        self.schedule_workspace_scans(cx);
        for project in self.projects.clone() {
            if self.expanded_projects.contains(&project.id) {
                self.refresh_project(project, window, cx);
            }
        }
    }

    pub(crate) fn edit_project_preferences(
        &mut self,
        project: &crate::projects::Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        self.editing_project = Some(project.id);
        let prefs = &project.preferences;
        self.hide_external_worktrees = prefs.hide_external;
        self.project_scan = prefs.scan_workspaces;
        self.project_agent.clone_from(&prefs.default_agent);
        let root = prefs
            .worktree_root
            .as_ref()
            .map(|path| path.to_string_lossy());
        let values = [
            project.name.as_str(),
            prefs.base.as_deref().unwrap_or_default(),
            root.as_deref().unwrap_or_default(),
            prefs.branch_prefix.as_deref().unwrap_or_default(),
        ];
        for (input, value) in self.project_preferences_inputs.iter().zip(values) {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        cx.notify();
    }

    pub(crate) fn save_project_preferences(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(id) = self.editing_project.filter(|_| !self.saving_project) else {
            return;
        };
        let [name, base, root, prefix] = self
            .project_preferences_inputs
            .each_ref()
            .map(|input| input.read(cx).value().trim().to_owned());
        let preferences = crate::projects::ProjectPreferences {
            hide_external: self.hide_external_worktrees,
            scan_workspaces: self.project_scan,
            default_agent: self.project_agent.clone(),
            base: (!base.is_empty()).then_some(base),
            worktree_root: (!root.is_empty()).then(|| PathBuf::from(root)),
            branch_prefix: (!prefix.is_empty()).then_some(prefix),
        };
        self.saving_project = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    crate::projects::update_preferences(id, name, preferences)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving_project = false;
                diagnostics::event(
                    "projects.preferences.save",
                    json!({"project": id, "ok": result.is_ok()}),
                );
                match result {
                    Ok(projects) => {
                        this.projects = projects;
                        this.schedule_workspace_scans(cx);
                        this.editing_project = None;
                        this.error = None;
                        if let Some(project) = this
                            .projects
                            .iter()
                            .find(|project| project.id == id)
                            .cloned()
                        {
                            this.refresh_project(project, window, cx);
                        }
                    }
                    Err(error) => this.set_io_error(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn create_worktree(
        &mut self,
        project: crate::projects::Project,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let project = project.with_defaults(&self.layout.project_defaults);
        if self.worktree_creating {
            return;
        }
        let branch = self.worktree_branch.read(cx).value().trim().to_owned();
        let name = self.worktree_name.read(cx).value().trim().to_owned();
        let base = self.worktree_base.read(cx).value().trim().to_owned();
        let base = (!self.use_existing_branch).then_some(base);
        if branch.is_empty() || base.as_ref().is_some_and(String::is_empty) {
            self.error =
                Some(UiError::message("missingWorktreeBranch"));
            cx.notify();
            return;
        }
        self.worktree_creating = true;
        self.error = None;
        cx.notify();
        let id = project.id;
        let reviewed = self.worktree_review.take().filter(|review| {
            review.project == id
                && review.branch == branch
                && review.base == base
                && review.requested_name.as_deref().unwrap_or_default() == name
        });
        let Some(reviewed) = reviewed else {
            cx.spawn_in(window, async move |this, cx| {
                let result = cx
                    .background_spawn(async move {
                        let data = crate::platform::data_dir()?;
                        project.preview_creation(&data, &branch, base.as_deref(), Some(&name))
                    })
                    .await;
                let _ = this.update_in(cx, |this, _, cx| {
                    this.worktree_creating = false;
                    if this.worktree_form == Some(id) {
                        match result {
                            Ok(review) => this.worktree_review = Some(review),
                            Err(error) => this.set_io_error(error),
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        };
        let created_branch = format!("refs/heads/{branch}");
        cx.spawn_in(window, async move |this, cx| {
            let creation_project = project.clone();
            let result = cx
                .background_spawn(async move {
                    creation_project
                        .create_reviewed_checkout(&crate::platform::data_dir()?, reviewed)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.worktree_creating = false;
                diagnostics::event(
                    "projects.worktree.create",
                    json!({"project": id, "ok": result.is_ok()}),
                );
                match result {
                    Ok(checkouts) => {
                        let created = checkouts
                            .iter()
                            .find(|row| row.branch.as_deref() == Some(created_branch.as_str()))
                            .map(|row| row.path.clone());
                        this.project_refreshes.remove(&id);
                        this.project_checkouts.insert(id, Ok(checkouts));
                        this.schedule_workspace_scans(cx);
                        this.worktree_form = None;
                        this.worktree_branch
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        if let Some(path) = created {
                            this.open_checkout_terminal(project.clone(), path, window, cx);
                        }
                    }
                    Err(error) => this.set_io_error(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn import_project_checkout(
        &mut self,
        id: Uuid,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(crate::i18n::message!(crate::i18n::Language::resolve(self.layout.language), "selectExistingWorktree").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let path = match picker.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) | Err(_) => None,
                Ok(Err(error)) => {
                    let _ = this.update_in(cx, |this, _, cx| {
                        this.error = Some(UiError::with_arg(
                            "folderPickerFailed",
                            "detail",
                            error.to_string(),
                        ));
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(path) = path else { return };
            let result = cx
                .background_spawn(async move {
                    crate::projects::import_checkout_in(&crate::platform::data_dir()?, id, &path)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                diagnostics::event(
                    "projects.worktree.import",
                    json!({"project": id, "ok": result.is_ok()}),
                );
                match result {
                    Ok(projects) => {
                        this.projects = projects;
                        this.schedule_workspace_scans(cx);
                        this.error = None;
                        if let Some(project) = this
                            .projects
                            .iter()
                            .find(|project| project.id == id)
                            .cloned()
                        {
                            this.refresh_project(project, window, cx);
                        }
                    }
                    Err(error) => this.set_io_error(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_project(
        &mut self,
        project: crate::projects::Project,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let project = project.with_defaults(&self.layout.project_defaults);
        let id = project.id;
        let request = Uuid::new_v4();
        self.project_refreshes.insert(id, request);
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let archived =
                        crate::platform::data_dir().and_then(|data| project.recovery_list(&data));
                    (
                        crate::platform::data_dir()
                            .and_then(|data| project.visible_checkouts(&data)),
                        archived,
                        crate::platform::data_dir().and_then(|data| project.managed_checkouts(&data)),
                    )
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.project_refreshes.get(&id) != Some(&request) {
                    return;
                }
                this.project_refreshes.remove(&id);
                match result.2 {
                    Ok(worktrees) => { this.project_worktrees.insert(id, worktrees); }
                    Err(error) => {
                        this.project_worktrees.remove(&id);
                        diagnostics::event("projects.worktree_catalog_failed", json!({"project": id, "error": error.to_string()}));
                    }
                }
                match result.0 {
                    Ok(rows) => {
                        this.project_checkouts.insert(id, Ok(rows));
                    }
                    Err(error) => {
                        let message = error.to_string();
                        if this.selected_project == Some(id) {
                            this.error = Some(error.into());
                        }
                        this.project_checkouts.insert(id, Err(message));
                    }
                }
                if this.selected_project == Some(id) {
                    match result.1 {
                        Ok(rows) => this.archived_checkouts = rows,
                        Err(error) => this.set_io_error(error),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn preview_archive(
        &mut self,
        project: crate::projects::Project,
        path: PathBuf,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.archive_confirmation = None;
        let id = project.id;
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    project.archive_preview(&crate::platform::data_dir()?, &path)
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.selected_project == Some(id) {
                    match result {
                        Ok(preview) => {
                            this.error = None;
                            this.archive_confirmation = Some((id, preview));
                        }
                        Err(error) => this.set_io_error(error),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn review_archive_batch(
        &mut self,
        project: crate::projects::Project,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let project = project.with_defaults(&self.layout.project_defaults);
        if self.archive_busy {
            return;
        }
        self.select_project(project.clone(), window, cx);
        self.archive_batch = Some((project.id, Vec::new()));
        self.archive_busy = true;
        let id = project.id;
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    project.archive_candidates(&crate::platform::data_dir()?)
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.archive_busy = false;
                if this
                    .archive_batch
                    .as_ref()
                    .is_some_and(|(current, _)| *current == id)
                {
                    match result {
                        Ok(rows) => this.archive_batch = Some((id, rows)),
                        Err(error) => this.set_io_error(error),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn confirm_archive_batch(
        &mut self,
        project: crate::projects::Project,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        use crate::projects::ArchiveStatus;
        if self.archive_busy {
            return;
        }
        let Some((id, rows)) = self.archive_batch.as_mut().filter(|(id, rows)| {
            *id == project.id
                && rows
                    .iter()
                    .any(|row| matches!(row.status, ArchiveStatus::Ready(_)))
        }) else {
            return;
        };
        let id = *id;
        let mut rows = std::mem::take(rows);
        self.archive_busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let target = project.clone();
            let result = cx
                .background_spawn(async move {
                    let data = crate::platform::data_dir()?;
                    target.archive_batch(&data, &mut rows);
                    Ok::<_, io::Error>(rows)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.archive_busy = false;
                this.schedule_workspace_scans(cx);
                match result {
                    Ok(rows) => {
                        if this.layout.selected_checkout.as_ref().is_some_and(|path| {
                            rows.iter().any(|row| {
                                matches!(row.status, ArchiveStatus::Archived)
                                    && (row.path == *path
                                        || path.to_str().is_some_and(|path| {
                                            live::same_recorded_path(path, &row.path)
                                        }))
                            })
                        }) {
                            this.layout.selected_checkout = None;
                            this.git_preview = None;
                            this.persist(cx);
                        }
                        let archived = rows
                            .iter()
                            .filter(|row| matches!(row.status, ArchiveStatus::Archived))
                            .count();
                        diagnostics::event(
                            "projects.archive.batch",
                            json!({"project": id, "archived": archived, "total": rows.len()}),
                        );
                        if this
                            .archive_batch
                            .as_ref()
                            .is_some_and(|(current, _)| *current == id)
                        {
                            this.archive_batch = Some((id, rows));
                        }
                    }
                    Err(error) => this.set_io_error(error),
                }
                this.refresh_project(project, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn apply_archive(
        &mut self,
        project: crate::projects::Project,
        restore: Option<crate::projects::ManagedCheckout>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.archive_busy {
            return;
        }
        if restore.is_none()
            && (!self.terminals.is_empty()
                || self.project_agents.values().any(|agent| {
                    matches!(
                        agent,
                        AgentState::Starting { .. } | AgentState::Ready { .. }
                    )
                }))
        {
            self.error = Some(UiError::message("archiveRequiresClosedSessions"));
            cx.notify();
            return;
        }
        let preview = self
            .archive_confirmation
            .clone()
            .filter(|(id, _)| *id == project.id)
            .map(|(_, preview)| preview);
        if restore.is_none() && preview.is_none() {
            return;
        }
        self.archive_busy = true;
        self.error = None;
        cx.notify();
        let selected_path = self.layout.selected_checkout.clone();
        cx.spawn_in(window, async move |this, cx| {
            let target = project.clone();
            let restoring = restore.is_some();
            let archived_path = preview
                .as_ref()
                .filter(|_| restore.is_none())
                .map(|row| row.path.clone());
            let result = cx
                .background_spawn(async move {
                    let data = crate::platform::data_dir()?;
                    let selected_was_archived = selected_path
                        .as_ref()
                        .zip(archived_path.as_ref())
                        .is_some_and(|(selected, archived)| {
                            selected == archived
                                || selected.canonicalize().ok().as_ref() == Some(archived)
                        });
                    if let Some(restore) = &restore {
                        target.restore_checkout(&data, restore)?;
                    } else if let Some(preview) = preview {
                        target.archive_checkout(&data, &preview)?;
                    }
                    Ok::<_, io::Error>(selected_path.filter(|_| selected_was_archived))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.archive_busy = false;
                this.schedule_workspace_scans(cx);
                diagnostics::event(
                    "projects.archive.finished",
                    json!({"project": project.id, "restore": restoring, "ok": result.is_ok()}),
                );
                if result.is_ok() && !restoring {
                    this.archive_confirmation = None;
                }
                match result {
                    Err(error) => this.set_io_error(error),
                    Ok(Some(path))
                        if this.selected_project == Some(project.id)
                            && this.layout.selected_checkout.as_ref() == Some(&path) =>
                    {
                        this.git_preview = None;
                        this.layout.selected_checkout = None;
                        this.persist(cx);
                    }
                    Ok(_) => {}
                }
                this.refresh_project(project, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn remove_archived_branch(
        &mut self,
        project: crate::projects::Project,
        workspace: Uuid,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let project = project.with_defaults(&self.layout.project_defaults);
        if self.archive_busy {
            return;
        }
        let key = (project.id, workspace);
        let reviewed = self.branch_removal.take() == Some(key);
        self.archive_busy = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let target = project.clone();
            let result = cx.background_spawn(async move {
                target.remove_archived_branch(&crate::platform::data_dir()?, workspace, reviewed)
            }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.archive_busy = false;
                diagnostics::event("projects.archive.branch", json!({
                    "project": project.id, "workspace": workspace, "reviewed": reviewed, "ok": result.is_ok(),
                }));
                match result {
                    Ok(()) if reviewed => this.refresh_project(project, window, cx),
                    Ok(()) if this.selected_project == Some(key.0) && this.show_archived => this.branch_removal = Some(key),
                    Ok(()) => {}
                    Err(error) => this.set_io_error(error),
                }
                cx.notify();
            });
        }).detach();
    }

    pub(crate) fn inspect_checkout(
        &mut self,
        project: crate::projects::Project,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.git_panel_open = true;
        if self
            .git_preview
            .as_ref()
            .is_none_or(|(_, _, previous, _)| *previous != path)
        {
            self.git_diff_file = None;
            self.git_commit_message
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.layout.selected_checkout = Some(path.clone());
        self.persist(cx);
        self.refresh_git_preview(project, path, None, window, cx);
    }

    pub(crate) fn change_git_index(
        &mut self,
        action: crate::git::ChangeAction,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.git_mutating {
            return;
        }
        if let Some((_, project, path, Some(Ok(_)))) = &self.git_preview {
            self.refresh_git_preview(project.clone(), path.clone(), Some(action), window, cx);
        }
    }

    pub(crate) fn reload_git_preview(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.git_mutating
            && let Some((_, project, path, _)) = &self.git_preview
        {
            self.refresh_git_preview(project.clone(), path.clone(), None, window, cx);
        }
    }

    pub(crate) fn filter_git_diff(
        &mut self,
        file: Option<PathBuf>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.git_mutating {
            self.git_diff_file = file;
            self.reload_git_preview(window, cx);
        }
    }

    fn refresh_git_preview(
        &mut self,
        project: crate::projects::Project,
        path: PathBuf,
        action: Option<crate::git::ChangeAction>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let request = Uuid::new_v4();
        let mutating = action.is_some();
        let committing = matches!(action, Some(crate::git::ChangeAction::Commit(_)));
        let file = self.git_diff_file.clone();
        let reviewed = self
            .git_preview
            .take()
            .and_then(|(_, _, _, result)| result?.ok());
        self.git_mutating |= mutating;
        self.git_preview = Some((request, project.clone(), path.clone(), None));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if let Some(action) = action {
                        let expected =
                            reviewed.ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Other, "refreshGitPanel"))?;
                        project.apply_reviewed_change(
                            &crate::platform::data_dir()?,
                            &path,
                            file.as_deref(),
                            &expected,
                            action,
                        )?;
                    }
                    crate::git::changes(&project.resolve_checkout(&path)?, file.as_deref())
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if mutating {
                    this.git_mutating = false;
                    diagnostics::event("projects.git.index", json!({"ok": result.is_ok()}));
                }
                if let Some((id, _, _, preview)) = &mut this.git_preview
                    && *id == request
                {
                    diagnostics::event("projects.git.preview", json!({"ok": result.is_ok()}));
                    if committing && result.is_ok() {
                        this.git_commit_message
                            .update(cx, |input, cx| input.set_value("", window, cx));
                    }
                    *preview = Some(result.map_err(crate::i18n::UiError::from));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn open_checkout_terminal(
        &mut self,
        project: crate::projects::Project,
        path: PathBuf,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.launch_checkout_terminal(project, path, true, window, cx);
    }

    fn launch_checkout_terminal(
        &mut self,
        project: crate::projects::Project,
        path: PathBuf,
        reuse: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let previous_project = self.selected_project;
        let project_id = project.id;
        let checkout = path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let data = crate::platform::data_dir()?;
                    let guard = project.session_guard(&data)?;
                    let path = project.resolve_checkout(&path)?;
                    let worktree = project.managed_checkout_at(&data, &path)?.map(|record| record.id);
                    Ok::<_, io::Error>((path, guard, worktree))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.projects.iter().any(|project| project.id == project_id) {
                    return;
                }
                match result {
                    Ok((path, guard, worktree)) if !this.archive_busy => {
                        let take_focus = this.selected_project == previous_project
                            || this.selected_project == Some(project_id);
                        if reuse
                            && let Some((&id, _)) = this.terminal_checkout_guards.iter().find(
                                |(_, terminal)| terminal.project == project_id && terminal.directory == path && terminal._guard.is_some(),
                            )
                        {
                            if take_focus {
                                this.activate(Tab::Terminal(id), window, cx);
                            }
                            return;
                        }
                        let id = Uuid::new_v4();
                        this.error = None;
                        this.install_checkout_terminal(id, project_id, checkout.clone(), Ok((path, guard)), cx);
                        this.edit_project_sessions(|state| {
                            state.projects.entry(project_id).or_default().record_terminal(id, worktree, Some(checkout));
                        });
                        if take_focus {
                            this.activate(Tab::Terminal(id), window, cx);
                        }
                    }
                    Ok(_) => {}
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn install_checkout_terminal(
        &mut self,
        id: Uuid,
        project: Uuid,
        checkout: PathBuf,
        result: io::Result<(PathBuf, crate::projects::ActivityGuard)>,
        cx: &mut Context<Self>,
    ) {
        let (key, command) = self.shell_command();
        let folder = checkout.file_name().unwrap_or(checkout.as_os_str()).to_string_lossy().into_owned();
        let title = TerminalTitle::Shell { key, folder: Some(folder) };
        let (directory, guard) = match result {
            Ok((path, guard)) => {
                let command = command.cwd(crate::platform::terminal_directory(&path));
                self.add_terminal(id, title, command, cx);
                (path, Some(guard))
            }
            Err(error) => {
                self.tabs.push(Tab::Terminal(id));
                self.terminals.push((id, title, Err(error.into())));
                (checkout.clone(), None)
            }
        };
        self.terminal_checkout_guards.insert(id, CheckoutTerminal {
            project,
            checkout,
            directory,
            _guard: guard,
        });
    }

    fn restore_project_tabs(&mut self, window: &Window, cx: &mut Context<Self>) {
        use crate::project_sessions::ProjectTabContent;

        if self.layout.start_without_unpinned_tabs {
            return;
        }
        let Some(state) = &self.project_sessions else {
            return;
        };
        let terminals = &self.terminals;
        let descriptors: Vec<_> = self.projects.iter().flat_map(|project| {
            state.projects.get(&project.id).into_iter().flat_map(move |session| {
                session.tabs.iter().filter(move |tab| !terminals.iter().any(|(id, _, _)| *id == tab.id)).cloned().map(move |tab| (project.clone(), tab))
            })
        }).collect();

        if descriptors.is_empty() {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let results = cx.background_spawn(async move {
                descriptors.into_iter().map(|(project, tab)| {
                    let terminal = match &tab.content {
                        ProjectTabContent::Terminal { worktree, checkout } => {
                            let mut checkout = checkout.clone().unwrap_or_else(|| project.primary_checkout.clone());
                            let result = (|| {
                                let data = crate::platform::data_dir()?;
                                let guard = project.session_guard(&data)?;
                                if let Some(id) = worktree {
                                    checkout = project.managed_checkout(&data, *id)?.path;
                                }
                                let path = project.resolve_checkout(project.current_checkout(&checkout))?;
                                Ok((path, guard))
                            })();
                            Some((checkout, result))
                        }
                        ProjectTabContent::Chat { .. } => None,
                    };
                    (project.id, tab, terminal)
                }).collect::<Vec<_>>()
            }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let existing_tabs = this.tabs.len();
                let has_active_selection = this.active_project_tabs.contains_key(&this.selected_project);
                for (project, descriptor, terminal) in results {
                    let Some(session) = this.project_sessions.as_ref().and_then(|state| state.projects.get(&project)) else {
                        continue;
                    };
                    if !this.projects.iter().any(|entry| entry.id == project)
                        || !session.tabs.iter().any(|tab| tab.id == descriptor.id)
                    {
                        continue;
                    }
                    let selected = session.active_tab == Some(descriptor.id) || session.active_tab.is_none();
                    let tab = match descriptor.content {
                        ProjectTabContent::Chat { chat } if this.project_chat_account(project, chat).is_some() => {
                            let tab = Tab::ProjectChat { project, chat };
                            if !this.tabs.contains(&tab) {
                                this.tabs.push(tab.clone());
                            }
                            tab
                        }
                        ProjectTabContent::Chat { .. } => continue,
                        ProjectTabContent::Terminal { .. } => {
                            let Some((checkout, result)) = terminal else { continue };
                            this.install_checkout_terminal(descriptor.id, project, checkout, result, cx);
                            Tab::Terminal(descriptor.id)
                        }
                    };
                    if selected {
                        this.active_project_tabs.entry(Some(project)).or_insert(tab);
                    }
                }
                this.tabs.rotate_left(existing_tabs);
                if !has_active_selection && this.settings_page.is_none() {
                    let remembered = this.active_project_tabs.get(&this.selected_project);
                    let tab = this.visible_tabs()
                        .find(|tab| Some(*tab) == remembered)
                        .or_else(|| this.visible_tabs().next())
                        .cloned();
                    if let Some(tab) = tab {
                        this.activate(tab, window, cx);
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    pub(crate) fn open_checkout_externally(
        &mut self,
        project: crate::projects::Project,
        path: PathBuf,
        editor: Option<crate::accounts::EditorApp>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let choose_editor = editor.is_some();
        cx.spawn_in(window, async move |this, cx| {
            let project_id = project.id;
            let result = cx
                .background_spawn(async move {
                    let path = project.resolve_checkout(&path)?;
                    if let Some(editor) = editor {
                        launch_editor(&editor, &path, &path)?;
                        Ok(None)
                    } else {
                        Ok::<_, io::Error>(Some(path))
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                diagnostics::event(
                    "projects.checkout.open_external",
                    json!({
                        "project": project_id, "editor": choose_editor, "ok": result.is_ok()
                    }),
                );
                match result {
                    Ok(Some(path)) if !choose_editor => cx.reveal_path(&path),
                    Ok(_) => {}
                    Err(error) => this.set_io_error(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn checkout_is_active(&self, path: &std::path::Path) -> bool {
        self.active.as_ref().and_then(|tab| self.tab_checkout(tab)).is_some_and(|(_, checkout)| {
            checkout == path || path.to_str().is_some_and(|path| crate::live::same_recorded_path(path, checkout))
        })
    }

    pub(crate) fn clone_repository(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.clone_in_progress.is_some() {
            return;
        }
        let [source, name] = self
            .clone_inputs
            .each_ref()
            .map(|input| input.read(cx).value().trim().to_owned());
        if source.is_empty() || name.is_empty() {
            self.error = Some(UiError::message("cloneRequiresUrlAndFolder"));
            cx.notify();
            return;
        }
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(crate::i18n::message!(
                crate::i18n::Language::resolve(self.layout.language), "selectCloneParent"
            ).into()),
        });
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.clone_in_progress = Some(cancelled.clone());
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = match picker.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(parent) => Some(
                        cx.background_spawn(async move {
                            let project = crate::projects::clone_project(
                                &source, &parent, &name, &cancelled,
                            )?;
                            Ok::<_, io::Error>((project, crate::projects::list()?))
                        })
                        .await
                        .map_err(crate::i18n::UiError::from),
                    ),
                    None => None,
                },
                Ok(Ok(None)) | Err(_) => None,
                Ok(Err(error)) => Some(Err(UiError::with_arg("folderPickerFailed", "detail", error.to_string()))),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.clone_in_progress = None;
                if let Some(result) = result {
                    diagnostics::event("projects.clone.finished", json!({"ok": result.is_ok()}));
                    match result {
                        Ok((project, projects)) => {
                            this.projects = projects;
                            this.schedule_workspace_scans(cx);
                            this.select_project(project, window, cx);
                        }
                        Err(error) => this.error = Some(error),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn register_project(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.pick_repository(false, window, cx);
    }

    pub(crate) fn pick_repository(
        &mut self,
        create: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(crate::i18n::message!(crate::i18n::Language::resolve(self.layout.language), "selectGitRepository").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = match picker.await {
                Ok(Ok(Some(paths))) => {
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    cx.background_spawn(async move {
                        let project = crate::projects::register(&path)?;
                        let projects = crate::projects::list()?;
                        Ok::<_, io::Error>((project, projects))
                    })
                    .await
                    .map_err(crate::i18n::UiError::from)
                }
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => Err(UiError::with_arg("folderPickerFailed", "detail", error.to_string())),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok((project, projects)) => {
                        this.projects = projects;
                        this.schedule_workspace_scans(cx);
                        this.error = None;
                        if create {
                            this.begin_project_worktree(project, window, cx);
                        } else {
                            let id = project.id;
                            let name = project.name.clone();
                            this.select_project(project, window, cx);
                            if !this.accounts.is_empty() && this.project_sessions.is_some() {
                                this.open_project_accounts_dialog(id, name, window, cx);
                            }
                        }
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn apply_project_visibility(
        &mut self,
        id: Uuid,
        projects: Vec<crate::projects::Project>,
        removed: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let became_visible = projects.iter().any(|project| project.id == id)
            && !self.projects.iter().any(|project| project.id == id);
        self.projects = projects;
        if self.selected_project == Some(id) && !self.projects.iter().any(|project| project.id == id) {
            if let Some(active) = self.active.take() {
                self.active_project_tabs.insert(Some(id), active);
            }
            self.selected_project = None;
            self.layout.selected_checkout = None;
            self.git_preview = None;
            self.edit_project_sessions(|sessions| sessions.selected_project = None);
            self.persist(cx);
        }
        if removed {
            let project_tabs: Vec<_> = self.tabs.iter().filter(|tab| match tab {
                Tab::ProjectChat { project, .. } => *project == id,
                Tab::Terminal(terminal) => self.terminal_checkout_guards.get(terminal)
                    .is_some_and(|terminal| terminal.project == id),
            }).cloned().collect();
            for tab in &project_tabs {
                match tab {
                    Tab::ProjectChat { chat, .. } => self.stop_project_chat(*chat, cx),
                    Tab::Terminal(id) => {
                        self.terminals.retain(|row| row.0 != *id);
                        self.terminal_checkout_guards.remove(id);
                    }
                }
            }
            self.tabs.retain(|tab| !project_tabs.contains(tab));
            self.split_terminals.retain(|split| !project_tabs.contains(&split.owner));
            self.active_project_tabs.remove(&Some(id));
        }
        if became_visible {
            self.restore_project_tabs(window, cx);
        }
        self.schedule_workspace_scans(cx);
    }

    pub(crate) fn select_project(
        &mut self,
        project: crate::projects::Project,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.clone_open = false;
        self.editing_project = None;
        self.worktree_form = None;
        self.worktree_review = None;
        self.show_archived = false;
        self.archive_batch = None;
        self.branch_removal = None;
        self.expanded_projects.insert(project.id);
        if self.selected_project != Some(project.id) {
            if let Some(active) = self.active.take() {
                self.active_project_tabs.insert(self.selected_project, active);
            }
            self.selected_project = Some(project.id);
            self.inspector = None;
            self.inspector_watch = None;
            let remembered = self.active_project_tabs.get(&self.selected_project);
            let active = self
                .visible_tabs()
                .find(|tab| Some(*tab) == remembered)
                .or_else(|| self.visible_tabs().next())
                .cloned();
            self.active = active;
            if let Some(Tab::ProjectChat { project, chat }) = self.active.clone()
                && !self.project_agents.contains_key(&chat)
            {
                self.start_project_chat(project, chat, window, cx);
            }
            let checkout = self.active.as_ref()
                .and_then(|tab| self.tab_checkout(tab))
                .map_or_else(|| project.primary_checkout.clone(), |(_, path)| project.current_checkout(path).to_owned());
            self.layout.selected_checkout = Some(checkout.clone());
            self.git_preview = None;
            if self.git_panel_open {
                self.refresh_git_preview(project.clone(), checkout, None, window, cx);
            }
            self.git_diff_file = None;
            self.terminal_find_target = None;
            self.terminal_match = None;
        }
        self.archive_confirmation = None;
        self.archived_checkouts.clear();
        self.refresh_project(project, window, cx);
        self.persist(cx);
    }

    pub(crate) fn begin_project_worktree(
        &mut self,
        project: crate::projects::Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.worktree_creating {
            return;
        }
        self.select_project(project.clone(), window, cx);
        let resolved = project.clone().with_defaults(&self.layout.project_defaults);
        self.worktree_form = Some(project.id);
        self.worktree_review = None;
        self.worktree_name.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.use_existing_branch = false;
        self.worktree_base.update(cx, |input, cx| {
            input.set_value(
                resolved.preferences.base.as_deref().unwrap_or("HEAD"),
                window,
                cx,
            );
        });
        self.worktree_branch.update(cx, |input, cx| {
            input.set_value(
                resolved
                    .preferences
                    .branch_prefix
                    .as_deref()
                    .unwrap_or_default(),
                window,
                cx,
            );
        });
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
    pub(crate) fn begin_account(
        &mut self,
        provider: ProviderId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        self.adding_provider = Some(provider);
        self.account_name.update(cx, |input, cx| input.set_value("", window, cx));
        self.open_add_account_dialog(window, cx);
        cx.notify();
    }

    pub(crate) fn install_provider_cli(
        &mut self,
        id: ProviderId,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(adapter) = provider::registry().resolve(&id) else {
            return;
        };
        let Some(installer) = adapter.installer() else {
            return;
        };
        if !self.installing_cli.insert(id.clone()) {
            return;
        }
        diagnostics::event("provider.cli.install", json!({"provider": id}));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if adapter.locate().is_err() {
                        installer.run()?;
                    }
                    let cli = adapter.detect().map_err(UiError::Provider)?;
                    if cli.version.is_none() {
                        return Err(UiError::message("cliVersionCheckFailed"));
                    }
                    Ok((cli.path, cli.version))
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                diagnostics::event("provider.cli.install.finished", json!({
                    "provider": id,
                    "ok": result.is_ok(),
                    "error": result.as_ref().err().map(ToString::to_string),
                }));
                this.installing_cli.remove(&id);
                this.error = result.as_ref().err().cloned();
                this.provider_cli.insert(id, result);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_provider_cli(&mut self, window: &Window, cx: &mut Context<Self>) {
        for adapter in provider::registry().adapters() {
            if self.installing_cli.contains(&adapter.id()) {
                continue;
            }
            cx.spawn_in(window, async move |this, cx| {
                let found = cx
                    .background_spawn(async {
                        adapter
                            .detect()
                            .map(|cli| (cli.path, cli.version))
                            .map_err(UiError::Provider)
                    })
                    .await;
                let _ = this.update_in(cx, |this, _, cx| {
                    let id = adapter.id();
                    if !this.installing_cli.contains(&id) && this.provider_cli.get(&id) != Some(&found) {
                        this.provider_cli.insert(id, found);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    pub(crate) fn clear_account_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding_provider = None;
        self.account_name
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    pub(crate) fn edit(&mut self, id: AccountId, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.edit", json!({"profile": id}));
        let Some(name) = self.agent(&id).map(|account| account.name.clone()) else {
            return;
        };
        self.settings_page = Some(crate::settings::SettingsPage::Providers);
        self.set_expanded_provider_account(Some(id.clone()), window, cx);
        self.settings_search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.adding_provider = None;
        self.rename_account_name.update(cx, |input, cx| {
            input.set_value(name, window, cx);
            input.focus_handle(cx).focus(window, cx);
        });
    }

    pub(crate) fn delete_provider_account(&mut self, id: AccountId, window: &Window, cx: &mut Context<Self>) {
        use gpui_kit::component::WindowExt;
        if self.deleting_provider_account.is_some() || self.codex_sign_ins.contains_key(&id) {
            return;
        }
        let Some(account) = self.agent(&id).cloned() else { return };
        let chats: Vec<_> = self.project_sessions.iter().flat_map(|state| &state.projects)
            .flat_map(|(project, session)| session.chats.iter().filter_map(|(chat, binding)| {
                (binding.account == id).then_some((*project, *chat))
            })).collect();
        self.deleting_provider_account = Some(id.clone());
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let live = loop {
                let Ok(ready) = this.update_in(cx, |this, _, _| {
                    if this.usage_poll_running
                        || chats.iter().any(|(_, chat)| matches!(this.project_agents.get(chat), Some(AgentState::Starting { .. })))
                        || this.browser_logins.get(&id) == Some(&None)
                        || this.profile_checks.get(&id).is_some_and(Option::is_none)
                        || this.usage_schedule_running.contains(&id)
                    {
                        return None;
                    }
                    let mut sessions = Vec::new();
                    for (_, chat) in &chats {
                        if let Some(AgentState::Ready { live, .. }) = this.project_agents.remove(chat) {
                            sessions.push(live);
                        }
                    }
                    Some(sessions)
                }) else { return };
                if let Some(live) = ready {
                    break live;
                }
                cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
            };
            let result = cx.background_spawn(async move {
                drop(live);
                accounts::delete_account(&account)
            }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.deleting_provider_account = None;
                if let Err(error) = result {
                    this.error = Some(UiError::with_arg("accountDeletionFailed", "detail", error.to_string()));
                    cx.notify();
                    return;
                }
                for (project, chat) in chats {
                    this.close(Tab::ProjectChat { project, chat }, window, cx);
                    this.edit_project_sessions(|state| {
                        if let Some(session) = state.projects.get_mut(&project) {
                            session.chats.remove(&chat);
                        }
                    });
                }
                this.accounts.retain(|account| account.id != id);
                if this.project_sessions.as_ref().is_some_and(|state| {
                    state.projects.values().any(|session| {
                        session.chats.values().any(|binding| binding.fallback_account.as_ref() == Some(&id))
                    })
                }) {
                    this.edit_project_sessions(|state| {
                        for binding in state.projects.values_mut().flat_map(|session| session.chats.values_mut()) {
                            if binding.fallback_account.as_ref() == Some(&id) {
                                binding.fallback_account = None;
                            }
                        }
                    });
                }
                this.layout.automatic_usage_windows.remove(&id);
                this.layout.usage_window_targets.remove(&id);
                this.layout.active_checkouts.remove(&id);
                this.layout.checkout_sessions.retain(|session| session.account != id);
                this.usage_schedule_history.remove(&id);
                this.browser_logins.remove(&id);
                this.profile_checks.remove(&id);
                this.usage.remove(&id);
                this.history_rows.retain(|(account, _)| account != &id);
                if this.expanded_provider_account.as_ref() == Some(&id) {
                    this.set_expanded_provider_account(None, window, cx);
                }
                this.persist(cx);
                if this.error.is_none() {
                    window.close_dialog(cx);
                }
            });
        }).detach();
    }

    pub(crate) fn save_account_name(&mut self, id: &AccountId, window: &mut Window, cx: &mut Context<Self>) {
        if self.expanded_provider_account.as_ref() != Some(id) {
            return;
        }
        let Some(account) = self.accounts.iter_mut().find(|account| &account.id == id) else {
            return;
        };
        let name = self.rename_account_name.read(cx).value();
        diagnostics::event("workspace.save_account", json!({"renaming": true, "profile": id}));
        match accounts::rename_account(account, name.as_str()) {
            Ok(updated) => {
                let name = updated.name.clone();
                *account = updated;
                self.error = None;
                self.rename_account_name.update(cx, |input, cx| input.set_value(name, window, cx));
            }
            Err(error) => self.set_io_error(error),
        }
        cx.notify();
    }

    pub(crate) fn save_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::WindowExt;
        let Some(provider) = self.adding_provider.as_ref() else { return };
        diagnostics::event(
            "workspace.save_account",
            json!({"renaming": false}),
        );
        let name = self.account_name.read(cx).value().to_string();
        let result = accounts::new_account(provider, &name)
        .and_then(|account| Ok((account, accounts::accounts()?)));
        match result {
            Ok((account, list)) => {
                self.accounts = list;
                self.error = None;
                self.clear_account_edit(window, cx);
                window.close_dialog(cx);
                self.set_expanded_provider_account(Some(account.id.clone()), window, cx);
                if provider::registry().supports(&account.provider, Capability::SignIn) {
                    self.login(&account.id, window, cx);
                }
            }
            Err(error) => {
                diagnostics::event(
                    "workspace.account.error",
                    json!({"kind": format!("{:?}", error.kind())}),
                );
                self.set_io_error(error);
            }
        }
        cx.notify();
    }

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
    pub(crate) fn toggle_inspector(
        &mut self,
        id: &AccountId,
        pane: Inspector,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        diagnostics::event(
            "workspace.toggle_inspector",
            json!({"profile": id, "pane": "history"}),
        );
        self.inspector = (self.inspector != Some(pane)).then_some(pane);
        if self.inspector.is_some() {
            self.refresh_details(id, false, window, cx);
            if self.inspector_watch.is_none() {
                self.inspector_watch = Some(Self::watch_inspector(window, cx));
            }
        } else {
            self.inspector_watch = None;
        }
        cx.notify();
    }

    fn watch_inspector(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let mut previous = None;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(850))
                    .await;
                let Ok(selected) = this.update_in(cx, |this, _, _| {
                    let Some(Tab::ProjectChat { project, chat }) = this.active else { return None };
                    if !matches!(this.project_agents.get(&chat), Some(AgentState::Ready { .. })) {
                        return None;
                    }
                    this.project_chat_account(project, chat)
                        .map(|account| (chat, account.id.clone(), account.home.clone(), account.provider.clone()))
                }) else {
                    break;
                };
                let Some((chat, id, home, provider)) = selected else {
                    previous = None;
                    continue;
                };
                let Ok(stamp) = cx
                    .background_spawn(async move {
                        provider::registry()
                            .require(&provider, Capability::Activity)
                            .map_err(io::Error::from)?
                            .activity()
                            .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Unsupported, "activityUnavailable"))?
                            .stamp(&home, chat)
                    })
                    .await
                else {
                    continue;
                };
                let current = (chat, stamp);
                if previous.as_ref() == Some(&current) {
                    continue;
                }
                previous = Some(current);
                let _ = this.update_in(cx, |this, window, cx| {
                    if matches!(this.active, Some(Tab::ProjectChat { chat: active, .. }) if active == chat) {
                        this.refresh_details(&id, false, window, cx);
                    }
                });
            }
        })
    }

    pub(crate) fn refresh_details(
        &mut self,
        id: &AccountId,
        older: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Tab::ProjectChat { chat, .. }) = self.active else {
            return;
        };
        let Some((home, provider)) = self
            .agent(id)
            .map(|account| (account.home.clone(), account.provider.clone()))
        else {
            return;
        };
        let details = self.details.entry(chat).or_default();
        let request = if older {
            let Some(request) = details.timeline.as_ref().and_then(Timeline::older_request) else {
                return;
            };
            Some(request)
        } else {
            None
        };
        details.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let feed = provider::registry()
                        .require(&provider, Capability::Activity)
                        .map_err(io::Error::from)?
                        .activity()
                        .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Unsupported, "activityUnavailable"))?;
                    match request {
                        Some((thread, cursor)) => feed.load_older(&home, chat, &thread, &cursor),
                        None => feed.load(&home, chat),
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                let Some(details) = this.details.get_mut(&chat) else { return };
                details.error = match result {
                    Ok(page) if older => {
                        if let Some(timeline) = &mut details.timeline {
                            timeline.prepend(page);
                        }
                        None
                    }
                    Ok(timeline) => {
                        if let Some(current) = &mut details.timeline {
                            current.refresh(timeline);
                        } else {
                            details.timeline = Some(timeline);
                        }
                        None
                    }
                    Err(error) => Some(error.into()),
                };
                cx.notify();
            });
        }));
    }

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
        let mut matches = state.projects.iter()
            .filter(|(project, _)| self.projects.iter().any(|entry| entry.id == **project))
            .flat_map(|(project, session)| session.chats.iter().filter_map(move |(chat, binding)| {
                (binding.enabled && &binding.account == id && binding.thread.as_deref() == Some(thread))
                    .then_some((*project, *chat))
            }));
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    pub(crate) fn open_history(&mut self, id: AccountId, thread: String, window: &mut Window, cx: &mut Context<Self>) {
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
fn launch_editor(
    editor: &crate::accounts::EditorApp,
    target: &std::path::Path,
    directory: &std::path::Path,
) -> io::Result<()> {
    let mut child = std::process::Command::new(&editor.command)
        .arg(target)
        .current_dir(directory)
        .spawn()
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                UiError::with_arg(
                    "openEditorFailed",
                    "detail",
                    format!("{}: {error}", editor.name),
                ),
            )
        })?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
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
        message!(language, "profileVersionAndStatus",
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
    let login = adapter.support(Capability::SignIn).is_supported()
        .then(|| adapter.login_state(home))
        .transpose()?;
    Ok(ProfileHealth { version, login })
}

use std::{
    env, fs, io,
    io::Write,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::provider::{self, ProviderId};

pub type AccountId = String;

#[derive(Clone, Deserialize, Serialize)]
pub struct Account {
    #[serde(skip)]
    pub id: AccountId,
    pub name: String,
    pub home: PathBuf,
    #[serde(default)]
    pub pinned: bool,
    /// Accounts saved before providers existed belong to Codex.
    #[serde(default)]
    pub provider: ProviderId,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum UsageDisplay {
    #[default]
    Remaining,
    Used,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AgentPermissionMode {
    #[default]
    Ask,
    Yolo,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TerminalLinkClick {
    #[default]
    Menu,
    Open,
    Modifier,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct WorkspaceState {
    pub(crate) account_rotation:
        std::collections::HashMap<ProviderId, crate::account_rotation::Policy>,
    #[serde(deserialize_with = "crate::i18n::deserialize_language_preference")]
    pub(crate) language: Option<crate::i18n::Language>,
    pub(crate) agent_permission_mode: AgentPermissionMode,
    pub(crate) appearance: crate::theme::Appearance,
    #[serde(
        default,
        deserialize_with = "crate::onboarding::deserialize_progress",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) onboarding: Option<crate::onboarding::Progress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) onboarding_motion: Option<bool>,
    pub(crate) app_icon: Option<u8>,
    pub(crate) custom_themes: crate::custom_themes::ThemeLibrary,
    pub(crate) terminal_independent_palette: bool,
    pub(crate) automatic_usage_windows: std::collections::HashMap<AccountId, u64>,
    pub(crate) usage_window_targets: std::collections::HashMap<AccountId, u16>,
    pub(crate) local_profile_name: String,
    pub(crate) local_profile_email: String,
    pub(crate) selected_project: Option<uuid::Uuid>,
    pub(crate) selected_checkout: Option<PathBuf>,
    pub(crate) project_defaults: crate::projects::ProjectPreferences,
    pub(crate) scan_workspaces: bool,
    pub(crate) quit_on_close: bool,
    open_in_apps: Vec<EditorApp>,
    pub(crate) terminal_link_click: TerminalLinkClick,
    pub(crate) terminal_clipboard_writes: bool,
    pub(crate) terminal_snippets: Vec<TerminalSnippet>,
    pub(crate) git_panel_open: Option<bool>,
    #[serde(flatten)]
    legacy_tabs: LegacyTabs,
    pub sidebar_width: Option<f32>,
    pub sidebar_collapsed: bool,
    pub(crate) usage_display: UsageDisplay,
    pub(crate) hide_usage_bar: bool,
    pub(crate) terminal_cmd: bool,
    pub(crate) notify_delegation_success: bool,
    pub(crate) notify_delegation_failure: bool,
    pub(crate) notify_approval_pending: bool,
    pub(crate) ui_zoom_percent: Option<u16>,
    pub(crate) terminal_font_family: Option<String>,
    pub(crate) terminal_regular_weight: Option<u16>,
    pub(crate) terminal_bold_weight: Option<u16>,
    pub(crate) terminal_dim_intensity: Option<u8>,
    pub(crate) terminal_bold_bright_colors: Option<bool>,
    pub(crate) terminal_zoom_percent: Option<u16>,
    // Read the old absolute size until the user changes terminal zoom.
    pub(crate) terminal_font_size: Option<u16>,
    pub(crate) start_without_unpinned_tabs: bool,
}

/// Persisted account-based navigation for older installations.
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct LegacyTabs {
    checkout_sessions: Vec<CheckoutSession>,
    active_checkouts: std::collections::HashMap<AccountId, uuid::Uuid>,
    active: Option<AccountId>,
    tabs: Vec<AccountId>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct TerminalSnippet {
    pub(crate) id: uuid::Uuid,
    pub(crate) label: String,
    pub(crate) text: String,
    pub(crate) project: Option<uuid::Uuid>,
}

#[derive(Clone, Deserialize, Serialize)]
struct EditorApp {
    pub(crate) name: String,
    pub(crate) command: PathBuf,
}

#[derive(Clone, Deserialize, Serialize)]
struct CheckoutSession {
    pub(crate) id: uuid::Uuid,
    pub(crate) project: uuid::Uuid,
    pub(crate) account: AccountId,
    /// Provider of the account that owns this binding.
    #[serde(default)]
    pub(crate) provider: ProviderId,
    pub(crate) path: PathBuf,
}

pub fn root() -> io::Result<PathBuf> {
    Ok(crate::platform::data_dir()?.join("accounts"))
}

pub fn load_workspace(accounts: &[Account]) -> io::Result<WorkspaceState> {
    load_workspace_from(&root()?, accounts)
}

pub(crate) fn saved_rotation(
    provider: &ProviderId,
) -> io::Result<Option<crate::account_rotation::Policy>> {
    Ok(read_workspace_state(&root()?)?
        .account_rotation
        .remove(provider))
}

pub(crate) fn saved_language() -> Option<crate::i18n::Language> {
    read_workspace_state(&root().ok()?).ok()?.language
}

fn read_workspace_state(root: &Path) -> io::Result<WorkspaceState> {
    match fs::read(root.join("workspace.json")) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(WorkspaceState {
            agent_permission_mode: AgentPermissionMode::Yolo,
            ..WorkspaceState::default()
        }),
        Err(error) => Err(error),
    }
}

pub(crate) fn load_workspace_from(root: &Path, accounts: &[Account]) -> io::Result<WorkspaceState> {
    let mut state = read_workspace_state(root)?;
    state.custom_themes.migrate_selection();
    if state.appearance == crate::theme::Appearance::HighContrast {
        state.appearance = crate::theme::Appearance::Dark;
    }
    let exists = |id: &AccountId| accounts.iter().any(|account| &account.id == id);
    let mut seen = std::collections::HashSet::new();
    state
        .legacy_tabs
        .tabs
        .retain(|id| exists(id) && seen.insert(id.clone()));
    state.legacy_tabs.tabs.extend(
        accounts
            .iter()
            .filter(|account| account.pinned && seen.insert(account.id.clone()))
            .map(|account| account.id.clone()),
    );
    state.legacy_tabs.active = state
        .legacy_tabs
        .active
        .filter(|id| state.legacy_tabs.tabs.contains(id));
    state.automatic_usage_windows.retain(|id, _| exists(id));
    state.usage_window_targets.retain(|id, _| exists(id));
    state
        .legacy_tabs
        .active_checkouts
        .retain(|id, _| exists(id));
    state
        .legacy_tabs
        .checkout_sessions
        .retain(|session| exists(&session.account));
    Ok(state)
}

impl WorkspaceState {
    pub(crate) fn remove_legacy_checkouts(&mut self, account: &AccountId) {
        self.legacy_tabs.active_checkouts.remove(account);
        self.legacy_tabs
            .checkout_sessions
            .retain(|session| &session.account != account);
    }
}

pub fn save_workspace(state: &WorkspaceState) -> io::Result<()> {
    save_workspace_to(&root()?, state)
}

fn save_workspace_to(root: &Path, state: &WorkspaceState) -> io::Result<()> {
    crate::platform::create_data_dir(root)?;
    write_json_atomic(&root.join("workspace.json"), state)
}

pub fn accounts() -> io::Result<Vec<Account>> {
    read_accounts(&root()?)
}

pub(crate) fn read_accounts(root: &Path) -> io::Result<Vec<Account>> {
    crate::platform::create_data_dir(root)?;
    let mut accounts = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            let metadata = entry.path().join("account.json");
            match fs::read(&metadata) {
                Ok(bytes) => {
                    let mut account = serde_json::from_slice::<Account>(&bytes)?;
                    account.home = entry.path();
                    account.id = account_id(&account.home)?;
                    accounts.push(account);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
    }
    sort_accounts(&mut accounts);
    Ok(accounts)
}

pub(crate) fn sort_accounts(accounts: &mut [Account]) {
    accounts.sort_by_cached_key(|account| account.name.to_lowercase());
}

fn account_id(home: &Path) -> io::Result<AccountId> {
    home.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Other, "invalidAccountId"))
}

fn valid_name(name: &str) -> io::Result<(&str, String)> {
    let name = name.trim();
    let key = name.to_lowercase();
    if name.is_empty() || name.contains('|') || key.len() > 60 {
        return Err(crate::i18n::io_message(
            io::ErrorKind::InvalidInput,
            "invalidAccountName",
        ));
    }
    Ok((name, key))
}

fn name_exists(accounts: &[Account], key: &str, except: Option<&Path>) -> bool {
    accounts
        .iter()
        .any(|account| Some(account.home.as_path()) != except && account.name.to_lowercase() == key)
}

pub fn rename_account(account: &Account, name: &str) -> io::Result<Account> {
    let (name, key) = valid_name(name)?;
    if name_exists(&accounts()?, &key, Some(&account.home)) {
        return Err(crate::i18n::io_message(
            io::ErrorKind::AlreadyExists,
            "accountNameTaken",
        ));
    }
    let updated = Account {
        name: name.to_owned(),
        ..account.clone()
    };
    save_account(&updated)?;
    Ok(updated)
}

pub(crate) fn delete_account(account: &Account) -> io::Result<()> {
    delete_account_in(&root()?, account)
}

fn delete_account_in(root: &Path, account: &Account) -> io::Result<()> {
    let root = root.canonicalize()?;
    let home = match account.home.canonicalize() {
        Ok(home) => home,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if home.parent() != Some(root.as_path()) || account_id(&home)? != account.id {
        return Err(crate::i18n::io_message(
            io::ErrorKind::Other,
            "accountFolderOutsideRoot",
        ));
    }
    fs::remove_dir_all(home)
}

#[test]
fn deleting_a_profile_removes_its_data_and_preserves_other_directories() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    let home = root.path().join("test-profile");
    let sibling = root.path().join("other-profile");
    fs::create_dir_all(home.join("sessions"))?;
    fs::create_dir(&sibling)?;
    fs::write(home.join("sessions/history.json"), "{}")?;
    let mut account = Account {
        id: "test-profile".to_owned(),
        name: "Test profile".to_owned(),
        home,
        pinned: false,
        provider: ProviderId::default(),
    };
    delete_account_in(root.path(), &account)?;
    assert!(!account.home.exists());
    assert!(sibling.is_dir());
    account.home = outside.path().to_owned();
    assert!(delete_account_in(root.path(), &account).is_err());
    assert!(outside.path().is_dir());
    Ok(())
}

fn save_account(account: &Account) -> io::Result<()> {
    write_json_atomic(&account.home.join("account.json"), account)
}

pub(crate) fn write_json_atomic(path: &Path, value: &impl Serialize) -> io::Result<()> {
    write_atomic(path, &serde_json::to_vec(value)?)
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let directory = path.parent().ok_or_else(|| {
        crate::i18n::io_message(io::ErrorKind::Other, "writeDirectoryUnavailable")
    })?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    Ok(())
}

#[cfg(test)]
fn set_pinned(account: &mut Account, pinned: bool) -> io::Result<()> {
    let mut updated = account.clone();
    updated.pinned = pinned;
    save_account(&updated)?;
    *account = updated;
    Ok(())
}

pub fn new_account(provider: &ProviderId, name: &str) -> io::Result<Account> {
    create_account(provider::registry(), &root()?, provider, name)
}

pub(crate) fn create_account(
    registry: &provider::Registry,
    root: &Path,
    provider: &ProviderId,
    name: &str,
) -> io::Result<Account> {
    let adapter = registry.resolve(provider)?;
    let (name, key) = valid_name(name)?;
    if name_exists(&read_accounts(root)?, &key, None) {
        return Err(crate::i18n::io_message(
            io::ErrorKind::AlreadyExists,
            "accountNameTaken",
        ));
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut directory = String::with_capacity(key.len() * 2);
    for byte in key.bytes() {
        directory.push(char::from(HEX[usize::from(byte >> 4)]));
        directory.push(char::from(HEX[usize::from(byte & 15)]));
    }
    let mut home = root.join(directory);
    while home.exists() {
        let mut path = home.into_os_string();
        path.push("-new");
        home = path.into();
    }
    fs::create_dir(&home)?;
    let account = Account {
        id: account_id(&home)?,
        name: name.into(),
        home,
        pinned: false,
        provider: provider.clone(),
    };
    let saved = adapter
        .prepare_profile(&account.home)
        .and_then(|()| save_account(&account));
    if let Err(error) = saved {
        let _ = fs::remove_dir_all(&account.home);
        return Err(error);
    }
    Ok(account)
}

pub fn agent_cli(mut args: impl Iterator<Item = std::ffi::OsString>) -> io::Result<()> {
    let sender = env::var("ANGELOS_AGENT")
        .map_err(|_| io::Error::other("Execute pela sessão aberta no Angelos."))?;
    let workers: Vec<_> = accounts()?
        .into_iter()
        .filter(|account| account.name != sender && account.home.as_os_str() != sender.as_str())
        .collect();
    let verb = args.next().and_then(|arg| arg.into_string().ok());
    match verb.as_deref() {
        Some("list") if args.next().is_none() => {
            let names: Vec<_> = workers.iter().map(|account| &account.name).collect();
            println!("{}", serde_json::to_string(&names)?);
            Ok(())
        }
        Some("send") => {
            let destination = args.next().and_then(|arg| arg.into_string().ok());
            let body = args.next().and_then(|arg| arg.into_string().ok());
            let (Some(destination), Some(body)) = (destination, body) else {
                return Err(io::Error::other("Uso: agent send NOME MENSAGEM"));
            };
            if args.next().is_some() || body.trim().is_empty() {
                return Err(io::Error::other(
                    "Envie uma mensagem em um único argumento.",
                ));
            }
            let worker = workers
                .iter()
                .find(|account| account.name == destination)
                .ok_or_else(|| io::Error::other("Destino inexistente ou igual à conta atual."))?;
            let sender_name = accounts()?
                .into_iter()
                .find(|account| {
                    account.home.as_os_str() == sender.as_str() || account.name == sender
                })
                .map(|account| account.name)
                .unwrap_or(sender);
            let target = provider::registry()
                .require(&worker.provider, provider::Capability::Delegation)?
                .delegation()
                .ok_or_else(|| io::Error::other("Delegação indisponível."))?
                .capture(&worker.home)?;
            let messages = target.send(&sender_name, &body, None)?;
            if messages.is_empty() {
                return Err(io::Error::other("O agente terminou sem resposta."));
            }
            println!(
                "{}",
                serde_json::json!({"agent": destination, "messages": messages})
            );
            Ok(())
        }
        _ => Err(io::Error::other(
            "Uso: agent list ou agent send NOME MENSAGEM",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy_account(root: &Path, directory: &str, name: &str, pinned: bool) -> io::Result<()> {
        let home = root.join(directory);
        fs::create_dir(&home)?;
        fs::write(
            home.join("account.json"),
            serde_json::to_vec(&serde_json::json!({
                "home": home,
                "name": name,
                "pinned": pinned
            }))?,
        )
    }

    #[test]
    fn ignores_legacy_coordinator_and_restores_pinned_accounts() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        legacy_account(root.path(), "first", "First", true)?;
        legacy_account(root.path(), "second", "Second", false)?;
        fs::write(root.path().join("coordinator"), "Second")?;
        let accounts = read_accounts(root.path())?;
        let state = load_workspace_from(root.path(), &accounts)?;
        assert_eq!(state.legacy_tabs.tabs, ["first"]);
        Ok(())
    }

    #[test]
    fn language_preferences_survive_reloading_the_workspace() -> io::Result<()> {
        use crate::i18n::Language;

        let root = tempfile::tempdir()?;
        legacy_account(root.path(), "first", "First", false)?;
        let accounts = read_accounts(root.path())?;
        let mut state = WorkspaceState {
            legacy_tabs: LegacyTabs {
                tabs: vec!["first".into()],
                active: Some("first".into()),
                ..LegacyTabs::default()
            },
            ..WorkspaceState::default()
        };

        for choice in Language::ALL.map(Some).into_iter().chain([None]) {
            state.language = choice;
            save_workspace_to(root.path(), &state)?;
            let restored = load_workspace_from(root.path(), &accounts)?;
            assert_eq!(restored.language, choice);
            assert_eq!(restored.legacy_tabs.tabs, state.legacy_tabs.tabs);
            assert_eq!(restored.legacy_tabs.active, state.legacy_tabs.active);
        }
        Ok(())
    }

    #[test]
    fn unknown_language_preserves_workspace_preferences_and_tabs() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        legacy_account(root.path(), "first", "First", false)?;
        let accounts = read_accounts(root.path())?;
        fs::write(
            root.path().join("workspace.json"),
            br#"{"language":"future-locale","tabs":["first"],"active":"first","local_profile_name":"Alex"}"#,
        )?;

        let state = load_workspace_from(root.path(), &accounts)?;
        assert_eq!(state.language, None);
        assert_eq!(state.legacy_tabs.tabs, ["first"]);
        assert_eq!(state.legacy_tabs.active.as_deref(), Some("first"));
        assert_eq!(state.local_profile_name, "Alex");
        assert!(!state.quit_on_close);
        Ok(())
    }

    #[test]
    fn defaults_new_installations_to_yolo_and_preserves_the_legacy_approval_default()
    -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let fresh = load_workspace_from(root.path(), &[])?;
        assert_eq!(fresh.agent_permission_mode, AgentPermissionMode::Yolo);

        let layout = root.path().join("workspace.json");
        write_atomic(&layout, b"{}")?;
        let legacy = load_workspace_from(root.path(), &[])?;
        assert_eq!(legacy.agent_permission_mode, AgentPermissionMode::Ask);
        assert_eq!(legacy.appearance, crate::theme::Appearance::Dark);
        assert!(!legacy.terminal_independent_palette);

        write_atomic(&layout, &serde_json::to_vec(&fresh)?)?;
        let restored = load_workspace_from(root.path(), &[])?;
        assert_eq!(restored.agent_permission_mode, AgentPermissionMode::Yolo);
        Ok(())
    }

    #[test]
    fn restores_workspace_after_rename_and_removes_stale_tabs() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        legacy_account(root.path(), "first", "First", true)?;
        legacy_account(root.path(), "second", "Second", false)?;
        let mut accounts = read_accounts(root.path())?;
        let checkout = CheckoutSession {
            id: uuid::Uuid::new_v4(),
            project: uuid::Uuid::new_v4(),
            account: accounts[1].id.clone(),
            provider: ProviderId::CODEX,
            path: root.path().join("checkout"),
        };
        let state = WorkspaceState {
            account_rotation: Default::default(),
            language: Some(crate::i18n::Language::French),
            agent_permission_mode: AgentPermissionMode::Ask,
            appearance: crate::theme::Appearance::HighContrast,
            onboarding: None,
            onboarding_motion: None,
            custom_themes: Default::default(),
            terminal_independent_palette: true,
            app_icon: Some(29),
            quit_on_close: true,
            automatic_usage_windows: Default::default(),
            usage_window_targets: Default::default(),
            local_profile_name: "Alex".into(),
            local_profile_email: "alex@example.com".into(),
            selected_project: Some(checkout.project),
            selected_checkout: Some(checkout.path.clone()),
            terminal_link_click: TerminalLinkClick::Modifier,
            terminal_clipboard_writes: true,
            terminal_snippets: vec![TerminalSnippet {
                id: uuid::Uuid::new_v4(),
                label: "Review".into(),
                text: "Read the diff".into(),
                project: Some(checkout.project),
            }],
            open_in_apps: vec![EditorApp {
                name: "VS Code".into(),
                command: "code".into(),
            }],
            git_panel_open: Some(true),
            project_defaults: Default::default(),
            scan_workspaces: true,
            legacy_tabs: LegacyTabs {
                active_checkouts: [(checkout.account.clone(), checkout.id)].into(),
                checkout_sessions: vec![checkout.clone()],
                active: Some(accounts[1].id.clone()),
                tabs: vec![
                    "missing".into(),
                    accounts[1].id.clone(),
                    accounts[1].id.clone(),
                ],
            },
            sidebar_width: Some(290.0),
            sidebar_collapsed: true,
            usage_display: UsageDisplay::Used,
            hide_usage_bar: true,
            terminal_cmd: true,
            notify_delegation_success: true,
            notify_delegation_failure: false,
            notify_approval_pending: true,
            ui_zoom_percent: Some(120),
            terminal_font_family: Some("Cascadia Mono".into()),
            terminal_regular_weight: Some(300),
            terminal_bold_weight: Some(600),
            terminal_dim_intensity: Some(75),
            terminal_bold_bright_colors: Some(false),
            terminal_zoom_percent: Some(110),
            terminal_font_size: Some(16),
            start_without_unpinned_tabs: true,
        };
        write_atomic(
            &root.path().join("workspace.json"),
            &serde_json::to_vec(&state)?,
        )?;
        accounts[1].name = "Renamed".into();
        save_account(&accounts[1])?;
        let reloaded = read_accounts(root.path())?;
        assert_eq!(reloaded[1].id, accounts[1].id);
        let restored = load_workspace_from(root.path(), &reloaded)?;
        assert!(restored.terminal_clipboard_writes);
        assert_eq!(restored.appearance, crate::theme::Appearance::Dark);
        assert!(restored.terminal_independent_palette);
        assert_eq!(restored.terminal_link_click, TerminalLinkClick::Modifier);
        assert_eq!(
            restored.terminal_snippets[0].project,
            Some(checkout.project)
        );
        assert_eq!(restored.terminal_snippets[0].text, "Read the diff");
        assert_eq!(restored.legacy_tabs.active, state.legacy_tabs.active);
        assert_eq!(restored.selected_project, state.selected_project);
        assert_eq!(restored.selected_checkout, state.selected_checkout);
        assert_eq!(restored.git_panel_open, Some(true));
        assert_eq!(restored.open_in_apps[0].name, "VS Code");
        assert_eq!(restored.open_in_apps[0].command, PathBuf::from("code"));
        assert!(restored.scan_workspaces);
        assert_eq!(
            restored.legacy_tabs.active_checkouts,
            state.legacy_tabs.active_checkouts
        );
        assert_eq!(
            restored.legacy_tabs.checkout_sessions[0].path,
            checkout.path
        );
        assert_eq!(restored.legacy_tabs.tabs, ["second", "first"]);
        assert_eq!(restored.sidebar_width, Some(290.0));
        assert!(restored.sidebar_collapsed);
        assert_eq!(restored.usage_display, UsageDisplay::Used);
        assert!(restored.hide_usage_bar);
        assert!(restored.terminal_cmd);
        assert!(restored.notify_delegation_success);
        assert!(restored.notify_approval_pending);
        assert_eq!(restored.ui_zoom_percent, Some(120));
        assert_eq!(
            restored.terminal_font_family.as_deref(),
            Some("Cascadia Mono")
        );
        assert_eq!(restored.terminal_regular_weight, Some(300));
        assert_eq!(restored.terminal_bold_weight, Some(600));
        assert_eq!(restored.terminal_dim_intensity, Some(75));
        assert_eq!(restored.terminal_bold_bright_colors, Some(false));
        assert_eq!(restored.terminal_zoom_percent, Some(110));
        assert_eq!(restored.terminal_font_size, Some(16));
        assert_eq!(restored.local_profile_name, "Alex");
        assert_eq!(restored.local_profile_email, "alex@example.com");
        assert!(restored.quit_on_close);
        assert_eq!(restored.app_icon, Some(29));
        assert!(restored.start_without_unpinned_tabs);
        Ok(())
    }

    #[test]
    fn legacy_account_files_load_with_defaults() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let home = root.path().join("legacy");
        fs::create_dir(&home)?;
        fs::write(
            home.join("account.json"),
            json_text(&serde_json::json!({
                "name": "Legacy",
                "home": root.path().join("old-location"),
            })),
        )?;
        let accounts = read_accounts(root.path())?;
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].id, "legacy");
        assert_eq!(accounts[0].name, "Legacy");
        assert_eq!(accounts[0].home, home);
        assert!(!accounts[0].pinned);
        assert_eq!(accounts[0].provider, ProviderId::CODEX);
        Ok(())
    }

    fn json_text(value: &serde_json::Value) -> String {
        value.to_string()
    }

    #[test]
    fn new_accounts_get_unique_hex_homes_and_reject_duplicate_names() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let account = create_account(
            provider::registry(),
            root.path(),
            &ProviderId::CODEX,
            "  Ana  ",
        )?;
        assert_eq!(account.name, "Ana");
        assert_eq!(account.id, "616e61");
        assert_eq!(account.home, root.path().join("616e61"));
        assert!(!account.pinned);
        let stored: serde_json::Value =
            serde_json::from_slice(&fs::read(account.home.join("account.json"))?)?;
        assert_eq!(stored["name"], "Ana");
        assert_eq!(stored["pinned"], false);
        assert_eq!(
            create_account(provider::registry(), root.path(), &ProviderId::CODEX, "ANA")
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::AlreadyExists)
        );
        for invalid in ["", "   ", "a|b"] {
            assert_eq!(
                create_account(
                    provider::registry(),
                    root.path(),
                    &ProviderId::CODEX,
                    invalid
                )
                .err()
                .map(|e| e.kind()),
                Some(io::ErrorKind::InvalidInput)
            );
        }
        assert_eq!(read_accounts(root.path())?.len(), 1);
        Ok(())
    }

    #[test]
    fn existing_checkout_bindings_survive_a_restart() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        legacy_account(root.path(), "first", "First", true)?;
        let checkout = uuid::Uuid::new_v4();
        let project = uuid::Uuid::new_v4();
        fs::write(
            root.path().join("workspace.json"),
            serde_json::json!({
                "active": "first",
                "tabs": ["first"],
                "active_checkouts": {"first": checkout},
                "checkout_sessions": [{
                    "id": checkout, "project": project, "account": "first",
                    "path": "/work/repo"
                }]
            })
            .to_string(),
        )?;
        let accounts = read_accounts(root.path())?;
        let state = load_workspace_from(root.path(), &accounts)?;
        assert_eq!(state.legacy_tabs.active.as_deref(), Some("first"));
        assert_eq!(state.legacy_tabs.active_checkouts["first"], checkout);
        let binding = &state.legacy_tabs.checkout_sessions[0];
        assert_eq!(
            (binding.id, binding.project, binding.account.as_str()),
            (checkout, project, "first")
        );
        assert_eq!(binding.path, PathBuf::from("/work/repo"));
        // Bindings saved before providers existed belong to Codex.
        assert_eq!(binding.provider, ProviderId::CODEX);
        Ok(())
    }

    #[test]
    fn new_accounts_record_their_provider_and_legacy_ones_migrate_to_codex() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        legacy_account(root.path(), "old", "Old", false)?;
        let created = create_account(provider::registry(), root.path(), &ProviderId::CODEX, "New")?;
        let stored: serde_json::Value =
            serde_json::from_slice(&fs::read(created.home.join("account.json"))?)?;
        assert_eq!(stored["provider"], "codex");
        let accounts = read_accounts(root.path())?;
        assert!(
            accounts
                .iter()
                .all(|account| account.provider == ProviderId::CODEX)
        );
        // Rewriting a legacy file stores the migrated provider and keeps its data.
        let mut old = accounts
            .iter()
            .find(|account| account.id == "old")
            .unwrap()
            .clone();
        set_pinned(&mut old, true)?;
        let stored: serde_json::Value =
            serde_json::from_slice(&fs::read(old.home.join("account.json"))?)?;
        assert_eq!(
            (stored["provider"].as_str(), stored["pinned"].as_bool()),
            (Some("codex"), Some(true))
        );
        Ok(())
    }

    #[test]
    fn accounts_of_unknown_providers_load_and_survive_edits() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let home = root.path().join("future");
        fs::create_dir(&home)?;
        fs::write(
            home.join("account.json"),
            serde_json::json!({"name": "Future", "home": home, "provider": "future-cli"})
                .to_string(),
        )?;
        let accounts = read_accounts(root.path())?;
        assert_eq!(accounts[0].provider, ProviderId::new("future-cli"));
        assert!(provider::registry().resolve(&accounts[0].provider).is_err());
        let mut account = accounts[0].clone();
        set_pinned(&mut account, true)?;
        let reread = read_accounts(root.path())?;
        assert_eq!(reread[0].provider, ProviderId::new("future-cli"));
        assert!(reread[0].pinned);
        // New accounts for a provider without an adapter are refused before touching disk.
        assert!(
            create_account(
                provider::registry(),
                root.path(),
                &ProviderId::new("nope"),
                "X"
            )
            .is_err()
        );
        assert_eq!(read_accounts(root.path())?.len(), 1);
        Ok(())
    }

    #[test]
    fn atomic_write_replaces_existing_file_and_cleans_failed_temporary_file() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let file = root.path().join("workspace.json");
        write_atomic(&file, b"old")?;
        write_atomic(&file, b"new")?;
        assert_eq!(fs::read(file)?, b"new");

        let directory = root.path().join("directory");
        fs::create_dir(&directory)?;
        assert!(write_atomic(&directory, b"data").is_err());
        assert!(directory.is_dir());
        assert_eq!(fs::read_dir(root.path())?.count(), 2);
        Ok(())
    }
}

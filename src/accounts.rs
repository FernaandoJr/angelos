use std::{
    env, fs, io,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

use serde::{Deserialize, Serialize};

pub const SKILL_OVERRIDES: &str =
    r#"skills.config=[{name="orca-cli",enabled=false},{name="orca-computer-use",enabled=false}]"#;

pub type AccountId = String;

#[derive(Clone, Deserialize, Serialize)]
pub struct Account {
    #[serde(skip)]
    pub id: AccountId,
    pub name: String,
    pub home: PathBuf,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum UsageDisplay {
    #[default]
    Remaining,
    Used,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct WorkspaceState {
    pub(crate) selected_project: Option<uuid::Uuid>,
    pub(crate) selected_checkout: Option<PathBuf>,
    pub(crate) project_defaults: crate::projects::ProjectPreferences,
    pub(crate) scan_workspaces: bool,
    pub(crate) open_in_apps: Vec<EditorApp>,
    pub(crate) git_panel_open: Option<bool>,
    pub(crate) checkout_sessions: Vec<CheckoutSession>,
    pub(crate) active_checkouts: std::collections::HashMap<AccountId, uuid::Uuid>,
    pub primary: Option<AccountId>,
    pub active: Option<AccountId>,
    pub tabs: Vec<AccountId>,
    pub sidebar_width: Option<f32>,
    pub sidebar_collapsed: bool,
    pub(crate) usage_display: UsageDisplay,
    pub(crate) hide_usage_bar: bool,
    pub(crate) terminal_cmd: bool,
    pub(crate) notify_delegation_success: bool,
    pub(crate) notify_delegation_failure: bool,
    pub(crate) notify_approval_pending: bool,
    pub(crate) terminal_font_size: Option<u16>,
    pub(crate) start_without_unpinned_tabs: bool,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct EditorApp {
    pub(crate) name: String,
    pub(crate) command: PathBuf,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct CheckoutSession {
    pub(crate) id: uuid::Uuid,
    pub(crate) project: uuid::Uuid,
    pub(crate) account: AccountId,
    pub(crate) path: PathBuf,
}

pub fn root() -> io::Result<PathBuf> {
    Ok(crate::platform::data_dir()?.join("accounts"))
}

pub fn load_workspace(accounts: &[Account]) -> io::Result<WorkspaceState> {
    load_workspace_from(&root()?, accounts)
}

fn load_workspace_from(root: &Path, accounts: &[Account]) -> io::Result<WorkspaceState> {
    let mut state = match fs::read(root.join("workspace.json")) {
        Ok(bytes) => serde_json::from_slice::<WorkspaceState>(&bytes)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let primary = legacy_coordinator(root)?.and_then(|value| {
                accounts
                    .iter()
                    .find(|account| {
                        account.home.as_os_str() == value.as_str() || account.name == value
                    })
                    .map(|account| account.id.clone())
            });
            WorkspaceState {
                tabs: primary.iter().cloned().collect(),
                active: primary.clone(),
                primary,
                ..WorkspaceState::default()
            }
        }
        Err(error) => return Err(error),
    };
    let exists = |id: &AccountId| accounts.iter().any(|account| &account.id == id);
    state.primary = state.primary.filter(exists);
    let mut seen = std::collections::HashSet::new();
    state
        .tabs
        .retain(|id| exists(id) && seen.insert(id.clone()));
    state.tabs.extend(
        accounts
            .iter()
            .filter(|account| account.pinned && seen.insert(account.id.clone()))
            .map(|account| account.id.clone()),
    );
    state.active = state.active.filter(|id| state.tabs.contains(id));
    Ok(state)
}

pub fn save_workspace(state: &WorkspaceState) -> io::Result<()> {
    let root = root()?;
    crate::platform::create_data_dir(&root)?;
    write_atomic(&root.join("workspace.json"), &serde_json::to_vec(state)?)
}

fn legacy_coordinator(root: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(root.join("coordinator")) {
        Ok(name) => Ok(Some(name)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn coordinator_name() -> io::Result<Option<String>> {
    legacy_coordinator(&root()?)
}

pub fn set_coordinator(account: &Account) -> io::Result<()> {
    write_atomic(
        &root()?.join("coordinator"),
        account.home.to_string_lossy().as_bytes(),
    )
}

pub fn accounts() -> io::Result<Vec<Account>> {
    read_accounts(&root()?)
}

fn read_accounts(root: &Path) -> io::Result<Vec<Account>> {
    crate::platform::create_data_dir(root)?;
    let mut accounts = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            let metadata = entry.path().join("account.json");
            match fs::read(&metadata) {
                Ok(bytes) => {
                    let mut account = serde_json::from_slice::<Account>(&bytes)?;
                    account.id = account_id(&entry.path())?;
                    accounts.push(account);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
    }
    accounts.sort_by_key(|account| account.name.to_lowercase());
    Ok(accounts)
}

fn account_id(home: &Path) -> io::Result<AccountId> {
    home.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or_else(|| io::Error::other("Identificador de conta inválido."))
}

fn valid_name(name: &str) -> io::Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.contains('|') || name.to_lowercase().len() > 60 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Informe um nome de até 60 caracteres sem |",
        ));
    }
    Ok(name)
}

pub fn rename_account(account: &Account, name: &str) -> io::Result<Account> {
    let name = valid_name(name)?;
    if accounts()?
        .iter()
        .any(|other| other.home != account.home && other.name.to_lowercase() == name.to_lowercase())
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Já existe um agente com esse nome.",
        ));
    }
    if coordinator_name()?.as_deref() == Some(account.name.as_str()) {
        set_coordinator(account)?;
    }
    let updated = Account {
        name: name.to_owned(),
        ..account.clone()
    };
    save_account(&updated)?;
    Ok(updated)
}

fn save_account(account: &Account) -> io::Result<()> {
    write_atomic(
        &account.home.join("account.json"),
        &serde_json::to_vec(account)?,
    )
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("Diretório de gravação indisponível."))?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    Ok(())
}

pub fn set_pinned(account: &mut Account, pinned: bool) -> io::Result<()> {
    let mut updated = account.clone();
    updated.pinned = pinned;
    save_account(&updated)?;
    *account = updated;
    Ok(())
}

pub fn new_account(name: &str) -> io::Result<Account> {
    let name = valid_name(name)?;
    if accounts()?
        .iter()
        .any(|account| account.name.to_lowercase() == name.to_lowercase())
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Já existe um agente com esse nome.",
        ));
    }
    let home = root()?.join(
        name.to_lowercase()
            .as_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
    );
    let mut home = home;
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
    };
    save_account(&account)?;
    Ok(account)
}

pub fn codex(home: &Path) -> Command {
    let mut command = Command::new(crate::platform::CODEX);
    command
        .args(["-c", SKILL_OVERRIDES])
        .env("CODEX_HOME", home)
        .env_remove("CODEX_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("CODEX_ACCESS_TOKEN");
    command
}

pub fn agent_cli(mut args: impl Iterator<Item = std::ffi::OsString>) -> io::Result<()> {
    let sender = env::var("ANGELOS_AGENT")
        .map_err(|_| io::Error::other("Execute pela sessão Codex aberta no Angelos."))?;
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
            let messages = crate::live::send(&worker.home, &sender_name, &body)?;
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
    fn migrates_legacy_primary_and_pinned_accounts() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        legacy_account(root.path(), "first", "First", true)?;
        legacy_account(root.path(), "second", "Second", false)?;
        let coordinator = root.path().join("coordinator");
        fs::write(&coordinator, "Second")?;
        let accounts = read_accounts(root.path())?;
        let state = load_workspace_from(root.path(), &accounts)?;
        assert_eq!(state.primary.as_deref(), Some("second"));
        assert_eq!(state.active.as_deref(), Some("second"));
        assert_eq!(state.tabs, ["second", "first"]);

        fs::write(
            coordinator,
            root.path().join("first").to_string_lossy().as_bytes(),
        )?;
        let state = load_workspace_from(root.path(), &accounts)?;
        assert_eq!(state.primary.as_deref(), Some("first"));
        assert_eq!(state.tabs, ["first"]);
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
            path: root.path().join("checkout"),
        };
        let state = WorkspaceState {
            selected_project: Some(checkout.project),
            selected_checkout: Some(checkout.path.clone()),
            open_in_apps: vec![EditorApp {
                name: "VS Code".into(),
                command: "code".into(),
            }],
            git_panel_open: Some(true),
            project_defaults: Default::default(),
            scan_workspaces: true,
            active_checkouts: [(checkout.account.clone(), checkout.id)].into(),
            checkout_sessions: vec![checkout.clone()],
            primary: Some(accounts[1].id.clone()),
            active: Some(accounts[1].id.clone()),
            tabs: vec![
                "missing".into(),
                accounts[1].id.clone(),
                accounts[1].id.clone(),
            ],
            sidebar_width: Some(290.0),
            sidebar_collapsed: true,
            usage_display: UsageDisplay::Used,
            hide_usage_bar: true,
            terminal_cmd: true,
            notify_delegation_success: true,
            notify_delegation_failure: false,
            notify_approval_pending: true,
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
        assert_eq!(restored.primary, state.primary);
        assert_eq!(restored.active, state.active);
        assert_eq!(restored.selected_project, state.selected_project);
        assert_eq!(restored.selected_checkout, state.selected_checkout);
        assert_eq!(restored.git_panel_open, Some(true));
        assert_eq!(restored.open_in_apps[0].name, "VS Code");
        assert_eq!(restored.open_in_apps[0].command, PathBuf::from("code"));
        assert!(restored.scan_workspaces);
        assert_eq!(restored.active_checkouts, state.active_checkouts);
        assert_eq!(restored.checkout_sessions[0].path, checkout.path);
        assert_eq!(restored.tabs, ["second", "first"]);
        assert_eq!(restored.sidebar_width, Some(290.0));
        assert!(restored.sidebar_collapsed);
        assert_eq!(restored.usage_display, UsageDisplay::Used);
        assert!(restored.hide_usage_bar);
        assert!(restored.terminal_cmd);
        assert!(restored.notify_delegation_success);
        assert!(restored.notify_approval_pending);
        assert_eq!(restored.terminal_font_size, Some(16));
        assert!(restored.start_without_unpinned_tabs);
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

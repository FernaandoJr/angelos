mod relay;
#[cfg(test)]
use relay::observe_approval;
use relay::run_relay;
mod account_handoff;

use crate::usage;
pub(crate) use account_handoff::browser_sign_in;
use account_handoff::is_quota_failure;

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, BufRead, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tungstenite::{
    Message, WebSocket,
    client::IntoClientRequest,
    handshake::server::{ErrorResponse, Request, Response},
    http::{StatusCode, header::AUTHORIZATION},
};
use uuid::Uuid;

use crate::{
    accounts::{self, AgentPermissionMode},
    diagnostics,
    provider::{
        ProviderAdapter,
        codex::{self, CodexAdapter},
    },
};

static SERVER_START: Mutex<()> = Mutex::new(());

const TOKEN_ENV: &str = "ANGELOS_SESSION_TOKEN";
const LAST_THREAD: &str = "angelos-last-thread";
const ACTIVE_THREAD: &str = "active-thread";
const ACTIVITY: &str = "turn-activity.json";

#[derive(Clone, Copy)]
struct CodexPermissions {
    approval_policy: &'static str,
    sandbox: &'static str,
    reviewer: Option<&'static str>,
}

impl CodexPermissions {
    fn for_mode(mode: AgentPermissionMode) -> Self {
        match mode {
            AgentPermissionMode::Ask => Self {
                approval_policy: "on-request",
                sandbox: "read-only",
                reviewer: Some("user"),
            },
            AgentPermissionMode::Yolo => Self {
                approval_policy: "never",
                sandbox: "danger-full-access",
                reviewer: None,
            },
        }
    }

    fn configure_server(self, command: &mut std::process::Command) {
        command
            .arg("-c")
            .arg(format!("approval_policy={:?}", self.approval_policy));
        command
            .arg("-c")
            .arg(format!("sandbox_mode={:?}", self.sandbox));
        if let Some(reviewer) = self.reviewer {
            command
                .arg("-c")
                .arg(format!("approvals_reviewer={reviewer:?}"));
        }
    }

    fn configure_thread(self, params: &mut Value) {
        if params.is_null() {
            *params = json!({});
        }
        let Some(params) = params.as_object_mut() else {
            return;
        };
        params.insert("approvalPolicy".into(), json!(self.approval_policy));
        params.insert("sandbox".into(), json!(self.sandbox));
        // A named permission profile and an explicit sandbox are mutually exclusive.
        params.remove("permissions");
        params.remove("approvalsReviewer");
        if let Some(reviewer) = self.reviewer {
            params.insert("approvalsReviewer".into(), json!(reviewer));
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct Endpoint {
    address: String,
    token_file: PathBuf,
    #[serde(default)]
    tracked: bool,
    #[serde(default)]
    checkout: Option<CheckoutIdentity>,
    #[serde(default)]
    workspace_session: Option<Uuid>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct CheckoutIdentity {
    root: PathBuf,
    git_dir: PathBuf,
}

impl CheckoutIdentity {
    pub(crate) fn capture(path: &Path) -> io::Result<Self> {
        let repo = crate::git::Repository::discover(path)?;
        Ok(Self {
            root: repo.root,
            git_dir: repo.git_dir,
        })
    }

    pub(crate) fn validate(&self) -> io::Result<()> {
        let current = Self::capture(&self.root)?;
        if current.root != self.root || current.git_dir != self.git_dir {
            return Err(io::Error::other("O checkout da delegação mudou."));
        }
        Ok(())
    }
}

type Approvals = Mutex<HashMap<String, Option<&'static str>>>;
static COMPLETED_TURN_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TurnStatus {
    #[default]
    Idle,
    Working,
    Completed,
}

impl TurnStatus {
    fn storage_path(home: &Path, thread: &str) -> Option<PathBuf> {
        let thread = Uuid::parse_str(thread).ok()?;
        Some(
            home.join("angelos-turn-status")
                .join(format!("{thread}.json")),
        )
    }

    pub(crate) fn restore(home: &Path, thread: &str) -> Option<Self> {
        let bytes = fs::read(Self::storage_path(home, thread)?).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub(crate) fn save(self, home: &Path, thread: &str) {
        let Some(path) = Self::storage_path(home, thread) else {
            return;
        };
        let result = path
            .parent()
            .map_or(Ok(()), crate::platform::create_data_dir)
            .and_then(|()| accounts::write_atomic(&path, &serde_json::to_vec(&self)?));
        if let Err(error) = result {
            diagnostics::event(
                "agent.turn_status.save_failed",
                json!({"thread": thread, "error_kind": format!("{:?}", error.kind())}),
            );
        }
    }

    fn from_turn(turn: &Value) -> Self {
        match turn["status"].as_str() {
            Some("completed") => Self::Completed,
            Some("inProgress") => Self::Working,
            _ => Self::Idle,
        }
    }
}

#[derive(Default)]
struct QuotaFallback {
    failure: Mutex<Option<QuotaFailure>>,
    turn_pending: AtomicBool,
}

#[derive(Default)]
struct RelayState {
    selected_thread: Mutex<Option<String>>,
    approvals: Approvals,
    completed_turn: AtomicU64,
    turn_status: AtomicU8,
    quota_fallback: QuotaFallback,
}

pub(crate) struct QuotaFailure {
    pub(crate) thread: String,
    completed_turn: u64,
}

pub struct LiveSession {
    relay_state: Arc<RelayState>,
    pub(crate) checkout_guard: Option<crate::projects::ActivityGuard>,
    server: Child,
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
    directory: tempfile::TempDir,
    registration: PathBuf,
    endpoint: Endpoint,
    token: String,
    program: PathBuf,
    resume_thread: Option<String>,
    cwd: Option<PathBuf>,
    terminal_address: String,
    relay: Option<(Arc<AtomicBool>, JoinHandle<()>)>,
    _profile_lock: fs::File,
}

impl LiveSession {
    pub(crate) fn take_quota_failure(&self) -> Option<QuotaFailure> {
        self.relay_state
            .quota_fallback
            .failure
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
    }

    pub(crate) fn quota_witness(&self) -> Option<QuotaFailure> {
        let thread = self.relay_state.selected_thread.lock().ok()?.clone()?;
        Some(QuotaFailure {
            thread,
            completed_turn: self.relay_state.completed_turn.load(Ordering::Acquire),
        })
    }

    pub(crate) fn turn_status(&self) -> TurnStatus {
        match self.relay_state.turn_status.load(Ordering::Relaxed) {
            value if value == TurnStatus::Working as u8 => TurnStatus::Working,
            value if value == TurnStatus::Completed as u8 => TurnStatus::Completed,
            _ => TurnStatus::Idle,
        }
    }

    pub(crate) fn conversation_identity(&self) -> Option<ConversationIdentity> {
        Some(ConversationIdentity::Bound {
            active: self.endpoint.active_thread_path(),
            checkpoint: checkpoint_path(
                self.registration.parent()?,
                self.endpoint.workspace_session,
            ),
        })
    }

    pub(crate) fn conversation_title_source(&self) -> ConversationTitleSource {
        ConversationTitleSource::Codex {
            binding: self.endpoint.active_thread_path(),
            index: self.registration.with_file_name("session_index.jsonl"),
        }
    }

    pub(crate) fn completed_turn_at(&self, checkout: &Path) -> Option<u64> {
        self.cwd
            .as_deref()
            .filter(|cwd| {
                *cwd == checkout
                    || checkout
                        .to_str()
                        .is_some_and(|path| same_recorded_path(path, cwd))
            })
            .map(|_| self.relay_state.completed_turn.load(Ordering::Relaxed))
    }

    pub fn start_with_thread(
        program: &Path,
        home: &Path,
        options: &[String],
        thread: Option<&str>,
        checkout: Option<(&Path, uuid::Uuid, &[PathBuf])>,
        permission_mode: AgentPermissionMode,
    ) -> io::Result<Self> {
        let permissions = CodexPermissions::for_mode(permission_mode);
        diagnostics::event(
            "codex.session.start",
            json!({"profile": diagnostics::profile(home), "requested_thread": thread, "permission_mode": permission_mode}),
        );
        let chat = checkout.map(|(_, id, _)| id);
        let profile_lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(session_lock_path(home, chat))?;
        profile_lock.try_lock().map_err(|error| {
            io::Error::other(crate::i18n::UiError::with_arg(
                "profileSessionLocked",
                "detail",
                error.to_string(),
            ))
        })?;
        let registration = registration_path(home, chat);
        if let Ok(previous) = read_endpoint(&registration)
            && !previous.tracked
            && Rpc::connect(&previous).is_ok()
        {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "profileSessionAlreadyOpen",
            ));
        }
        let directory = tempfile::Builder::new()
            .prefix("angelos-")
            .tempdir_in(home)?;
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let token_file = directory.path().join("token");
        fs::write(&token_file, &token)?;
        // Codex binds its own socket. Keep other Angelos launches from reserving
        // the same port between releasing the probe socket and the child binding.
        let startup = SERVER_START
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let relay_listener = TcpListener::bind("127.0.0.1:0")?;
        relay_listener.set_nonblocking(true)?;
        let terminal_address = format!("ws://{}", relay_listener.local_addr()?);
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address = format!("ws://{}", listener.local_addr()?);
        drop(listener);
        let endpoint = Endpoint {
            address,
            token_file,
            tracked: true,
            workspace_session: checkout.map(|(_, id, _)| id),
            checkout: checkout
                .map(|(path, _, _)| CheckoutIdentity::capture(path))
                .transpose()?,
        };

        let mut command = codex::profile_command(program, home);
        if let Some((cwd, _, _)) = checkout {
            command.current_dir(crate::platform::terminal_directory(cwd));
        }
        command
            .args([
                "app-server",
                "--listen",
                &endpoint.address,
                "--ws-auth",
                "capability-token",
                "--ws-token-file",
            ])
            .arg(&endpoint.token_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(fs::File::create(
                directory.path().join("server.log"),
            )?));
        for option in options {
            command.args(["-c", option]);
        }
        permissions.configure_server(&mut command);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let server = command.spawn()?;
        diagnostics::event(
            "codex.server.spawned",
            json!({"profile": diagnostics::profile(home), "server_pid": server.id()}),
        );
        #[cfg(windows)]
        let (server, job) = {
            let mut server = server;
            let job = crate::platform::attach_kill_on_close_job(&server).inspect_err(|_| {
                let _ = server.kill();
                let _ = server.wait();
            })?;
            (server, job)
        };
        let mut live = Self {
            checkout_guard: None,
            relay_state: Arc::default(),
            server,
            #[cfg(windows)]
            _job: job,
            directory,
            registration,
            endpoint,
            token,
            program: program.to_owned(),
            resume_thread: None,
            cwd: checkout.map(|(cwd, _, _)| cwd.to_owned()),
            terminal_address,
            relay: None,
            _profile_lock: profile_lock,
        };
        let deadline = Instant::now() + Duration::from_secs(6);
        let mut rpc = loop {
            match Rpc::connect_until(&live.endpoint, deadline) {
                Ok(rpc) => break rpc,
                Err(error) if Instant::now() >= deadline || live.server.try_wait()?.is_some() => {
                    let log = fs::read_to_string(live.directory.path().join("server.log"))
                        .unwrap_or_default();
                    diagnostics::event(
                        "codex.server.start_failed",
                        json!({
                            "profile": diagnostics::profile(home),
                            "reason": if log.contains("10048") { "port_in_use" } else { "handshake_failed" },
                            "error_kind": format!("{:?}", error.kind()),
                        }),
                    );
                    return Err(io::Error::other(crate::i18n::UiError::context_with_args(
                        "codexServerStartFailed",
                        error,
                        [("log", log)],
                    )));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(60)),
            }
        };
        drop(startup);
        let checkpoint = checkpoint_path(home, checkout.map(|(_, id, _)| id));
        let mut relocate_thread = None;
        let saved = match thread {
            Some(id) => Some(id.trim().to_owned()),
            None => read_thread_id(&checkpoint)?,
        };
        live.resume_thread = match saved {
            Some(id) => {
                let response = rpc
                    .call("thread/read", json!({"threadId":id,"includeTurns":false}))
                    .map_err(|error| {
                        io::Error::other(crate::i18n::UiError::context_with_args(
                            "codexConversationUnavailable",
                            error,
                            [("conversation", id.clone())],
                        ))
                    })?;
                if let Some((cwd, _, previous_paths)) = checkout {
                    if !thread_in_checkout(&response["thread"], cwd) {
                        let old_cwd = response["thread"]["cwd"].as_str();
                        if read_thread_id(&checkpoint)?.as_ref() == Some(&id)
                            && previous_paths.iter().any(|path| {
                                old_cwd.is_some_and(|old| same_recorded_path(old, path))
                            })
                        {
                            relocate_thread = Some(id.clone());
                        } else {
                            return Err(crate::i18n::io_message(
                                io::ErrorKind::Other,
                                "codexConversationCheckoutUnavailable",
                            ));
                        }
                    }
                }
                Some(id)
            }
            None if checkout.is_some() => None,
            None => {
                let latest = rpc.call("thread/list", json!({
                    "limit":20, "sortKey":"updated_at", "sourceKinds":["cli","vscode","appServer"]
                }))?;
                let mut candidates = latest["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|thread| {
                        thread["preview"]
                            .as_str()
                            .is_some_and(|preview| !preview.trim().is_empty())
                    })
                    .filter_map(|thread| thread["id"].as_str());
                match (candidates.next(), candidates.next()) {
                    (Some(id), None) if latest["nextCursor"].is_null() => Some(id.to_owned()),
                    (None, None) if latest["nextCursor"].is_null() => None,
                    _ => {
                        return Err(crate::i18n::io_message(
                            io::ErrorKind::Other,
                            "codexChooseConversation",
                        ));
                    }
                }
            }
        };
        if let Some(thread) = &live.resume_thread {
            let status = TurnStatus::restore(home, thread).unwrap_or_default();
            live.relay_state
                .turn_status
                .store(status as u8, Ordering::Relaxed);
        }
        accounts::write_atomic(&live.registration, &serde_json::to_vec(&live.endpoint)?)?;
        let relay: Endpoint = live.endpoint.clone();
        let home = home.to_owned();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop_signal = stopped.clone();
        let relay_state = live.relay_state.clone();
        let cwd = live.cwd.clone();
        let task = std::thread::Builder::new()
            .name("angelos-codex-relay".into())
            .spawn(move || {
                run_relay(
                    relay_listener,
                    relay::RelayContext {
                        endpoint: &relay,
                        home: &home,
                        checkpoint: &checkpoint,
                        cwd: cwd.as_deref(),
                        relocate_thread: relocate_thread.as_deref(),
                        stopped: &stop_signal,
                        state: &relay_state,
                        permissions,
                    },
                )
            })?;
        live.relay = Some((stopped, task));
        diagnostics::event(
            "codex.session.ready",
            json!({"profile": live.registration.parent().map(diagnostics::profile), "thread": live.resume_thread}),
        );
        Ok(live)
    }

    pub(crate) fn confirm_checkout_move(&self) -> io::Result<()> {
        let Some(thread) = &self.resume_thread else {
            return Ok(());
        };
        let Some(cwd) = &self.cwd else {
            return Err(crate::i18n::io_message(
                io::ErrorKind::InvalidInput,
                "conversationFolderChanged",
            ));
        };
        let mut rpc = Rpc::connect(&self.endpoint)?;
        Self::verify_resume(&mut rpc, thread, cwd)
    }

    pub(crate) fn take_new_approvals(&self) -> Vec<&'static str> {
        self.relay_state
            .approvals
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .values_mut()
            .filter_map(Option::take)
            .collect()
    }

    pub fn terminal(&self) -> gpui_terminal::PtyCommand {
        terminal_command(
            &self.program,
            &self.token,
            &self.terminal_address,
            self.cwd.as_deref(),
            self.resume_thread.as_deref(),
        )
    }
}

fn terminal_command(
    program: &Path,
    token: &str,
    address: &str,
    cwd: Option<&Path>,
    resume_thread: Option<&str>,
) -> gpui_terminal::PtyCommand {
    // Angelos brackets clipboard pastes, so the TUI can show typed
    // characters immediately instead of waiting for a burst to end.
    let command = gpui_terminal::PtyCommand::new(program)
        .arg("-c")
        .arg("disable_paste_burst=true")
        .env(TOKEN_ENV, token)
        .arg("--remote")
        .arg(address)
        .arg("--remote-auth-token-env")
        .arg(TOKEN_ENV);
    let command = match cwd {
        Some(path) => command.cwd(crate::platform::terminal_directory(path)),
        None => command,
    };
    match resume_thread {
        Some(thread) => command.arg("resume").arg(thread),
        None => command,
    }
}

impl Drop for LiveSession {
    fn drop(&mut self) {
        diagnostics::event(
            "codex.session.stop",
            json!({"profile": self.registration.parent().map(diagnostics::profile), "server_pid": self.server.id()}),
        );
        if let Some((stopped, task)) = self.relay.take() {
            stopped.store(true, Ordering::Release);
            let _ = self.server.kill();
            let _ = task.join();
        } else {
            let _ = self.server.kill();
        }
        let _ = self.server.wait();
        if let Ok(bytes) = fs::read(&self.registration)
            && let Ok(endpoint) = serde_json::from_slice::<Endpoint>(&bytes)
            && endpoint.token_file == self.endpoint.token_file
        {
            let _ = fs::remove_file(&self.registration);
        }
    }
}

pub struct Conversation {
    pub id: String,
    pub title: String,
}

pub(crate) enum ConversationIdentity {
    Recorded(PathBuf),
    Bound {
        active: PathBuf,
        checkpoint: PathBuf,
    },
    Known(String),
}

impl ConversationIdentity {
    pub(crate) fn read(self) -> io::Result<Option<String>> {
        match self {
            Self::Recorded(path) => read_thread_id(&path),
            Self::Bound { active, checkpoint } => {
                let active = read_thread_id(&active)?;
                let checkpoint = read_thread_id(&checkpoint)?;
                Ok(active.filter(|thread| checkpoint.as_ref() == Some(thread)))
            }
            Self::Known(id) => Ok(Some(id)),
        }
    }
}

#[derive(Clone)]
pub(crate) enum ConversationTitleSource {
    Codex { binding: PathBuf, index: PathBuf },
    SessionMetadata { id: String, path: PathBuf },
}

#[derive(Default)]
pub(crate) struct ConversationTitle {
    stamp: Option<(String, SystemTime, u64)>,
    pub(crate) title: Option<String>,
}

#[derive(Default)]
pub(crate) struct ConversationTitleIndexes {
    indexes: HashMap<PathBuf, TitleIndex>,
}

struct TitleIndex {
    stamp: (SystemTime, u64),
    titles: HashMap<String, String>,
}

impl ConversationTitleIndexes {
    fn lookup(
        &mut self,
        path: &Path,
        stamp: (SystemTime, u64),
        thread: &str,
    ) -> io::Result<Option<String>> {
        if let Some(index) = self.indexes.get(path)
            && index.stamp == stamp
        {
            return Ok(index.titles.get(thread).cloned());
        }
        let titles = read_conversation_titles(path)?;
        let title = titles.get(thread).cloned();
        self.indexes
            .insert(path.to_owned(), TitleIndex { stamp, titles });
        Ok(title)
    }
}

impl ConversationTitleSource {
    pub(crate) fn refresh(
        &self,
        state: &mut ConversationTitle,
        indexes: &mut ConversationTitleIndexes,
    ) -> io::Result<()> {
        let (thread, path) = match self {
            Self::Codex { binding, index } => {
                let Some(thread) = read_thread_id(binding)? else {
                    *state = ConversationTitle::default();
                    return Ok(());
                };
                (thread, index)
            }
            Self::SessionMetadata { id, path } => (id.clone(), path),
        };
        let metadata = match fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                *state = ConversationTitle::default();
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let stamp = (thread, metadata.modified()?, metadata.len());
        if state.stamp.as_ref() != Some(&stamp) {
            let title = match self {
                Self::Codex { .. } => indexes.lookup(path, (stamp.1, stamp.2), &stamp.0)?,
                Self::SessionMetadata { id, .. } => {
                    #[derive(Deserialize)]
                    #[serde(rename_all = "camelCase")]
                    struct Metadata {
                        session_id: String,
                        title: Option<String>,
                    }
                    let metadata: Metadata = serde_json::from_reader(fs::File::open(path)?)?;
                    (metadata.session_id == *id)
                        .then_some(metadata.title)
                        .flatten()
                }
            };
            state.title = title.filter(|title| !title.trim().is_empty());
            state.stamp = Some(stamp);
        }
        Ok(())
    }
}

fn read_conversation_titles(index: &Path) -> io::Result<HashMap<String, String>> {
    let mut titles = HashMap::new();
    match fs::File::open(index) {
        Ok(file) => {
            for line in io::BufReader::new(file).lines() {
                let line = line?;
                if let Ok(row) = serde_json::from_str::<Value>(&line)
                    && let (Some(id), Some(title)) =
                        (row["id"].as_str(), row["thread_name"].as_str())
                {
                    titles.insert(id.to_owned(), title.to_owned());
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    Ok(titles)
}

pub fn list_conversations(home: &Path, checkout: Option<&Path>) -> io::Result<Vec<Conversation>> {
    let checkout = checkout.map(Path::canonicalize).transpose()?;
    let mut checkout_matches = HashMap::new();
    let titles = read_conversation_titles(&home.join("session_index.jsonl"))?;
    let mut directories = vec![home.join("sessions")];
    let mut conversations = Vec::new();
    let mut header = String::new();
    while let Some(directory) = directories.pop() {
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            let file_type = entry.file_type()?;
            if file_type.is_dir() {
                directories.push(entry.path());
                continue;
            }
            let filename = entry.file_name();
            if !file_type.is_file()
                || !filename
                    .to_str()
                    .is_some_and(|name| name.starts_with("rollout-") && name.ends_with(".jsonl"))
            {
                continue;
            }
            header.clear();
            let mut file = io::BufReader::new(fs::File::open(entry.path())?);
            if file.read_line(&mut header)? == 0 {
                continue;
            }
            let Ok(row) = serde_json::from_str::<Value>(&header) else {
                continue;
            };
            let metadata = &row["payload"];
            let (Some(id), Some(timestamp)) =
                (metadata["id"].as_str(), metadata["timestamp"].as_str())
            else {
                continue;
            };
            if row["type"] != "session_meta" || metadata["source"].get("subagent").is_some() {
                continue;
            }
            if let Some(checkout) = checkout.as_deref() {
                let Some(recorded) = metadata["cwd"].as_str() else {
                    continue;
                };
                let matches = match checkout_matches.get(recorded) {
                    Some(&matches) => matches,
                    None => {
                        let matches = thread_in_checkout(metadata, checkout);
                        checkout_matches.insert(recorded.to_owned(), matches);
                        matches
                    }
                };
                if !matches {
                    continue;
                }
            }
            conversations.push((
                timestamp.to_owned(),
                Conversation {
                    id: id.to_owned(),
                    title: titles
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| timestamp.to_owned()),
                },
            ));
        }
    }
    conversations.sort_unstable_by(|left, right| right.0.cmp(&left.0));
    let mut seen = HashSet::new();
    Ok(conversations
        .into_iter()
        .map(|(_, conversation)| conversation)
        .filter(|conversation| seen.insert(conversation.id.clone()))
        .collect())
}

fn read_thread_id(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(id) if !id.trim().is_empty() => Ok(Some(id.trim().to_owned())),
        Ok(_) => Err(crate::i18n::io_message(
            io::ErrorKind::InvalidData,
            "emptyConversationId",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

impl Endpoint {
    fn active_thread_path(&self) -> PathBuf {
        self.token_file.with_file_name(ACTIVE_THREAD)
    }

    fn activity_path(&self) -> PathBuf {
        self.token_file.with_file_name(ACTIVITY)
    }

    fn binding_lock(&self) -> io::Result<fs::File> {
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.token_file.with_file_name("binding.lock"))?;
        file.lock()?;
        Ok(file)
    }

    fn active_thread(&self) -> io::Result<String> {
        read_thread_id(&self.active_thread_path())?.ok_or_else(|| {
            crate::i18n::io_message(io::ErrorKind::Other, "codexConversationNotConfirmed")
        })
    }

    fn clear_binding(&self) -> io::Result<()> {
        match fs::remove_file(self.active_thread_path()) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

// A connection-scoped observation preserves which conversation the visible client
// selected, even if the server keeps other threads loaded.
fn checkpoint_path(home: &Path, checkout: Option<uuid::Uuid>) -> PathBuf {
    match checkout {
        Some(id) => home.join(format!("angelos-workspace-{id}")),
        None => home.join(LAST_THREAD),
    }
}

#[cfg(test)]
#[test]
fn turn_status_is_restored_by_conversation() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let first = Uuid::new_v4().to_string();
    let second = Uuid::new_v4().to_string();
    TurnStatus::Working.save(home.path(), &first);
    assert!(TurnStatus::restore(home.path(), &first) == Some(TurnStatus::Working));
    assert!(TurnStatus::restore(home.path(), &second).is_none());
    TurnStatus::Completed.save(home.path(), &first);
    assert!(TurnStatus::restore(home.path(), &first) == Some(TurnStatus::Completed));
    Ok(())
}

#[cfg(test)]
#[test]
fn workspace_checkpoints_and_checkout_identity_are_separate() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().canonicalize()?;
    let first = checkpoint_path(&root, Some(uuid::Uuid::new_v4()));
    let second = checkpoint_path(&root, Some(uuid::Uuid::new_v4()));
    assert_ne!(first, second);
    assert_ne!(first, checkpoint_path(&root, None));
    assert!(thread_in_checkout(&json!({"cwd": root}), &root));
    assert!(!thread_in_checkout(
        &json!({"cwd": root.join("missing")}),
        &root
    ));
    Ok(())
}

fn thread_in_checkout(thread: &Value, cwd: &Path) -> bool {
    thread["cwd"]
        .as_str()
        .map(Path::new)
        .and_then(|path| path.canonicalize().ok())
        .as_deref()
        == Some(cwd)
}

pub(crate) fn same_recorded_path(recorded: &str, expected: &Path) -> bool {
    #[cfg(windows)]
    {
        fn dos_path(path: &str) -> String {
            let path = path.replace('/', "\\");
            if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
                return format!(r"\\{unc}");
            }
            path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned()
        }
        Path::new(&dos_path(recorded)) == Path::new(&dos_path(&expected.to_string_lossy()))
    }
    #[cfg(not(windows))]
    {
        Path::new(recorded) == expected
    }
}

fn session_lock_path(home: &Path, chat: Option<Uuid>) -> PathBuf {
    match chat {
        Some(id) => home.join(format!("angelos-session-{id}.lock")),
        None => home.join("angelos-session.lock"),
    }
}

fn registration_path(home: &Path, chat: Option<Uuid>) -> PathBuf {
    match chat {
        Some(id) => home.join(format!("angelos-live-{id}.json")),
        None => home.join("angelos-live.json"),
    }
}

fn read_endpoint(path: &Path) -> io::Result<Endpoint> {
    let contents = fs::read(path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            io::Error::other(
                "A aba do agente está fechada. Abra a conversa no Angelos antes de enviar.",
            )
        } else {
            error
        }
    })?;
    Ok(serde_json::from_slice(&contents)?)
}

fn session_endpoint(home: &Path, chat: Option<Uuid>) -> io::Result<Endpoint> {
    let endpoint = read_endpoint(&registration_path(home, chat))?;
    if endpoint.workspace_session != chat {
        return Err(crate::i18n::io_message(
            io::ErrorKind::InvalidData,
            "profileSessionAlreadyOpen",
        ));
    }
    if endpoint.tracked {
        let owner = fs::OpenOptions::new()
            .write(true)
            .open(session_lock_path(home, chat))?;
        match owner.try_lock() {
            Err(fs::TryLockError::WouldBlock) => {}
            Err(error) => return Err(error.into()),
            Ok(()) => return Err(io::Error::other("Abra a conversa do agente no Angelos.")),
        }
    }
    Ok(endpoint)
}

fn account_endpoints(home: &Path) -> impl Iterator<Item = Endpoint> + '_ {
    let project_sessions = fs::read_dir(home).into_iter().flatten().filter_map(|item| {
        let name = item.ok()?.file_name();
        let id = name
            .to_str()?
            .strip_prefix("angelos-live-")?
            .strip_suffix(".json")?;
        Uuid::parse_str(id).ok().map(Some)
    });
    std::iter::once(None)
        .chain(project_sessions)
        .filter_map(|chat| session_endpoint(home, chat).ok())
}

fn account_endpoint(home: &Path) -> io::Result<Endpoint> {
    account_endpoints(home)
        .next()
        .ok_or_else(|| io::Error::other("Abra a conversa do agente no Angelos."))
}

pub(crate) fn account_session_open(home: &Path) -> bool {
    account_endpoints(home).next().is_some()
}

pub(crate) fn read_account_identity(
    home: &Path,
) -> io::Result<Option<crate::usage::AccountIdentity>> {
    if let Ok(endpoint) = account_endpoint(home)
        && let Ok(mut rpc) = Rpc::connect_until(&endpoint, Instant::now() + Duration::from_secs(2))
        && let Ok(identity) = account_identity(&mut rpc)
    {
        return Ok(identity);
    }
    with_profile_server(home, Duration::from_secs(8), account_identity)
}

fn account_identity(rpc: &mut Rpc<'_>) -> io::Result<Option<crate::usage::AccountIdentity>> {
    let response = rpc.call("account/read", json!({"refreshToken": false}))?;
    let account = &response["account"];
    if account["type"] != "chatgpt" {
        return Ok(None);
    }
    serde_json::from_value(account.clone())
        .map(Some)
        .map_err(io::Error::other)
}

pub(crate) fn read_rate_limits(home: &Path) -> io::Result<Value> {
    let endpoint = account_endpoint(home)?;
    let mut rpc = Rpc::connect_until(&endpoint, Instant::now() + Duration::from_secs(4))?;
    rpc.call("account/rateLimits/read", Value::Null)
}

pub(crate) fn read_inactive_profile_limits(home: &Path) -> io::Result<Value> {
    with_profile_server(home, Duration::from_secs(8), |rpc| {
        rpc.call("account/rateLimits/read", Value::Null)
    })
}

fn with_profile_server<T: Send + 'static>(
    home: &Path,
    timeout: Duration,
    action: impl FnOnce(&mut Rpc<'_>) -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    with_cancellable_profile_server(home, timeout, None, action)
}

fn with_cancellable_profile_server<T: Send + 'static>(
    home: &Path,
    timeout: Duration,
    cancelled: Option<&AtomicBool>,
    action: impl FnOnce(&mut Rpc<'_>) -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let mut command = codex::profile_command(&CodexAdapter.locate()?, home);
    command
        .args(["app-server", "--listen", "stdio://"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn()?;
    let result = (|| {
        #[cfg(windows)]
        let job = crate::platform::attach_kill_on_close_job(&child)?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("Entrada do Codex indisponível."))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("Saída do Codex indisponível."))?;
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("angelos-background-codex".into())
            .spawn(move || {
                let result =
                    Rpc::over_stdio(input, io::BufReader::new(output), Instant::now() + timeout)
                        .and_then(|mut rpc| action(&mut rpc));
                let _ = sender.send(result);
            })?;
        let deadline = Instant::now() + timeout;
        let result = loop {
            if cancelled.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                break Err(io::ErrorKind::Interrupted.into());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break Err(io::ErrorKind::TimedOut.into());
            }
            let wait = if cancelled.is_some() {
                remaining.min(Duration::from_millis(100))
            } else {
                remaining
            };
            match receiver.recv_timeout(wait) {
                Ok(result) => break result,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(error) => break Err(io::Error::other(error)),
            }
        };
        let _ = child.kill();
        let _ = child.wait();
        #[cfg(windows)]
        drop(job);
        let _ = worker.join();
        result
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}

pub(crate) struct CodexAutomaticWindow;

impl crate::automatic_window::Connector for CodexAutomaticWindow {
    fn policy(&self) -> crate::automatic_window::WindowPolicy {
        crate::automatic_window::WindowPolicy {
            short_minutes: 300,
            longer_minutes: 10_080,
        }
    }

    fn check(
        &self,
        home: &Path,
        check: crate::automatic_window::WindowCheck,
        deadline: u64,
    ) -> io::Result<crate::automatic_window::Outcome> {
        use crate::automatic_window::{Outcome, WindowCheck};
        if matches!(check, WindowCheck::Immediate(_)) {
            let profile = home.to_owned();
            return with_profile_server(home, Duration::from_secs(50), move |rpc| {
                run_window_check(rpc, &profile, check, deadline)
            });
        }
        let endpoint = account_endpoint(home)?;
        let mut rpc = Rpc::connect(&endpoint)?;
        let binding = endpoint.binding_lock()?;
        if let Some(active) = read_thread_id(&endpoint.active_thread_path())? {
            let state = rpc.call(
                "thread/read",
                json!({"threadId": active, "includeTurns": false}),
            )?;
            if state["thread"]["status"]["type"] == "active" {
                return Ok(Outcome::Busy);
            }
        } else if check == WindowCheck::Scheduled {
            return Ok(Outcome::Busy);
        }
        drop(binding);
        run_window_check(&mut rpc, home, check, deadline)
    }
}

fn run_window_check(
    rpc: &mut Rpc<'_>,
    home: &Path,
    check: crate::automatic_window::WindowCheck,
    deadline: u64,
) -> io::Result<crate::automatic_window::Outcome> {
    use crate::automatic_window::Connector;
    use crate::automatic_window::{self, Outcome};
    rpc.deadline = Instant::now() + Duration::from_secs(4);
    let response = rpc.call("account/rateLimits/read", Value::Null)?;
    let limits = response["rateLimitsByLimitId"]
        .get("codex")
        .unwrap_or(&response["rateLimits"]);
    if !limits.is_object() {
        return Ok(Outcome::Unconfirmed);
    }
    let windows = [&limits["primary"], &limits["secondary"]]
        .into_iter()
        .filter_map(|raw| serde_json::from_value(raw.clone()).ok());
    let now = crate::usage::now();
    let expiry = match automatic_window::assess(CodexAutomaticWindow.policy(), windows, check, now)
    {
        Ok(expiry) => expiry,
        Err(outcome) => return Ok(outcome),
    };
    if now >= deadline {
        return Ok(Outcome::Unconfirmed);
    }
    let attempt = (|| {
        let directory = tempfile::tempdir()?;
        rpc.deadline = Instant::now() + Duration::from_secs(10);
        let response = rpc.call(
            "thread/start",
            json!({
                "cwd": directory.path(),
                "ephemeral": true,
                "approvalPolicy": "never",
                "sandbox": "read-only",
                "developerInstructions": "Reply only with OK. Do not use tools or read any files."
            }),
        )?;
        let thread = response["thread"]["id"]
            .as_str()
            .ok_or_else(|| io::Error::other("O Codex não retornou a conversa temporária."))?;
        let result = (|| {
            if response["thread"]["ephemeral"] != true {
                let _ = rpc.call("thread/archive", json!({"threadId": thread}));
                return Err(io::Error::other(
                    "Esta versão do Codex não confirmou uma conversa efêmera.",
                ));
            }
            let now = crate::usage::now();
            if now >= deadline {
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "O horário da checagem passou.",
                ))
            } else if automatic_window::reserve(home, expiry, now)? {
                rpc.run_automatic_window_turn(thread)
                    .map(|()| Outcome::Completed)
            } else {
                Ok(Outcome::AlreadyAttempted)
            }
        })();
        rpc.deadline = Instant::now() + Duration::from_secs(2);
        let _ = rpc.call("thread/unsubscribe", json!({"threadId": thread}));
        rpc.deadline = Instant::now() + Duration::from_secs(4);
        let refreshed = codex::refresh_usage(home, true, |_| {
            rpc.call("account/rateLimits/read", Value::Null)
        });
        diagnostics::event(
            "usage.automatic_window.finished",
            json!({
                "profile": diagnostics::profile(home), "due_at": expiry,
                "turn_completed": matches!(&result, Ok(Outcome::Completed)), "usage_refreshed": refreshed.is_ok(),
            }),
        );
        result
    })();
    Ok(match attempt {
        Ok(outcome) => outcome,
        Err(error) => {
            diagnostics::event(
                "usage.automatic_window.turn_failed",
                json!({
                    "profile": diagnostics::profile(home),
                    "due_at": expiry,
                    "error_kind": format!("{:?}", error.kind()),
                }),
            );
            Outcome::Failed
        }
    })
}

pub(crate) fn usage_thread(home: &Path) -> Option<String> {
    let mut sessions = account_endpoints(home);
    let session = sessions.next()?;
    if sessions.next().is_some() {
        return None;
    }
    session.active_thread().ok()
}

pub(crate) fn project_usage_thread(home: &Path, chat: Uuid) -> Option<String> {
    session_endpoint(home, Some(chat))
        .ok()?
        .active_thread()
        .ok()
}

fn record_activity(endpoint: &Endpoint, event: &Value) {
    let activity = json!({
        "threadId": event["threadId"],
        "turnId": event["turn"]["id"],
        "status": event["turn"]["status"],
    });
    if let Err(error) =
        accounts::write_atomic(&endpoint.activity_path(), activity.to_string().as_bytes())
    {
        eprintln!("Atividade da sessão Codex: {error}");
    }
}

const QUEUE_WAIT: Duration = Duration::from_secs(40);
const REPLY_WAIT: Duration = Duration::from_secs(114);
const QUEUE_TICKET_TTL: Duration = QUEUE_WAIT
    .saturating_add(REPLY_WAIT)
    .saturating_add(Duration::from_secs(5));

struct QueueTicket(PathBuf);

impl Drop for QueueTicket {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn queue_directory(endpoint: &Endpoint) -> PathBuf {
    endpoint.token_file.with_file_name("delegation-queue")
}

fn queue_head(directory: &Path) -> io::Result<Option<PathBuf>> {
    let mut head: Option<(SystemTime, PathBuf)> = None;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let modified = metadata.modified()?;
        if modified.elapsed().is_ok_and(|age| age > QUEUE_TICKET_TTL) {
            let _ = fs::remove_file(entry.path());
            continue;
        }
        let key = (modified, entry.path());
        if head.as_ref().is_none_or(|current| &key < current) {
            head = Some(key);
        }
    }
    Ok(head.map(|(_, path)| path))
}

fn wait_to_send(
    endpoint: &Endpoint,
    rpc: &mut Rpc<'_>,
    thread: &str,
    binding: fs::File,
    control: Option<&crate::mcp::DelegationControl>,
) -> io::Result<(fs::File, QueueTicket)> {
    let directory = queue_directory(endpoint);
    fs::create_dir_all(&directory)?;
    let id = std::env::var(diagnostics::TRACE_ENV)
        .ok()
        .and_then(|id| Uuid::parse_str(&id).ok())
        .unwrap_or_else(Uuid::new_v4);
    let ticket = QueueTicket(directory.join(id.to_string()));
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&ticket.0)?;
    let deadline = Instant::now() + QUEUE_WAIT;
    let mut binding = binding;
    let mut announced = false;
    loop {
        if control.is_some_and(crate::mcp::DelegationControl::cancelled) {
            diagnostics::event("delegation.cancelled", json!({"thread": thread}));
            return Err(io::Error::other("Delegação cancelada antes do envio."));
        }
        if !endpoint
            .active_thread()
            .is_ok_and(|current| current == thread)
        {
            diagnostics::event(
                "delegation.queue_aborted",
                json!({"thread": thread, "reason":"conversation_changed"}),
            );
            return Err(io::Error::other(
                "A conversa de destino mudou enquanto a delegação aguardava.",
            ));
        }
        if Instant::now() >= deadline {
            diagnostics::event(
                "delegation.queue_aborted",
                json!({"thread": thread, "reason":"queue_timeout"}),
            );
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "A delegação excedeu o tempo de espera na fila.",
            ));
        }
        rpc.deadline = deadline.min(Instant::now() + Duration::from_secs(4));
        if queue_head(&directory)?.as_ref() == Some(&ticket.0) && !thread_is_active(rpc, thread)? {
            return Ok((binding, ticket));
        }
        if !announced {
            diagnostics::event("delegation.queued", json!({"thread": thread}));
            if let Some(control) = control {
                control.mark_queued();
            }
            announced = true;
        }
        drop(binding);
        std::thread::sleep(Duration::from_millis(500));
        binding = endpoint.binding_lock()?;
    }
}

pub(crate) struct Destination {
    endpoint: Endpoint,
    pub(crate) thread: String,
    profile: String,
}

impl Destination {
    pub(crate) fn context(&self) -> io::Result<Value> {
        let mut info =
            json!({"thread_id": self.thread, "workspace_session": self.endpoint.workspace_session});
        if let Some(checkout) = &self.endpoint.checkout {
            checkout.validate()?;
            let repo = crate::git::Repository::discover(&checkout.root)?;
            let rows = repo.checkouts()?;
            let row = rows
                .iter()
                .find(|row| row.path.canonicalize().as_ref().ok() == Some(&checkout.root))
                .ok_or_else(|| io::Error::other("Checkout indisponível."))?;
            info["repository"] = json!(
                rows.first()
                    .and_then(|row| row.path.file_name())
                    .and_then(|name| name.to_str())
            );
            info["branch"] = json!(
                row.branch
                    .as_deref()
                    .map(|branch| branch.trim_start_matches("refs/heads/"))
            );
            info["head"] = json!(row.head);
        }
        Ok(info)
    }

    pub(crate) fn check_workspace(&self, chat: Uuid, path: &Path) -> io::Result<()> {
        if self.endpoint.workspace_session != Some(chat)
            || self.endpoint.checkout.as_ref() != Some(&CheckoutIdentity::capture(path)?)
        {
            return Err(io::Error::other(
                "The live Codex conversation belongs to a different checkout or chat.",
            ));
        }
        Ok(())
    }

    pub(crate) fn check_thread(&self, expected: Option<&str>) -> io::Result<()> {
        if expected.is_some_and(|id| id != self.thread) {
            return Err(io::Error::other(
                "A conversa do agente mudou. Consulte list_agents novamente.",
            ));
        }
        Ok(())
    }

    pub(crate) fn capture(home: &Path, chat: Option<Uuid>) -> io::Result<Self> {
        let endpoint = session_endpoint(home, chat)?;
        let _binding = endpoint.binding_lock()?;
        let thread = endpoint.active_thread()?;
        Ok(Self {
            endpoint,
            thread,
            profile: diagnostics::profile(home).to_owned(),
        })
    }
}

pub(crate) fn send_to(
    destination: Destination,
    sender: &str,
    body: &str,
    control: Option<&crate::mcp::DelegationControl>,
) -> io::Result<Vec<String>> {
    let reply_deadline = Instant::now() + REPLY_WAIT;
    let Destination {
        endpoint,
        thread,
        profile,
    } = destination;
    diagnostics::event(
        "delegation.route",
        json!({"profile": profile, "thread": thread, "workspace_session": endpoint.workspace_session, "sender": sender, "message_bytes": body.len()}),
    );
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut rpc = Rpc::connect_until(&endpoint, deadline)?;
    let binding = endpoint.binding_lock()?;
    // Keep ownership of the queue until this exact turn completes. Codex can
    // acknowledge turn/start before thread/read reports that the thread is busy.
    let (binding, _ticket) = wait_to_send(&endpoint, &mut rpc, &thread, binding, control)?;
    if let Some(checkout) = &endpoint.checkout {
        checkout.validate()?;
        let response = rpc.call(
            "thread/read",
            json!({"threadId":thread,"includeTurns":false}),
        )?;
        if !thread_in_checkout(&response["thread"], &checkout.root) {
            return Err(io::Error::other(
                "A conversa de destino pertence a outro checkout.",
            ));
        }
    }
    if let Some(control) = control {
        control.begin_send().inspect_err(|_| {
            diagnostics::event("delegation.cancelled", json!({"thread": thread}))
        })?;
    }
    let turn = rpc.call("turn/start", json!({
        "threadId": thread,
        "input": [{"type":"text","text":format!("Mensagem de {sender} pelo Angelos:\n\n{body}"),"text_elements":[]}]
    }))?;
    drop(binding);
    rpc.deadline = reply_deadline;
    let turn_id = turn["turn"]["id"]
        .as_str()
        .ok_or_else(|| io::Error::other("Codex não retornou o ID do turno."))?;
    if let Some(control) = control {
        control.mark_running(turn_id);
    }
    diagnostics::event(
        "delegation.accepted",
        json!({"thread": thread, "turn": turn_id}),
    );
    // The visible TUI owns the event subscription. Read this exact turn's
    // history so a second client can collect the result independently.
    let mut interrupted_since = None::<Instant>;
    loop {
        let page = rpc.call(
            "thread/turns/list",
            json!({
                "threadId": thread, "limit": 8, "itemsView": "full"
            }),
        )?;
        if let Some(turn) = page["data"]
            .as_array()
            .and_then(|turns| turns.iter().find(|turn| turn["id"] == turn_id))
        {
            match turn["status"].as_str() {
                Some("completed") => {
                    let messages = turn["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|item| item["type"] == "agentMessage")
                        .filter_map(|item| item["text"].as_str().map(str::to_owned))
                        .collect();
                    diagnostics::event(
                        "delegation.completed",
                        json!({"thread": thread, "turn": turn_id}),
                    );
                    return Ok(messages);
                }
                Some("interrupted")
                    if !confirmed_interruption(&endpoint, &thread, turn_id)
                        && (interrupted_since.get_or_insert_with(Instant::now).elapsed()
                            < Duration::from_secs(2)
                            || thread_is_active(&mut rpc, &thread)?) => {}
                Some("failed" | "interrupted") => {
                    diagnostics::event(
                        "delegation.failed",
                        json!({"thread": thread, "turn": turn_id, "status": turn["status"]}),
                    );
                    return Err(io::Error::other(format!(
                        "O turno terminou com status {}: {}",
                        turn["status"], turn["error"]
                    )));
                }
                _ => interrupted_since = None,
            }
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

fn confirmed_interruption(endpoint: &Endpoint, thread: &str, turn_id: &str) -> bool {
    fs::read(endpoint.activity_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|activity| {
            activity["threadId"] == thread
                && activity["turnId"] == turn_id
                && activity["status"] == "interrupted"
        })
}

fn thread_is_active(rpc: &mut Rpc<'_>, thread: &str) -> io::Result<bool> {
    let state = rpc.call(
        "thread/read",
        json!({"threadId": thread, "includeTurns": false}),
    )?;
    Ok(state["thread"]["status"]["type"] == "active")
}
enum RpcTransport<'a> {
    Socket(Box<WebSocket<TcpStream>>),
    Stdio {
        input: Box<dyn Write + 'a>,
        output: Box<dyn BufRead + 'a>,
    },
}

struct Rpc<'a> {
    transport: RpcTransport<'a>,
    next_id: u64,
    deadline: Instant,
}

fn connect_relay_upstream(
    endpoint: &Endpoint,
    stopped: &AtomicBool,
) -> io::Result<WebSocket<TcpStream>> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match connect_socket(endpoint) {
            Ok(socket) => return Ok(socket),
            Err(_) if !stopped.load(Ordering::Acquire) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(60));
            }
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("Codex upstream WebSocket handshake: {error}"),
                ));
            }
        }
    }
}

fn connect_socket(endpoint: &Endpoint) -> io::Result<WebSocket<TcpStream>> {
    let address = endpoint
        .address
        .strip_prefix("ws://")
        .and_then(|address| address.parse::<std::net::SocketAddrV4>().ok())
        .filter(|address| address.ip().is_loopback())
        .ok_or_else(|| io::Error::other("Endereço local inválido."))?;
    let stream = TcpStream::connect_timeout(&address.into(), Duration::from_millis(300))?;
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    stream.set_write_timeout(Some(Duration::from_millis(500)))?;
    let mut request = endpoint
        .address
        .as_str()
        .into_client_request()
        .map_err(io::Error::other)?;
    let token = fs::read_to_string(&endpoint.token_file)?;
    request.headers_mut().insert(
        AUTHORIZATION,
        format!("Bearer {}", token.trim())
            .parse()
            .map_err(io::Error::other)?,
    );
    let (socket, _) = tungstenite::client(request, stream).map_err(io::Error::other)?;
    Ok(socket)
}

impl<'a> Rpc<'a> {
    fn run_automatic_window_turn(&mut self, thread: &str) -> io::Result<()> {
        self.deadline = Instant::now() + Duration::from_secs(25);
        self.next_id += 1;
        let request = self.next_id;
        self.write(json!({
            "jsonrpc": "2.0", "id": request, "method": "turn/start",
            "params": {"threadId": thread, "input": [{"type": "text", "text": "OK", "text_elements": []}]}
        }))?;
        let mut turn_id = None;
        let result = loop {
            let packet = match self.read() {
                Ok(packet) => packet,
                Err(error) => break Err(error),
            };
            if packet["id"] == request {
                if packet.get("error").is_some() {
                    break Err(io::Error::other("O Codex rejeitou o turno automático."));
                }
                turn_id = packet["result"]["turn"]["id"].as_str().map(str::to_owned);
            }
            if packet["method"] == "turn/completed" && packet["params"]["threadId"] == thread {
                break if packet["params"]["turn"]["status"] == "completed" {
                    Ok(())
                } else {
                    Err(io::Error::other("O turno automático não foi concluído."))
                };
            }
        };
        if result.is_err()
            && let Some(turn) = turn_id
        {
            self.deadline = Instant::now() + Duration::from_secs(2);
            let _ = self.call(
                "turn/interrupt",
                json!({"threadId": thread, "turnId": turn}),
            );
        }
        result
    }

    fn connect(endpoint: &Endpoint) -> io::Result<Self> {
        Self::connect_until(endpoint, Instant::now() + Duration::from_secs(2))
    }

    fn connect_until(endpoint: &Endpoint, deadline: Instant) -> io::Result<Self> {
        Self::initialize(
            RpcTransport::Socket(Box::new(connect_socket(endpoint)?)),
            deadline,
        )
    }

    fn over_stdio(
        input: impl Write + 'a,
        output: impl BufRead + 'a,
        deadline: Instant,
    ) -> io::Result<Self> {
        Self::initialize(
            RpcTransport::Stdio {
                input: Box::new(input),
                output: Box::new(output),
            },
            deadline,
        )
    }

    fn initialize(transport: RpcTransport<'a>, deadline: Instant) -> io::Result<Self> {
        let mut rpc = Self {
            transport,
            next_id: 0,
            deadline,
        };
        rpc.call(
            "initialize",
            json!({"clientInfo":{"name":"angelos","version":env!("CARGO_PKG_VERSION")}}),
        )?;
        rpc.write(json!({"jsonrpc":"2.0","method":"initialized"}))?;
        Ok(rpc)
    }

    fn write(&mut self, message: Value) -> io::Result<()> {
        match &mut self.transport {
            RpcTransport::Socket(socket) => socket
                .send(Message::Text(message.to_string().into()))
                .map_err(io::Error::other),
            RpcTransport::Stdio { input, .. } => {
                writeln!(input, "{message}")?;
                input.flush()
            }
        }
    }

    fn read(&mut self) -> io::Result<Value> {
        loop {
            if Instant::now() >= self.deadline {
                return Err(crate::i18n::io_message(
                    io::ErrorKind::TimedOut,
                    "codexResponseTimedOut",
                ));
            }
            let socket = match &mut self.transport {
                RpcTransport::Socket(socket) => socket,
                RpcTransport::Stdio { output, .. } => {
                    let mut line = String::new();
                    if output.read_line(&mut line)? == 0 {
                        return Err(crate::i18n::io_message(
                            io::ErrorKind::UnexpectedEof,
                            "codexBackgroundProcessEnded",
                        ));
                    }
                    if let Ok(packet) = serde_json::from_str(&line) {
                        return Ok(packet);
                    }
                    continue;
                }
            };
            match socket.read() {
                Ok(Message::Text(text)) => return Ok(serde_json::from_str(&text)?),
                Ok(Message::Close(_)) => {
                    return Err(crate::i18n::io_message(
                        io::ErrorKind::Other,
                        "codexSessionClosed",
                    ));
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(error))
                    if matches!(
                        error.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) => {}
                Err(error) => return Err(io::Error::other(error)),
            }
        }
    }

    fn call(&mut self, method: &str, params: Value) -> io::Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        self.write(json!({"jsonrpc":"2.0","method":method,"id":id,"params":params}))?;
        loop {
            let message = self.read()?;
            if message["id"] != id {
                continue;
            }
            if let Some(error) = message.get("error") {
                return Err(io::Error::other(format!("Codex {method}: {error}")));
            }
            return Ok(message["result"].clone());
        }
    }
}

#[cfg(test)]
mod tests;
#[test]
fn history_is_filtered_by_checkout() -> io::Result<()> {
    let data = tempfile::tempdir()?;
    let sessions = data.path().join("sessions");
    let first = data.path().join("first");
    let second = data.path().join("second");
    for path in [&sessions, &first, &second] {
        fs::create_dir(path)?;
    }
    let alternate_first = first.join("..").join("first");
    let missing = data.path().join("deleted");
    for (id, cwd, day) in [
        ("one", &first, "01"),
        ("two", &second, "01"),
        ("alias", &alternate_first, "02"),
        ("missing", &missing, "03"),
    ] {
        fs::write(
            sessions.join(format!("rollout-{id}.jsonl")),
            json!({
                "type": "session_meta",
                "payload": {"id": id, "cwd": cwd, "timestamp": format!("2026-01-{day}T00:00:00Z")}
            })
            .to_string(),
        )?;
    }
    let history = list_conversations(data.path(), Some(&first))?;
    assert_eq!(
        history
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        ["alias", "one"]
    );
    assert_eq!(list_conversations(data.path(), None)?.len(), 4);
    Ok(())
}

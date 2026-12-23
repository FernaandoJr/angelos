mod delivery;
mod history;
mod profile_usage;
mod protocol;
mod relay;
#[cfg(test)]
use relay::observe_approval;
use relay::run_relay;
mod account_handoff;

use crate::usage;
use account_handoff::is_quota_failure;
pub(crate) use account_handoff::{AccountContinuation, AccountHandoff, browser_sign_in};
use delivery::thread_is_active;
pub(crate) use delivery::{Destination, send_to};
pub(crate) use history::{
    ConversationHistory, ConversationIdentity, ConversationTitle, ConversationTitleIndexes,
    ConversationTitleSource, RolloutHistory,
};
#[cfg(test)]
use history::{list_conversations, read_conversation_titles};
#[cfg(test)]
use profile_usage::run_window_check;
pub(crate) use profile_usage::{
    CodexAutomaticWindow, account_session_open, project_usage_thread, read_account_identity,
    read_inactive_profile_limits, read_rate_limits, usage_thread,
};
use profile_usage::{with_cancellable_profile_server, with_profile_server};
use protocol::{Rpc, connect_relay_upstream};

use std::{
    collections::HashMap,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    git_dir: Option<PathBuf>,
}

impl CheckoutIdentity {
    pub(crate) fn capture(path: &Path) -> io::Result<Self> {
        let root = crate::projects::canonical_directory(path)?;
        let git_dir = crate::git::Repository::discover(&root)
            .ok()
            .map(|repo| repo.git_dir);
        Ok(Self { root, git_dir })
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

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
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
            .and_then(|()| accounts::write_json_atomic(&path, &self));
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
    unfinished_work: AtomicBool,
    turn_status: AtomicU8,
    quota_fallback: QuotaFallback,
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize, PartialEq, Eq)]
pub(crate) struct QuotaFailure {
    pub(crate) thread: String,
    pub(crate) completed_turn: u64,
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

    pub(crate) fn current_quota_failure(&self) -> Option<QuotaFailure> {
        self.relay_state.quota_fallback.failure.lock().ok()?.clone()
    }

    pub(crate) fn quota_witness(&self) -> Option<QuotaFailure> {
        let completed_turn = self.relay_state.completed_turn.load(Ordering::Acquire);
        if self.resume_thread.is_none() && completed_turn == 0 {
            return None;
        }
        let thread = self.relay_state.selected_thread.lock().ok()?.clone()?;
        Some(QuotaFailure {
            thread,
            completed_turn,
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
                if let Some((cwd, _, previous_paths)) = checkout
                    && !thread_in_checkout(&response["thread"], cwd)
                {
                    let old_cwd = response["thread"]["cwd"].as_str();
                    if read_thread_id(&checkpoint)?.as_ref() == Some(&id)
                        && previous_paths
                            .iter()
                            .any(|path| old_cwd.is_some_and(|old| same_recorded_path(old, path)))
                    {
                        relocate_thread = Some(id.clone());
                    } else {
                        return Err(crate::i18n::io_message(
                            io::ErrorKind::Other,
                            "codexConversationCheckoutUnavailable",
                        ));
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
        accounts::write_json_atomic(&live.registration, &live.endpoint)?;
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

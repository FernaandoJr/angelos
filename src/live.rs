use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, BufRead, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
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
        Some(home.join("angelos-turn-status").join(format!("{thread}.json")))
    }

    pub(crate) fn restore(home: &Path, thread: &str) -> Option<Self> {
        let bytes = fs::read(Self::storage_path(home, thread)?).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub(crate) fn save(self, home: &Path, thread: &str) {
        let Some(path) = Self::storage_path(home, thread) else {
            return;
        };
        let result = path.parent().map_or(Ok(()), crate::platform::create_data_dir)
            .and_then(|()| accounts::write_atomic(&path, &serde_json::to_vec(&self)?));
        if let Err(error) = result {
            diagnostics::event("agent.turn_status.save_failed", json!({"thread": thread, "error_kind": format!("{:?}", error.kind())}));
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

pub(crate) struct QuotaFailure {
    pub(crate) thread: String,
    completed_turn: u64,
}

pub struct LiveSession {
    quota_fallback: Arc<QuotaFallback>,
    pub(crate) checkout_guard: Option<crate::projects::ActivityGuard>,
    approvals: Arc<Approvals>,
    completed_turn: Arc<AtomicU64>,
    turn_status: Arc<AtomicU8>,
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
        self.quota_fallback.failure.lock().unwrap_or_else(|error| error.into_inner()).take()
    }

    pub(crate) fn account_fallback_stopped(&self) -> bool {
        self.relay.as_ref().is_some_and(|(stopped, _)| stopped.load(Ordering::Acquire))
    }

    pub(crate) fn stop_for_sign_in(&mut self) -> io::Result<bool> {
        let _binding = self.endpoint.binding_lock()?;
        if self.quota_fallback.turn_pending.load(Ordering::Acquire)
            || self.turn_status() == TurnStatus::Working
        {
            return Ok(false);
        }
        if let Some(thread) = read_thread_id(&self.endpoint.active_thread_path())? {
            let mut rpc = Rpc::connect(&self.endpoint)?;
            if thread_is_active(&mut rpc, &thread)? {
                return Ok(false);
            }
        }
        self.endpoint.clear_binding()?;
        if let Some((stopped, _)) = &self.relay {
            stopped.store(true, Ordering::Release);
        }
        Ok(true)
    }

    pub(crate) fn confirm_account_fallback(&self, email: &str) -> io::Result<()> {
        let mut rpc = Rpc::connect(&self.endpoint)?;
        if !account_identity(&mut rpc)?.is_some_and(|identity| identity.email.eq_ignore_ascii_case(email)) {
            return Err(crate::i18n::io_message(io::ErrorKind::Other, "projectChatFallbackUnavailable"));
        }
        self.confirm_checkout_move()?;
        let thread = self.resume_thread.as_deref().ok_or(io::ErrorKind::InvalidData)?;
        let home = self.registration.parent().ok_or(io::ErrorKind::InvalidData)?;
        let checkpoint = checkpoint_path(home, self.endpoint.workspace_session);
        if read_thread_id(&checkpoint)?.is_some_and(|saved| saved != thread) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        accounts::write_atomic(&checkpoint, thread.as_bytes())
    }

    pub(crate) fn prepare_account_fallback(&mut self, destination: &Path, failure: &QuotaFailure) -> io::Result<String> {
        let unavailable = || crate::i18n::io_message(io::ErrorKind::Other, "projectChatFallbackUnavailable");
        let source = self.registration.parent().ok_or_else(unavailable)?;
        let destination_identity = read_account_identity(destination)?.ok_or_else(unavailable)?;
        codex::refresh_usage(destination, true, read_inactive_profile_limits)?;
        let eligible = crate::usage::read(destination, None).limits.is_some_and(|limits| {
            let now = crate::usage::now();
            !limits.stale(now) && limits.windows().next().is_some()
                && limits.windows().all(|window| {
                    window.precise_used_percent.unwrap_or(f64::from(window.used_percent)) < 100.0
                })
        });
        if !eligible {
            return Err(unavailable());
        }

        let binding = self.endpoint.binding_lock()?;
        let thread = failure.thread.as_str();
        if self.endpoint.active_thread()? != thread
            || self.completed_turn.load(Ordering::Acquire) != failure.completed_turn
            || self.quota_fallback.turn_pending.load(Ordering::Acquire)
            || self.turn_status() == TurnStatus::Working
        {
            return Err(unavailable());
        }
        let mut rpc = Rpc::connect(&self.endpoint)?;
        let source_identity = account_identity(&mut rpc)?.ok_or_else(unavailable)?;
        if source_identity.email.eq_ignore_ascii_case(&destination_identity.email) {
            return Err(unavailable());
        }
        let result = rpc.call("thread/read", json!({"threadId": thread, "includeTurns": false}))?;
        let record = &result["thread"];
        if record["id"].as_str() != Some(thread)
            || !matches!(record["status"]["type"].as_str(), Some("idle" | "systemError"))
            || !self.cwd.as_deref().is_some_and(|cwd| thread_in_checkout(record, cwd))
        {
            return Err(unavailable());
        }
        let path = record["path"].as_str().map(Path::new).ok_or_else(unavailable)?;
        let expected_suffix = format!("-{thread}.jsonl");
        if !path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.ends_with(&expected_suffix)) {
            return Err(unavailable());
        }
        // Fence both the terminal relay and captured MCP destinations before stopping the writer.
        self.endpoint.clear_binding()?;
        if let Some((stopped, _)) = &self.relay {
            stopped.store(true, Ordering::Release);
        }
        self.server.kill()?;
        self.server.wait()?;
        drop(binding);
        copy_account_rollout(source, destination, path)?;
        Ok(destination_identity.email)
    }

    pub(crate) fn turn_status(&self) -> TurnStatus {
        match self.turn_status.load(Ordering::Relaxed) {
            value if value == TurnStatus::Working as u8 => TurnStatus::Working,
            value if value == TurnStatus::Completed as u8 => TurnStatus::Completed,
            _ => TurnStatus::Idle,
        }
    }

    pub(crate) fn conversation_identity(&self) -> Option<ConversationIdentity> {
        Some(ConversationIdentity::Bound {
            active: self.endpoint.active_thread_path(),
            checkpoint: checkpoint_path(self.registration.parent()?, self.endpoint.workspace_session),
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
            .map(|_| self.completed_turn.load(Ordering::Relaxed))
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
            io::Error::other(crate::i18n::UiError::with_arg("profileSessionLocked", "detail", error.to_string()))
        })?;
        let registration = registration_path(home, chat);
        if let Ok(previous) = read_endpoint(&registration)
            && !previous.tracked
            && Rpc::connect(&previous).is_ok()
        {
            return Err(crate::i18n::io_message(io::ErrorKind::Other, "profileSessionAlreadyOpen"));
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
            approvals: Arc::default(),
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
            completed_turn: Arc::new(AtomicU64::new(0)),
            turn_status: Arc::new(AtomicU8::new(TurnStatus::Idle as u8)),
            quota_fallback: Arc::default(),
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
                let response = rpc.call("thread/read", json!({"threadId":id,"includeTurns":false}))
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
                            return Err(crate::i18n::io_message(io::ErrorKind::Other, "codexConversationCheckoutUnavailable"));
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
                        return Err(crate::i18n::io_message(io::ErrorKind::Other, "codexChooseConversation"));
                    }
                }
            }
        };
        if let Some(thread) = &live.resume_thread {
            let status = TurnStatus::restore(home, thread).unwrap_or_default();
            live.turn_status.store(status as u8, Ordering::Relaxed);
        }
        accounts::write_atomic(&live.registration, &serde_json::to_vec(&live.endpoint)?)?;
        let relay: Endpoint = live.endpoint.clone();
        let home = home.to_owned();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop_signal = stopped.clone();
        let approvals = live.approvals.clone();
        let completed_turn = live.completed_turn.clone();
        let turn_status = live.turn_status.clone();
        let quota_fallback = live.quota_fallback.clone();
        let cwd = live.cwd.clone();
        let task = std::thread::Builder::new()
            .name("angelos-codex-relay".into())
            .spawn(move || {
                run_relay(
                    relay_listener,
                    &relay,
                    &home,
                    &checkpoint,
                    cwd.as_deref(),
                    relocate_thread.as_deref(),
                    &stop_signal,
                    &approvals,
                    &completed_turn,
                    &turn_status,
                    &quota_fallback,
                    permissions,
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
        let Some(thread) = &self.resume_thread else { return Ok(()) };
        let Some(cwd) = &self.cwd else {
            return Err(crate::i18n::io_message(io::ErrorKind::InvalidInput, "conversationFolderChanged"));
        };
        let mut rpc = Rpc::connect(&self.endpoint)?;
        let response = rpc.call("thread/resume", json!({
            "threadId": thread,
            "cwd": crate::platform::terminal_directory(cwd),
        }))?;
        if response["thread"]["id"].as_str() != Some(thread)
            || !thread_in_checkout(&response["thread"], cwd)
        {
            return Err(crate::i18n::io_message(io::ErrorKind::InvalidData, "conversationFolderChanged"));
        }
        Ok(())
    }

    pub(crate) fn take_new_approvals(&self) -> Vec<&'static str> {
        self.approvals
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

fn is_quota_failure(turn: &Value) -> bool {
    turn["status"] == "failed" && turn["error"]["codexErrorInfo"] == "usageLimitExceeded"
}

#[test]
fn account_fallback_requires_a_confirmed_quota_failure() {
    assert!(is_quota_failure(&json!({"status": "failed", "error": {"codexErrorInfo": "usageLimitExceeded"}})));
    assert!(!is_quota_failure(&json!({"status": "failed", "error": {"message": "usage limit exceeded"}})));
    assert!(!is_quota_failure(&json!({"status": "failed", "error": {"codexErrorInfo": "unauthorized"}})));
    assert!(!is_quota_failure(&json!({"status": "interrupted", "error": {"codexErrorInfo": "usageLimitExceeded"}})));
}

#[test]
fn account_fallback_copies_one_rollout_and_refuses_to_overwrite_history() -> io::Result<()> {
    let homes = tempfile::tempdir()?;
    let source = homes.path().join("source");
    let destination = homes.path().join("destination");
    let relative = Path::new("sessions/2026/12/17/rollout.jsonl");
    let rollout = source.join(relative);
    fs::create_dir_all(rollout.parent().unwrap())?;
    fs::create_dir(&destination)?;
    fs::write(&rollout, "original")?;
    copy_account_rollout(&source, &destination, &rollout)?;
    copy_account_rollout(&source, &destination, &rollout)?;
    let copied = destination.join(relative);
    assert_eq!(fs::read_to_string(&copied)?, "original");
    fs::write(&copied, "destination has newer history")?;
    assert_eq!(copy_account_rollout(&source, &destination, &rollout).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(copied)?, "destination has newer history");
    assert_eq!(fs::read_to_string(rollout)?, "original");
    Ok(())
}

fn copy_account_rollout(source: &Path, destination: &Path, rollout: &Path) -> io::Result<()> {
    use sha2::{Digest, Sha256};

    let sessions = source.join("sessions").canonicalize()?;
    let rollout = rollout.canonicalize()?;
    let relative = rollout.strip_prefix(sessions).map_err(io::Error::other)?;
    let root = destination.canonicalize()?;
    let target = root.join("sessions").join(relative);
    let parent = target.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut directory = root.clone();
    for part in parent.strip_prefix(&root).map_err(io::Error::other)?.components() {
        directory.push(part);
        crate::platform::create_data_dir(&directory)?;
        if directory.canonicalize()? != directory {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    let mut source = fs::File::open(rollout)?;
    let mut copy = tempfile::NamedTempFile::new_in(parent)?;
    io::copy(&mut source, copy.as_file_mut())?;
    copy.as_file().sync_all()?;
    if let Err(error) = copy.persist_noclobber(&target) {
        if error.error.kind() != io::ErrorKind::AlreadyExists
            || !fs::symlink_metadata(&target)?.is_file()
        {
            return Err(error.error);
        }
        let hash = |path: &Path| -> io::Result<_> {
            let mut digest = Sha256::new();
            io::copy(&mut fs::File::open(path)?, &mut digest)?;
            Ok(digest.finalize())
        };
        if hash(error.file.path())? != hash(&target)? {
            return Err(error.error);
        }
    }
    Ok(())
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
    Bound { active: PathBuf, checkpoint: PathBuf },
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

impl ConversationTitleSource {
    pub(crate) fn refresh(&self, state: &mut ConversationTitle) -> io::Result<()> {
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
                Self::Codex { .. } => read_conversation_titles(path)?.remove(&stamp.0),
                Self::SessionMetadata { id, .. } => {
                    #[derive(Deserialize)]
                    #[serde(rename_all = "camelCase")]
                    struct Metadata {
                        session_id: String,
                        title: Option<String>,
                    }
                    let metadata: Metadata = serde_json::from_reader(fs::File::open(path)?)?;
                    (metadata.session_id == *id).then_some(metadata.title).flatten()
                }
            };
            state.title = title.filter(|title| !title.trim().is_empty());
            state.stamp = Some(stamp);
        }
        Ok(())
    }
}

pub(crate) fn prepare_history_switch(
    home: &Path,
    target: &str,
    checkout: Option<&Path>,
) -> io::Result<bool> {
    let endpoint = session_endpoint(home, None)?;
    let _guard = endpoint.binding_lock()?;
    let current = endpoint.active_thread()?;
    if current == target {
        return Ok(false);
    }
    let mut rpc = Rpc::connect(&endpoint)?;
    if let Some(checkout) = checkout {
        let checkout = checkout.canonicalize()?;
        let response = rpc.call(
            "thread/read",
            json!({"threadId":target,"includeTurns":false}),
        )?;
        if !thread_in_checkout(&response["thread"], &checkout) {
            return Err(crate::i18n::io_message(io::ErrorKind::Other, "conversationOutsideProfile"));
        }
    }
    if thread_is_active(&mut rpc, &current)? {
        return Err(crate::i18n::io_message(
            io::ErrorKind::Other,
            "conversationSwitchTurnActive",
        ));
    }
    // Stop accepting new delegations before handing the profile to a new session.
    endpoint.clear_binding()?;
    Ok(true)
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
    let titles = read_conversation_titles(&home.join("session_index.jsonl"))?;
    let mut directories = vec![home.join("sessions")];
    let mut conversations = Vec::new();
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
            let file = fs::File::open(entry.path())?;
            let Some(line) = io::BufReader::new(file).lines().next().transpose()? else {
                continue;
            };
            let Ok(row) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let metadata = &row["payload"];
            if checkout
                .as_deref()
                .is_some_and(|path| !thread_in_checkout(metadata, path))
            {
                continue;
            }
            let (Some(id), Some(timestamp)) =
                (metadata["id"].as_str(), metadata["timestamp"].as_str())
            else {
                continue;
            };
            if row["type"] != "session_meta" || metadata["source"].get("subagent").is_some() {
                continue;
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

fn run_relay(
    listener: TcpListener,
    endpoint: &Endpoint,
    home: &Path,
    checkpoint: &Path,
    cwd: Option<&Path>,
    relocate_thread: Option<&str>,
    stopped: &AtomicBool,
    approvals: &Approvals,
    completed_turn: &AtomicU64,
    turn_status: &AtomicU8,
    quota_fallback: &QuotaFallback,
    permissions: CodexPermissions,
) {
    while !stopped.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Err(error) = relay_terminal(
                    stream,
                    endpoint,
                    home,
                    checkpoint,
                    cwd,
                    relocate_thread,
                    stopped,
                    approvals,
                    completed_turn,
                    turn_status,
                    quota_fallback,
                    permissions,
                ) && !stopped.load(Ordering::Acquire)
                {
                    diagnostics::event(
                        "codex.relay.error",
                        json!({
                            "profile": diagnostics::profile(home),
                            "chat": endpoint.workspace_session,
                            "kind": format!("{:?}", error.kind()),
                            "detail": error.to_string(),
                        }),
                    );
                }
                approvals
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clear();
                quota_fallback.turn_pending.store(false, Ordering::Release);
                quota_fallback.failure.lock().unwrap_or_else(|error| error.into_inner()).take();
                if let Err(error) = endpoint.clear_binding() {
                    eprintln!("Vínculo da conversa Codex: {error}");
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                eprintln!("Servidor local do terminal Codex: {error}");
                return;
            }
        }
    }
}

fn relay_terminal(
    stream: TcpStream,
    endpoint: &Endpoint,
    home: &Path,
    checkpoint_path: &Path,
    cwd: Option<&Path>,
    relocate_thread: Option<&str>,
    stopped: &AtomicBool,
    approvals: &Approvals,
    completed_turn: &AtomicU64,
    turn_status: &AtomicU8,
    quota_fallback: &QuotaFallback,
    permissions: CodexPermissions,
) -> io::Result<()> {
    let bearer = format!(
        "Bearer {}",
        fs::read_to_string(&endpoint.token_file)?.trim()
    );
    // The listener is polled, but the accepted stream must wait for the
    // complete handshake even on platforms that inherit nonblocking mode.
    stream.set_nonblocking(false)?;
    let handshake_timeout = Duration::from_secs(3);
    stream.set_read_timeout(Some(handshake_timeout))?;
    stream.set_write_timeout(Some(handshake_timeout))?;
    let mut terminal =
        tungstenite::accept_hdr(stream, move |request: &Request, response: Response| {
            if request
                .headers()
                .get(AUTHORIZATION)
                .and_then(|value| value.to_str().ok())
                == Some(bearer.as_str())
            {
                return Ok(response);
            }
            let mut error = ErrorResponse::new(None);
            *error.status_mut() = StatusCode::UNAUTHORIZED;
            Err(error)
        })
        .map_err(|error| io::Error::other(format!("Terminal WebSocket handshake: {error}")))?;
    let mut server = connect_relay_upstream(endpoint, stopped)?;
    for socket in [&terminal, &server] {
        socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(15)))?;
        socket.get_ref().set_nodelay(true)?;
    }

    let mut selection_requests = Vec::new();
    let mut selected: Option<TrackedThread> = None;
    let mut apply_launch_permissions = true;
    let mut checkpoint_id = None;
    let mut next_checkpoint = None;
    let mut pending_turn = None;
    while !stopped.load(Ordering::Acquire) {
        if let Some(mut message) = read_frame(&mut terminal)? {
            log_frame(home, "to_codex", &message);
            if let Some(mut request) = json_frame(&message)
                && matches!(
                    request["method"].as_str(),
                    Some("thread/start" | "thread/resume" | "thread/fork")
                )
                && let Some(id) = request.get("id")
            {
                let _guard = endpoint.binding_lock()?;
                endpoint.clear_binding()?;
                selection_requests.push(id.clone());
                // The TUI can supply its own defaults, and resume can inherit
                // an older policy. Apply the app's preset on the first selection.
                if apply_launch_permissions {
                    permissions.configure_thread(&mut request["params"]);
                }
                if let (Some(thread), Some(cwd)) = (relocate_thread, cwd)
                    && request["method"] == "thread/resume"
                    && request["params"]["threadId"] == thread
                {
                    request["params"]["cwd"] = json!(crate::platform::terminal_directory(cwd));
                }
                message = Message::Text(request.to_string().into());
            }
            let turn_request = json_frame(&message).filter(|packet| packet["method"] == "turn/start");
            let _turn_binding = if let Some(request) = turn_request {
                let binding = endpoint.binding_lock()?;
                pending_turn = request.get("id").cloned();
                quota_fallback.turn_pending.store(true, Ordering::Release);
                quota_fallback.failure.lock().unwrap_or_else(|error| error.into_inner()).take();
                Some(binding)
            } else {
                None
            };
            if stopped.load(Ordering::Acquire) || !forward_frame(&mut server, message)? {
                break;
            }
        }

        if let Some(message) = read_frame(&mut server)? {
            log_frame(home, "from_codex", &message);
            if let Some(response) = json_frame(&message) {
                if pending_turn.is_some() && pending_turn.as_ref() == response.get("id") {
                    pending_turn = None;
                    if response.get("error").is_some() {
                        quota_fallback.turn_pending.store(false, Ordering::Release);
                    }
                }
                crate::usage::observe_codex(home, &response);
                observe_approval(approvals, &response);
                if checkpoint_id.as_ref() == response.get("id") && checkpoint_id.is_some() {
                    checkpoint_id = None;
                    if let Some(thread) = selected.as_mut() {
                        thread.observe_rollout(&response["result"]["thread"]);
                        thread.checkpoint(&checkpoint_path)?;
                    }
                    continue;
                }
                if let Some(index) = selection_requests
                    .iter()
                    .position(|id| id == &response["id"])
                {
                    selection_requests.remove(index);
                    let record = &response["result"]["thread"];
                    if let Some(id) = record["id"].as_str()
                        && cwd.is_none_or(|cwd| thread_in_checkout(record, cwd))
                    {
                        if apply_launch_permissions {
                            apply_launch_permissions = false;
                            let result = &response["result"];
                            diagnostics::event("codex.permissions.applied", json!({
                                "profile": diagnostics::profile(home), "thread": id,
                                "requested_approval_policy": permissions.approval_policy,
                                "requested_sandbox": permissions.sandbox,
                                "approval_policy": result["approvalPolicy"].as_str(),
                                "sandbox": result["sandbox"]["type"].as_str(),
                            }));
                        }
                        if let Some(path) = record["path"]
                            .as_str()
                            .map(Path::new)
                            .filter(|path| path.is_file())
                            && let Err(error) = crate::usage::seed_tokens(home, id, path)
                        {
                            diagnostics::event(
                                "usage.history_failed",
                                json!({"profile": diagnostics::profile(home), "kind": format!("{:?}", error.kind())}),
                            );
                        }
                        let mut thread = TrackedThread {
                            id: id.to_owned(),
                            rollout: None,
                            checkpointed: false,
                        };
                        thread.observe_rollout(record);
                        thread.checkpoint(&checkpoint_path)?;
                        if selected.as_ref().is_none_or(|previous| previous.id != thread.id) {
                            let saved = TurnStatus::restore(home, &thread.id);
                            let status = record["turns"].as_array().and_then(|turns| turns.last())
                                .map(TurnStatus::from_turn)
                                .or(saved)
                                .unwrap_or_default();
                            if saved.unwrap_or_default() != status {
                                status.save(home, &thread.id);
                            }
                            turn_status.store(status as u8, Ordering::Relaxed);
                        }
                        selected = Some(thread);
                        next_checkpoint = None;
                    } else if record["id"].is_string() {
                        selected = None;
                        turn_status.store(TurnStatus::Idle as u8, Ordering::Relaxed);
                        checkpoint_id = None;
                        next_checkpoint = None;
                    }
                    if selection_requests.is_empty()
                        && let Some(thread) = &selected
                    {
                        let _guard = endpoint.binding_lock()?;
                        accounts::write_atomic(
                            &endpoint.active_thread_path(),
                            thread.id.as_bytes(),
                        )?;
                        record_activity(endpoint, &json!({"threadId":thread.id}));
                    }
                }
                if matches!(
                    response["method"].as_str(),
                    Some("turn/started" | "turn/completed")
                ) && let Some(thread) = &mut selected
                    && response["params"]["threadId"] == thread.id
                {
                    record_activity(endpoint, &response["params"]);
                    let status = if response["method"] == "turn/completed" {
                        let turn = &response["params"]["turn"];
                        let sequence = COMPLETED_TURN_SEQUENCE.fetch_add(1, Ordering::Relaxed) + 1;
                        completed_turn.store(sequence, Ordering::Release);
                        if is_quota_failure(turn) {
                            *quota_fallback.failure.lock().unwrap_or_else(|error| error.into_inner()) =
                                Some(QuotaFailure { thread: thread.id.clone(), completed_turn: sequence });
                        }
                        TurnStatus::from_turn(&response["params"]["turn"])
                    } else {
                        quota_fallback.failure.lock().unwrap_or_else(|error| error.into_inner()).take();
                        TurnStatus::Working
                    };
                    status.save(home, &thread.id);
                    turn_status.store(status as u8, Ordering::Relaxed);
                    quota_fallback.turn_pending.store(false, Ordering::Release);
                    thread.checkpoint(&checkpoint_path)?;
                    if !thread.checkpointed {
                        next_checkpoint = Some(Instant::now());
                    }
                }
            }
            if !forward_frame(&mut terminal, message)? {
                break;
            }
        }

        if selection_requests.is_empty()
            && checkpoint_id.is_none()
            && next_checkpoint.is_some_and(|deadline| Instant::now() >= deadline)
            && let Some(thread) = &selected
            && !thread.checkpointed
        {
            let id = json!(format!("angelos-checkpoint-{}", Uuid::new_v4()));
            let request = json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "thread/read",
                "params": { "threadId": thread.id, "includeTurns": false }
            });
            server
                .send(Message::Text(request.to_string().into()))
                .map_err(io::Error::other)?;
            checkpoint_id = Some(id);
            next_checkpoint = Some(Instant::now() + Duration::from_millis(350));
        }
    }
    Ok(())
}

struct TrackedThread {
    id: String,
    rollout: Option<PathBuf>,
    checkpointed: bool,
}

impl TrackedThread {
    fn observe_rollout(&mut self, record: &Value) {
        if record["id"] == self.id
            && let Some(path) = record["path"].as_str()
        {
            self.rollout = Some(PathBuf::from(path));
        }
    }

    fn checkpoint(&mut self, checkpoint_path: &Path) -> io::Result<()> {
        if !self.checkpointed && self.rollout.as_deref().is_some_and(Path::is_file) {
            accounts::write_atomic(checkpoint_path, self.id.as_bytes())?;
            self.checkpointed = true;
        }
        Ok(())
    }
}

fn observe_approval(pending: &Approvals, packet: &Value) {
    let kind = match packet["method"].as_str() {
        Some("item/commandExecution/requestApproval") => "approvalCommand",
        Some("item/fileChange/requestApproval") => "approvalFileChange",
        Some("item/permissions/requestApproval") => "approvalPermission",
        Some("serverRequest/resolved") => {
            let id = &packet["params"]["requestId"];
            if !id.is_null() {
                pending
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .remove(&id.to_string());
            }
            return;
        }
        _ => return,
    };
    if let Some(id) = packet
        .get("id")
        .filter(|id| id.is_number() || id.is_string())
    {
        pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entry(id.to_string())
            .or_insert(Some(kind));
    }
}

fn log_frame(home: &Path, direction: &str, frame: &Message) {
    let Some(packet) = json_frame(frame) else {
        return;
    };
    let params = &packet["params"];
    let thread = &packet["result"]["thread"];
    let turn = &params["turn"];
    diagnostics::event(
        "codex.protocol",
        json!({
            "direction": direction, "profile": diagnostics::profile(home),
            "method": packet["method"].as_str(), "rpc_id": packet["id"],
            "thread": params["threadId"].as_str().or_else(|| thread["id"].as_str()),
            "turn": params["turnId"].as_str().or_else(|| turn["id"].as_str()),
            "item": params["itemId"].as_str().or_else(|| params["item"]["id"].as_str()),
            "item_type": params["item"]["type"].as_str(),
            "mcp_server": params["item"]["server"].as_str(),
            "mcp_tool": params["item"]["tool"].as_str(),
            "status": turn["status"].as_str(),
            "rpc_error_code": packet["error"]["code"].as_i64(),
            "bytes": frame.len(),
        }),
    );
}

fn json_frame(message: &Message) -> Option<Value> {
    match message {
        Message::Text(text) => serde_json::from_str(text).ok(),
        _ => None,
    }
}

fn read_frame(socket: &mut WebSocket<TcpStream>) -> io::Result<Option<Message>> {
    match socket.read() {
        Ok(message) => Ok(Some(message)),
        Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
            Ok(Some(Message::Close(None)))
        }
        Err(tungstenite::Error::Io(error))
            if matches!(
                error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(io::Error::other(error)),
    }
}

fn forward_frame(socket: &mut WebSocket<TcpStream>, message: Message) -> io::Result<bool> {
    match message {
        Message::Close(close) => {
            let _ = socket.close(close);
            return Ok(false);
        }
        // Each socket handles control frames on its own WebSocket connection.
        Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
        message => socket.send(message).map_err(io::Error::other)?,
    }
    Ok(true)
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
        return Err(crate::i18n::io_message(io::ErrorKind::InvalidData, "profileSessionAlreadyOpen"));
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
        let id = name.to_str()?.strip_prefix("angelos-live-")?.strip_suffix(".json")?;
        Uuid::parse_str(id).ok().map(Some)
    });
    std::iter::once(None).chain(project_sessions).filter_map(|chat| session_endpoint(home, chat).ok())
}

fn account_endpoint(home: &Path) -> io::Result<Endpoint> {
    account_endpoints(home).next().ok_or_else(|| {
        io::Error::other("Abra a conversa do agente no Angelos.")
    })
}

pub(crate) fn account_session_open(home: &Path) -> bool {
    account_endpoints(home).next().is_some()
}

pub(crate) fn read_account_identity(home: &Path) -> io::Result<Option<crate::usage::AccountIdentity>> {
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
    serde_json::from_value(account.clone()).map(Some).map_err(io::Error::other)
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
            let wait = if cancelled.is_some() { remaining.min(Duration::from_millis(100)) } else { remaining };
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

fn browser_login_url(result: &Value) -> Option<&str> {
    let url = result["authUrl"].as_str()?;
    let uri = url.parse::<tungstenite::http::Uri>().ok()?;
    (result["type"] == "chatgpt"
        && uri.scheme_str() == Some("https")
        && uri.authority().is_some_and(|authority| authority.as_str() == "auth.openai.com")
        && uri.path() == "/oauth/authorize").then_some(url)
}

pub(crate) fn browser_sign_in(
    home: &Path,
    cancelled: &AtomicBool,
    browser: std::sync::mpsc::Sender<String>,
) -> io::Result<crate::usage::AccountIdentity> {
    let incomplete = || crate::i18n::io_message(io::ErrorKind::Other, "signInIncomplete");
    with_cancellable_profile_server(home, Duration::from_secs(180), Some(cancelled), move |rpc| {
        let result = rpc.call("account/login/start", json!({"type":"chatgpt"}))
            .map_err(|_| incomplete())?;
        let id = result["loginId"].as_str().ok_or_else(incomplete)?;
        let url = browser_login_url(&result).ok_or_else(incomplete)?;
        browser.send(url.to_owned()).map_err(|_| io::ErrorKind::Interrupted)?;
        loop {
            let packet = rpc.read()?;
            if packet["method"] == "account/login/completed" && packet["params"]["loginId"] == id {
                if packet["params"]["success"] != true {
                    return Err(incomplete());
                }
                return account_identity(rpc)?.ok_or_else(|| {
                    crate::i18n::io_message(io::ErrorKind::InvalidData, "codexSignInIdentityMissing")
                });
            }
        }
    })
}

#[test]
fn browser_login_only_opens_the_codex_authorization_endpoint() {
    for (url, accepted) in [
        ("https://auth.openai.com/oauth/authorize?state=fixture", true),
        ("https://auth.openai.com.evil.invalid/oauth/authorize", false),
        ("https://auth.openai.com@evil.invalid/oauth/authorize", false),
        ("http://auth.openai.com/oauth/authorize", false),
        ("https://auth.openai.com/other", false),
    ] {
        assert_eq!(browser_login_url(&json!({"type":"chatgpt","authUrl":url})).is_some(), accepted);
    }
}

#[test]
#[ignore = "requires the native Codex CLI on PATH"]
fn native_browser_sign_in_returns_a_url_and_can_be_cancelled() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let cancelled = AtomicBool::new(false);
    let (browser, urls) = std::sync::mpsc::channel();
    std::thread::scope(|scope| -> io::Result<()> {
        let login = scope.spawn(|| browser_sign_in(home.path(), &cancelled, browser));
        let url = urls.recv_timeout(Duration::from_secs(15));
        cancelled.store(true, Ordering::Release);
        let result = login.join().expect("Codex login worker");
        assert!(url.is_ok(), "Codex did not provide a browser URL");
        assert_eq!(result.err().map(|error| error.kind()), Some(io::ErrorKind::Interrupted));
        assert!(!home.path().join("auth.json").exists());
        Ok(())
    })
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
    session_endpoint(home, Some(chat)).ok()?.active_thread().ok()
}

pub fn activity_stamp(home: &Path, chat: Uuid) -> io::Result<SystemTime> {
    fs::metadata(session_endpoint(home, Some(chat))?.activity_path())?.modified()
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

pub fn chat_page(home: &Path, chat: Uuid, cursor: Option<(&str, &str)>) -> io::Result<(String, Value)> {
    let endpoint = session_endpoint(home, Some(chat))?;
    let thread = endpoint.active_thread()?;
    let mut params = json!({
        "threadId": thread,
        "limit": 24,
        "itemsView": "full",
        "sortDirection": "desc",
    });
    if let Some((expected_thread, cursor)) = cursor {
        if expected_thread != thread {
            return Err(crate::i18n::io_message(io::ErrorKind::Other, "conversationChangedReloadHistory"));
        }
        params["cursor"] = json!(cursor);
    }
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut rpc = Rpc::connect_until(&endpoint, deadline)?;
    let page = match rpc.call("thread/turns/list", params) {
        Ok(page) => page,
        Err(error) if cursor.is_none() && error.to_string().contains("is not materialized yet") => {
            json!({"data": [], "nextCursor": null})
        }
        Err(error) => return Err(error),
    };
    if endpoint.active_thread()? != thread {
        return Err(crate::i18n::io_message(io::ErrorKind::Other, "conversationChangedReloadHistory"));
    }
    Ok((thread, page))
}

const QUEUE_WAIT: Duration = Duration::from_secs(40);
const REPLY_WAIT: Duration = Duration::from_secs(114);
const QUEUE_TICKET_TTL: Duration = QUEUE_WAIT.saturating_add(REPLY_WAIT).saturating_add(Duration::from_secs(5));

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
        if modified
            .elapsed()
            .is_ok_and(|age| age > QUEUE_TICKET_TTL)
        {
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
            return Err(io::Error::other("The live Codex conversation belongs to a different checkout or chat."));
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

fn connect_relay_upstream(endpoint: &Endpoint, stopped: &AtomicBool) -> io::Result<WebSocket<TcpStream>> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match connect_socket(endpoint) {
            Ok(socket) => return Ok(socket),
            Err(_) if !stopped.load(Ordering::Acquire) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(60));
            }
            Err(error) => return Err(io::Error::new(error.kind(), format!("Codex upstream WebSocket handshake: {error}"))),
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
                    return Err(crate::i18n::io_message(io::ErrorKind::Other, "codexSessionClosed"));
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
mod tests {
    use super::*;

    #[test]
    fn relay_retries_upstream_when_the_first_connection_is_closed() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let token_file = home.path().join("token");
        fs::write(&token_file, "fixture")?;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let endpoint = Endpoint {
            address: format!("ws://{}", listener.local_addr()?),
            token_file,
            tracked: false,
            checkout: None,
            workspace_session: None,
        };
        let server = std::thread::spawn(move || -> io::Result<()> {
            drop(listener.accept()?.0);
            let (stream, _) = listener.accept()?;
            tungstenite::accept(stream).map_err(io::Error::other)?;
            Ok(())
        });
        let socket = connect_relay_upstream(&endpoint, &AtomicBool::new(false))?;
        drop(socket);
        server.join().expect("fixture server")?;
        Ok(())
    }

    #[test]
    fn codex_project_chats_hold_independent_locks_and_routes_for_one_profile() -> io::Result<()> {
        let profile = tempfile::tempdir()?;
        let home = profile.path();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let register = |chat, thread| -> io::Result<fs::File> {
            let lock = fs::File::create(session_lock_path(home, Some(chat)))?;
            lock.try_lock()?;
            let folder = home.join(chat.to_string());
            fs::create_dir(&folder)?;
            let endpoint = Endpoint {
                address: "ws://127.0.0.1:1".into(),
                token_file: folder.join("token"),
                tracked: true,
                checkout: None,
                workspace_session: Some(chat),
            };
            fs::write(endpoint.active_thread_path(), thread)?;
            fs::write(
                registration_path(home, Some(chat)),
                serde_json::to_vec(&endpoint)?,
            )?;
            Ok(lock)
        };

        let first_lock = register(first, "first")?;
        let _second_lock = register(second, "second")?;
        let duplicate = fs::OpenOptions::new()
            .write(true)
            .open(session_lock_path(home, Some(first)))?;
        assert!(matches!(duplicate.try_lock(), Err(fs::TryLockError::WouldBlock)));
        assert_eq!(Destination::capture(home, Some(first))?.thread, "first");
        assert_eq!(Destination::capture(home, Some(second))?.thread, "second");
        assert!(Destination::capture(home, None).is_err());
        assert!(account_session_open(home));
        assert_eq!(usage_thread(home), None);

        first_lock.unlock()?;
        assert!(Destination::capture(home, Some(first)).is_err());
        assert_eq!(Destination::capture(home, Some(second))?.thread, "second");
        assert_eq!(usage_thread(home).as_deref(), Some("second"));
        Ok(())
    }

    #[test]
    #[ignore = "requires a native Codex CLI and an authenticated test profile"]
    fn native_codex_runs_two_project_chats_with_one_profile() -> io::Result<()> {
        let home = PathBuf::from(std::env::var_os("ANGELOS_TEST_CODEX_PROFILE")
            .ok_or_else(|| io::Error::other("Set ANGELOS_TEST_CODEX_PROFILE"))?);
        let program = CodexAdapter.locate()?;
        let open = |root: &Path, id| -> io::Result<(LiveSession, Rpc<'static>)> {
            assert!(std::process::Command::new("git").args(["init", "-q"]).arg(root).status()?.success());
            let root = root.canonicalize()?;
            let session = LiveSession::start_with_thread(
                &program, &home, &[], None, Some((&root, id, &[])), AgentPermissionMode::Ask,
            )?;
            let relay = Endpoint {
                address: session.terminal_address.clone(),
                ..session.endpoint.clone()
            };
            let mut rpc = Rpc::connect(&relay)?;
            let response = rpc.call("thread/start", json!({
                "cwd": crate::platform::terminal_directory(&root), "approvalPolicy": "never", "sandbox": "read-only"
            }))?;
            let thread = response["thread"]["id"].as_str()
                .ok_or_else(|| io::Error::other("Codex did not return a thread ID"))?;
            assert_eq!(session.endpoint.active_thread()?, thread);
            Ok((session, rpc))
        };
        let first_root = tempfile::tempdir()?;
        let second_root = tempfile::tempdir()?;
        let first_id = Uuid::new_v4();
        let second_id = Uuid::new_v4();
        let (first, first_terminal) = open(first_root.path(), first_id)?;
        let (second, second_terminal) = open(second_root.path(), second_id)?;
        let a = Destination::capture(&home, Some(first_id))?;
        let b = Destination::capture(&home, Some(second_id))?;
        a.check_workspace(first_id, first_root.path())?;
        b.check_workspace(second_id, second_root.path())?;
        assert_ne!(a.thread, b.thread);
        let start = Arc::new(std::sync::Barrier::new(2));
        let turn = |destination, marker| {
            let start = start.clone();
            std::thread::spawn(move || {
                start.wait();
                let prompt = format!("Reply with exactly {marker}. Do not use tools.");
                let result = send_to(destination, "Angelos smoke test", &prompt, None)?;
                assert_eq!(result.concat().trim(), marker);
                Ok::<_, io::Error>(())
            })
        };
        let a = turn(a, "ANGELOS_FIRST_OK");
        let b = turn(b, "ANGELOS_SECOND_OK");
        let a = a.join().expect("first Codex turn");
        let b = b.join().expect("second Codex turn");
        let archive = |session: &LiveSession| -> io::Result<()> {
            let thread = session.endpoint.active_thread()?;
            Rpc::connect(&session.endpoint)?.call("thread/archive", json!({"threadId":thread}))?;
            Ok(())
        };
        let first_cleanup = archive(&first);
        drop(first_terminal);
        drop(first);
        assert!(Destination::capture(&home, Some(first_id)).is_err());
        assert!(Destination::capture(&home, Some(second_id)).is_ok());
        let second_cleanup = archive(&second);
        drop(second_terminal);
        drop(second);
        a?;
        b?;
        first_cleanup?;
        second_cleanup?;
        Ok(())
    }

    #[test]
    fn codex_launch_sets_permissions_on_the_server_and_in_the_thread() {
        let mut resume = json!({
            "threadId": "existing-thread", "cwd": "checkout", "model": "test-model",
            "approvalPolicy": "on-request", "permissions": {"id":"workspace"},
            "approvalsReviewer": "auto_review",
        });
        let yolo = CodexPermissions::for_mode(AgentPermissionMode::Yolo);
        yolo.configure_thread(&mut resume);
        assert_eq!(
            resume,
            json!({
                "threadId": "existing-thread", "cwd": "checkout", "model": "test-model",
                "approvalPolicy": "never", "sandbox": "danger-full-access",
            })
        );
        let mut command = std::process::Command::new("codex");
        yolo.configure_server(&mut command);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                "-c",
                r#"approval_policy="never""#,
                "-c",
                r#"sandbox_mode="danger-full-access""#
            ]
        );

        let ask = CodexPermissions::for_mode(AgentPermissionMode::Ask);
        ask.configure_thread(&mut resume);
        assert_eq!(resume["approvalPolicy"], "on-request");
        assert_eq!(resume["sandbox"], "read-only");
        assert_eq!(resume["approvalsReviewer"], "user");
        assert_eq!(resume["threadId"], "existing-thread");
        let mut command = std::process::Command::new("codex");
        ask.configure_server(&mut command);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                "-c",
                r#"approval_policy="on-request""#,
                "-c",
                r#"sandbox_mode="read-only""#,
                "-c",
                r#"approvals_reviewer="user""#
            ]
        );
    }

    #[test]
    fn inactive_usage_probe_only_reads_limits() -> io::Result<()> {
        let mut input = Vec::new();
        let output = br#"{"id":1,"result":{}}
{"method":"account/updated","params":{}}
{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":23}}}}
"#;
        let result = Rpc::over_stdio(
            &mut input,
            output.as_slice(),
            Instant::now() + Duration::from_secs(2),
        )?
        .call("account/rateLimits/read", Value::Null)?;
        assert_eq!(result["rateLimits"]["primary"]["usedPercent"], 23);
        let methods: Vec<Value> = input
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| serde_json::from_slice::<Value>(line).unwrap()["method"].clone())
            .collect();
        assert_eq!(
            methods,
            ["initialize", "initialized", "account/rateLimits/read"]
        );
        Ok(())
    }

    #[test]
    fn idle_window_sends_ok_in_an_ephemeral_background_thread() -> io::Result<()> {
        use crate::automatic_window::{Outcome, WindowCheck};

        let home = tempfile::tempdir()?;
        let now = crate::usage::now();
        let limits = json!({"rateLimits": {"primary": null, "secondary": null}});
        let responses = [
            json!({"id": 1, "result": {}}),
            json!({"id": 2, "result": limits}),
            json!({"id": 3, "result": {"thread": {"id": "temporary", "ephemeral": true}}}),
            json!({"id": 4, "result": {"turn": {"id": "reply"}}}),
            json!({"method": "turn/completed", "params": {"threadId": "temporary", "turn": {"status": "completed"}}}),
            json!({"id": 5, "result": {}}),
            json!({"id": 6, "result": limits}),
        ];
        let output = responses.map(|packet| packet.to_string()).join("\n");
        let mut input = Vec::new();
        let mut rpc = Rpc::over_stdio(
            &mut input,
            output.as_bytes(),
            Instant::now() + Duration::from_secs(2),
        )?;
        let outcome = run_window_check(
            &mut rpc,
            home.path(),
            WindowCheck::Immediate(now - 10),
            now + 60,
        )?;
        assert_eq!(outcome, Outcome::Completed);
        drop(rpc);

        let requests: Vec<Value> = input
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| serde_json::from_slice(line).unwrap())
            .collect();
        assert_eq!(requests[3]["method"], "thread/start");
        assert_eq!(requests[3]["params"]["ephemeral"], true);
        assert_eq!(requests[4]["method"], "turn/start");
        assert_eq!(requests[4]["params"]["threadId"], "temporary");
        assert_eq!(requests[4]["params"]["input"][0]["text"], "OK");
        assert_eq!(requests[5]["method"], "thread/unsubscribe");
        Ok(())
    }

    #[test]
    fn queue_ticket_cleanup_unblocks_the_next_delegation() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let first = QueueTicket(directory.path().join("1"));
        let second = QueueTicket(directory.path().join("2"));
        fs::File::create(&first.0)?;
        fs::File::create(&second.0)?;
        assert_eq!(queue_head(directory.path())?, Some(first.0.clone()));
        drop(first);
        assert_eq!(queue_head(directory.path())?, Some(second.0.clone()));
        fs::remove_file(&second.0)?;
        assert_eq!(queue_head(directory.path())?, None);
        Ok(())
    }

    #[test]
    fn approvals_surface_once_and_resolved_requests_are_cleared() {
        let pending = Approvals::default();
        let packet = json!({"method":"item/commandExecution/requestApproval","id":4});
        observe_approval(&pending, &packet);
        assert_eq!(
            pending.lock().unwrap().get_mut("4").and_then(Option::take),
            Some("approvalCommand")
        );
        observe_approval(&pending, &packet);
        assert_eq!(pending.lock().unwrap().get("4"), Some(&None));
        observe_approval(
            &pending,
            &json!({"method":"serverRequest/resolved","params":{"requestId":4}}),
        );
        assert!(pending.lock().unwrap().is_empty());
        observe_approval(
            &pending,
            &json!({"method":"item/fileChange/requestApproval"}),
        );
        assert!(pending.lock().unwrap().is_empty());
    }

    #[test]
    fn terminal_attaches_to_the_relay_and_resumes_the_saved_thread() {
        let program = Path::new(codex::PROGRAM);
        let fresh = format!("{:?}", terminal_command(program, "secret", "ws://127.0.0.1:9", None, None));
        assert!(fresh.contains("disable_paste_burst=true"));
        assert!(fresh.contains("--remote"));
        assert!(fresh.contains("ws://127.0.0.1:9"));
        assert!(fresh.contains("--remote-auth-token-env"));
        assert!(fresh.contains("ANGELOS_SESSION_TOKEN"));
        assert!(!fresh.contains("resume"));
        assert!(!fresh.contains("cwd: Some"));

        let resumed = format!(
            "{:?}",
            terminal_command(program, "secret", "ws://127.0.0.1:9", Some(Path::new("/work")), Some("thread-1"))
        );
        assert!(resumed.contains("\"resume\", \"thread-1\""));
        assert!(resumed.contains("cwd: Some(\"/work\")"));
    }

    #[test]
    fn blank_thread_keeps_previous_checkpoint_until_rollout_exists() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let marker = home.path().join(LAST_THREAD);
        let rollout = home.path().join("new.jsonl");
        fs::write(&marker, "previous-thread")?;
        let mut selected = TrackedThread {
            id: "new-thread".into(),
            rollout: None,
            checkpointed: false,
        };

        selected.observe_rollout(&json!({"id":"another-thread","path":&marker}));
        selected.checkpoint(&marker)?;
        assert_eq!(fs::read_to_string(&marker)?, "previous-thread");

        selected.observe_rollout(&json!({"id":"new-thread","path":&rollout}));
        selected.checkpoint(&marker)?;
        assert_eq!(fs::read_to_string(&marker)?, "previous-thread");

        fs::write(rollout, "{}")?;
        selected.checkpoint(&marker)?;
        assert_eq!(fs::read_to_string(&marker)?, "new-thread");
        Ok(())
    }
}
#[test]
fn history_is_filtered_by_checkout() -> io::Result<()> {
    let data = tempfile::tempdir()?;
    let sessions = data.path().join("sessions");
    let first = data.path().join("first");
    let second = data.path().join("second");
    for path in [&sessions, &first, &second] {
        fs::create_dir(path)?;
    }
    for (id, cwd) in [("one", &first), ("two", &second)] {
        fs::write(
            sessions.join(format!("rollout-{id}.jsonl")),
            json!({
                "type": "session_meta",
                "payload": {"id": id, "cwd": cwd, "timestamp": "2026-01-01T00:00:00Z"}
            })
            .to_string(),
        )?;
    }
    let history = list_conversations(data.path(), Some(&first))?;
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, "one");
    assert_eq!(list_conversations(data.path(), None)?.len(), 2);
    Ok(())
}

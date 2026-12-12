//! Live Claude Code sessions: delegation and activity without an app-server.
//!
//! Claude Code only exposes its TUI, so the Angelos desktop process (which owns
//! the PTY) cooperates with the CLI through files in a per-profile directory:
//!
//! * Claude runs hooks (`--settings`) that call `angelos agent hook claude`.
//!   Each hook appends a structured event to `events.jsonl`:
//!   `UserPromptSubmit` means busy, `Stop` means finished and carries the final
//!   assistant message.
//! * A delegating MCP process drops a request into `inbox/`. The desktop worker
//!   picks it up and the workspace pastes it into the PTY and presses Enter.
//! * Requests wait in `queue/` (FIFO tickets) until the session is idle.
//!
//! The directory sits inside the profile (mode 0700), next to the profile lock
//! that proves a session is open.

use std::{
    collections::VecDeque,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::{accounts, live::TurnStatus};

pub(super) const LIVE_DIR: &str = "angelos-claude-live";
/// Set in the PTY environment so hooks know where to record events.
pub(super) const LIVE_ENV: &str = "ANGELOS_CLAUDE_LIVE";
const LOCK: &str = "angelos-session.lock";
const EVENTS: &str = "events.jsonl";
const REGISTRATION: &str = "live.json";
/// A busy session with no hook activity for this long is treated as idle (the
/// Stop hook does not run when the user interrupts a turn).
const STALE_AFTER_MS: u64 = 180_000;
const HOOKED_EVENTS: [&str; 4] = ["SessionStart", "UserPromptSubmit", "PostToolUse", "Stop"];

pub(super) fn live_dir(home: &Path) -> PathBuf {
    home.join(LIVE_DIR)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

// ---------------------------------------------------------------- configuration

/// `--settings` content: the hooks that report turn state, and permission for
/// the Angelos MCP tools (the Codex session approves them the same way).
pub(super) fn settings_json(executable: &Path) -> Value {
    let hook = json!([{"hooks": [{"type": "command", "command": hook_command(executable)}]}]);
    let mut hooks = serde_json::Map::new();
    for event in HOOKED_EVENTS {
        hooks.insert(event.into(), hook.clone());
    }
    json!({"hooks": hooks, "permissions": {"allow": ["mcp__angelos"]}})
}

fn hook_command(executable: &Path) -> String {
    let path = executable.to_string_lossy();
    // Claude runs hook commands through a POSIX-style shell, also on Windows.
    #[cfg(windows)]
    let path = path.replace('\\', "/");
    format!("\"{path}\" agent hook {}", ProviderId::CLAUDE)
}

/// `--mcp-config` content: the Angelos MCP server with the same environment the
/// Codex session receives.
pub(super) fn mcp_config_json(executable: &Path, home: &Path) -> Value {
    json!({"mcpServers": {"angelos": {
        "type": "stdio",
        "command": executable,
        "args": ["agent", "serve"],
        "env": {"ANGELOS_AGENT": home},
    }}})
}

// ---------------------------------------------------------------------- events

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Event {
    pub ts: u64,
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Turns a hook's stdin payload into an event. Unknown events are ignored.
pub(super) fn parse_hook(input: &str, ts: u64) -> Option<Event> {
    let payload: Value = serde_json::from_str(input).ok()?;
    let name = payload["hook_event_name"].as_str()?;
    if !HOOKED_EVENTS.contains(&name) {
        return None;
    }
    let text = |key: &str| payload[key].as_str().map(str::to_owned);
    let message = (name == "Stop")
        .then(|| {
            text("last_assistant_message").or_else(|| {
                let transcript = fs::read_to_string(payload["transcript_path"].as_str()?).ok()?;
                last_assistant_text(&transcript)
            })
        })
        .flatten();
    Some(Event {
        ts,
        event: name.to_owned(),
        session_id: text("session_id"),
        prompt: if name == "UserPromptSubmit" {
            text("prompt")
        } else {
            None
        },
        message,
    })
}

/// The assistant text produced since the last real user prompt in a Claude
/// transcript (JSON lines). Tool results are user entries but not prompts.
pub(super) fn last_assistant_text(transcript: &str) -> Option<String> {
    let mut parts = Vec::new();
    for line in transcript.lines().rev() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let content = &entry["message"]["content"];
        match entry["type"].as_str() {
            Some("assistant") => {
                let text: Vec<&str> = content
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|block| block["type"] == "text")
                    .filter_map(|block| block["text"].as_str())
                    .collect();
                if !text.is_empty() {
                    parts.push(text.join("\n"));
                }
            }
            Some("user") => {
                let is_prompt = content.is_string()
                    || content
                        .as_array()
                        .is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "text"));
                if is_prompt {
                    break;
                }
            }
            _ => {}
        }
    }
    parts.reverse();
    let text = parts.join("\n\n");
    (!text.trim().is_empty()).then_some(text)
}

/// Appends a hook event to the session's log. Never fails the hook.
pub(super) fn record_hook(dir: &Path, input: &str, ts: u64) -> io::Result<()> {
    use std::io::Write;
    let Some(event) = parse_hook(input, ts) else {
        return Ok(());
    };
    let mut line = serde_json::to_vec(&event)?;
    line.push(b'\n');
    // One write call keeps concurrent hooks from interleaving their lines.
    fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(dir.join(EVENTS))?
        .write_all(&line)
}

/// Entry point of `angelos agent hook claude`.
pub(super) fn run_hook(input: &mut dyn io::Read) -> io::Result<()> {
    let Some(dir) = std::env::var_os(LIVE_ENV).map(PathBuf::from) else {
        return Ok(());
    };
    let mut text = String::new();
    input.read_to_string(&mut text)?;
    record_hook(&dir, &text, now_ms())
}

fn read_events(dir: &Path) -> Vec<Event> {
    fs::read_to_string(dir.join(EVENTS))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Activity {
    Idle,
    Busy,
}

pub(super) fn activity(events: &[Event], now: u64) -> Activity {
    let Some(marker) = events
        .iter()
        .rev()
        .find(|event| event.event != "PostToolUse")
    else {
        return Activity::Idle;
    };
    let last_activity = events.last().map_or(0, |event| event.ts);
    if marker.event == "UserPromptSubmit" && now.saturating_sub(last_activity) < STALE_AFTER_MS {
        Activity::Busy
    } else {
        Activity::Idle
    }
}

// ----------------------------------------------------------------- registration

#[derive(Deserialize, Serialize)]
struct Registration {
    conversation: String,
    checkout: Option<PathBuf>,
    workspace_session: Option<uuid::Uuid>,
}

fn read_registration(home: &Path) -> io::Result<Registration> {
    let bytes = fs::read(live_dir(home).join(REGISTRATION)).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            io::Error::other("Este perfil não tem uma sessão Claude Code aberta no Angelos.")
        } else {
            error
        }
    })?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// The profile lock is held for as long as the desktop session lives.
fn session_open(home: &Path) -> bool {
    let Ok(lock) = fs::OpenOptions::new().write(true).open(home.join(LOCK)) else {
        return false;
    };
    matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock))
}

// -------------------------------------------------------------- desktop session

const POLL: Duration = Duration::from_millis(150);

/// Desktop side of a live session: publishes the registration, hands inbox
/// requests to the workspace and tracks the turn state from hook events.
pub(super) struct LiveHost {
    dir: PathBuf,
    pending: Arc<Mutex<VecDeque<(String, String)>>>,
    busy: Arc<AtomicU8>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl LiveHost {
    pub(super) fn start(
        home: &Path,
        executable: &Path,
        conversation: &str,
        checkout: Option<(&Path, uuid::Uuid)>,
    ) -> io::Result<Self> {
        let dir = live_dir(home);
        let _ = fs::remove_dir_all(&dir);
        for sub in ["inbox", "queue", "withdrawn"] {
            crate::platform::create_data_dir(&dir.join(sub))?;
        }
        write_json(&dir.join("settings.json"), &settings_json(executable))?;
        write_json(&dir.join("mcp.json"), &mcp_config_json(executable, home))?;
        write_json(
            &dir.join(REGISTRATION),
            &Registration {
                conversation: conversation.to_owned(),
                checkout: checkout.map(|(path, _)| path.to_owned()),
                workspace_session: checkout.map(|(_, id)| id),
            },
        )?;
        let pending = Arc::new(Mutex::new(VecDeque::new()));
        let busy = Arc::new(AtomicU8::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = std::thread::Builder::new()
            .name("angelos-claude-live".into())
            .spawn({
                let (dir, pending, busy, stop) =
                    (dir.clone(), pending.clone(), busy.clone(), stop.clone());
                move || {
                    while !stop.load(Ordering::Acquire) {
                        drain_inbox(&dir, &pending);
                        let state = activity(&read_events(&dir), now_ms());
                        busy.store(u8::from(state == Activity::Busy), Ordering::Relaxed);
                        std::thread::sleep(POLL);
                    }
                }
            })?;
        Ok(Self {
            dir,
            pending,
            busy,
            stop,
            worker: Some(worker),
        })
    }

    pub(super) fn settings_path(&self) -> PathBuf {
        self.dir.join("settings.json")
    }

    pub(super) fn mcp_config_path(&self) -> PathBuf {
        self.dir.join("mcp.json")
    }

    pub(super) fn dir(&self) -> &Path {
        &self.dir
    }

    pub(super) fn turn_status(&self) -> TurnStatus {
        if self.busy.load(Ordering::Relaxed) == 1 {
            TurnStatus::Working
        } else {
            TurnStatus::Idle
        }
    }

    /// Delegated text still wanted by its sender, oldest first.
    pub(super) fn take_terminal_input(&self) -> Vec<String> {
        let taken: Vec<_> = self
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .drain(..)
            .collect();
        taken
            .into_iter()
            .filter(|(id, _)| {
                // A sender that gave up withdrew its request after the worker
                // had already queued it.
                let withdrawn = self.dir.join("withdrawn").join(id);
                let gone = withdrawn.exists();
                let _ = fs::remove_file(withdrawn);
                !gone
            })
            .map(|(_, text)| text)
            .collect()
    }
}

impl Drop for LiveHost {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    accounts::write_atomic(path, &serde_json::to_vec(value)?)
}

/// Moves requests from `inbox/` (oldest first) to the terminal queue.
fn drain_inbox(dir: &Path, pending: &Mutex<VecDeque<(String, String)>>) {
    let Ok(entries) = fs::read_dir(dir.join("inbox")) else {
        return;
    };
    let mut requests: Vec<_> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    requests.sort();
    for (_, path) in requests {
        let id = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default()
            .to_owned();
        let text = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|request| request["text"].as_str().map(str::to_owned));
        let _ = fs::remove_file(&path);
        if let Some(text) = text {
            pending
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push_back((id, text));
        }
    }
}

// ------------------------------------------------------------------ delegation

pub(super) struct ClaudeDelegation;

impl DelegationEndpoint for ClaudeDelegation {
    fn capture(&self, home: &Path) -> io::Result<Box<dyn DelegationTarget>> {
        if !session_open(home) {
            return Err(io::Error::other(
                "Este perfil não tem uma sessão Claude Code aberta no Angelos.",
            ));
        }
        let registration = read_registration(home)?;
        Ok(Box::new(ClaudeTarget {
            home: home.to_owned(),
            registration,
            timing: Timing::default(),
        }))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Timing {
    pub queue_wait: Duration,
    pub accept_wait: Duration,
    pub reply_wait: Duration,
    pub poll: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            queue_wait: Duration::from_secs(40),
            accept_wait: Duration::from_secs(20),
            reply_wait: Duration::from_secs(114),
            poll: Duration::from_millis(200),
        }
    }
}

pub(super) struct ClaudeTarget {
    home: PathBuf,
    registration: Registration,
    pub(super) timing: Timing,
}

impl ClaudeTarget {
    fn still_current(&self) -> bool {
        session_open(&self.home)
            && read_registration(&self.home)
                .is_ok_and(|current| current.conversation == self.registration.conversation)
    }
}

struct Ticket(PathBuf);

impl Drop for Ticket {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// The oldest live ticket; abandoned ones are swept.
fn queue_head(dir: &Path, max_age: Duration) -> io::Result<Option<PathBuf>> {
    let mut head: Option<(SystemTime, PathBuf)> = None;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(modified) = entry.metadata().and_then(|metadata| metadata.modified()) else {
            continue;
        };
        if modified.elapsed().is_ok_and(|age| age > max_age) {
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

impl DelegationTarget for ClaudeTarget {
    fn conversation(&self) -> &str {
        &self.registration.conversation
    }

    fn context(&self) -> io::Result<Value> {
        let mut info = json!({
            "thread_id": self.registration.conversation,
            "workspace_session": self.registration.workspace_session,
        });
        if let Some(path) = &self.registration.checkout {
            let path = path.canonicalize()?;
            let repo = crate::git::Repository::discover(&path)?;
            let rows = repo.checkouts()?;
            let row = rows
                .iter()
                .find(|row| row.path.canonicalize().as_ref().ok() == Some(&path))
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

    fn check_conversation(&self, expected: Option<&str>) -> io::Result<()> {
        if expected.is_some_and(|id| id != self.registration.conversation) {
            return Err(io::Error::other(
                "A conversa do agente mudou. Consulte list_agents novamente.",
            ));
        }
        Ok(())
    }

    fn send(
        self: Box<Self>,
        sender: &str,
        body: &str,
        control: Option<&crate::mcp::DelegationControl>,
    ) -> io::Result<Vec<String>> {
        let timing = self.timing;
        let dir = live_dir(&self.home);
        let reply_deadline = Instant::now() + timing.reply_wait;

        // FIFO ticket: the head waits for an idle session, the rest wait behind it.
        let queue = dir.join("queue");
        let ticket = Ticket(queue.join(uuid::Uuid::new_v4().to_string()));
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&ticket.0)?;
        let deadline = Instant::now() + timing.queue_wait;
        let mut queued = false;
        loop {
            if control.is_some_and(crate::mcp::DelegationControl::cancelled) {
                return Err(io::Error::other("Delegação cancelada antes do envio."));
            }
            if !self.still_current() {
                return Err(io::Error::other(
                    "A conversa de destino mudou enquanto a delegação aguardava.",
                ));
            }
            let first = queue_head(&queue, timing.queue_wait + Duration::from_secs(5))?
                .is_some_and(|head| head == ticket.0);
            if first && activity(&read_events(&dir), now_ms()) == Activity::Idle {
                break;
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "A delegação excedeu o tempo de espera na fila.",
                ));
            }
            if !queued {
                queued = true;
                if let Some(control) = control {
                    control.mark_queued();
                }
            }
            std::thread::sleep(timing.poll);
        }
        if let Some(control) = control {
            control.begin_send()?;
        }

        let baseline = read_events(&dir).len();
        let request = uuid::Uuid::new_v4().to_string();
        let text = format!("Mensagem de {sender} pelo Angelos:\n\n{body}");
        write_json(
            &dir.join("inbox").join(format!("{request}.json")),
            &json!({"text": text}),
        )?;

        // Accepted once Claude reports a new prompt; until then the text may
        // still be sitting in an unanswered dialog.
        let accept_deadline = Instant::now() + timing.accept_wait;
        let accepted = loop {
            let events = read_events(&dir);
            if let Some(index) = events
                .iter()
                .skip(baseline)
                .position(|event| event.event == "UserPromptSubmit")
            {
                break baseline + index;
            }
            if Instant::now() >= accept_deadline {
                let _ = fs::remove_file(dir.join("inbox").join(format!("{request}.json")));
                let _ = fs::write(dir.join("withdrawn").join(&request), "");
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "O Claude Code não aceitou a mensagem. Verifique se a sessão aguarda uma confirmação na tela.",
                ));
            }
            std::thread::sleep(timing.poll);
        };
        drop(ticket);
        if let Some(control) = control {
            control.mark_running(&request);
        }

        loop {
            let events = read_events(&dir);
            if let Some(stop) = events
                .iter()
                .skip(accepted + 1)
                .find(|event| event.event == "Stop")
            {
                return Ok(stop.message.clone().into_iter().collect());
            }
            if Instant::now() >= reply_deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "O Claude Code não terminou o turno a tempo; ele pode continuar trabalhando.",
                ));
            }
            if !self.still_current() {
                return Err(io::Error::other("A sessão do Claude Code foi encerrada."));
            }
            std::thread::sleep(timing.poll);
        }
    }
}

// -------------------------------------------------------------------- activity

pub(super) struct ClaudeActivity;

impl ActivityFeed for ClaudeActivity {
    fn stamp(&self, home: &Path) -> io::Result<SystemTime> {
        read_registration(home)?;
        fs::metadata(live_dir(home).join(EVENTS))
            .and_then(|metadata| metadata.modified())
            .or_else(|error| {
                if error.kind() == io::ErrorKind::NotFound {
                    // No hook has fired yet.
                    fs::metadata(live_dir(home).join(REGISTRATION))?.modified()
                } else {
                    Err(error)
                }
            })
    }

    fn load(&self, home: &Path) -> io::Result<Timeline> {
        let registration = read_registration(home)?;
        let events = read_events(&live_dir(home));
        crate::chat::timeline_from_turns(registration.conversation, turns(&events))
    }

    fn load_older(&self, _home: &Path, _conversation: &str, _cursor: &str) -> io::Result<Timeline> {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "A atividade do Claude Code não tem páginas anteriores.",
        ))
    }
}

/// Pairs each prompt with the Stop that ended it, in the shape the activity
/// view reads (a subset of the Codex turn format).
pub(super) fn turns(events: &[Event]) -> Vec<Value> {
    let mut turns = Vec::new();
    let mut open: Option<&Event> = None;
    let mut push = |prompt: &Event, stop: Option<&Event>| {
        let mut items = vec![json!({
            "type": "userMessage",
            "content": [{"type": "text", "text": prompt.prompt.clone().unwrap_or_default()}],
        })];
        if let Some(message) = stop.and_then(|stop| stop.message.clone()) {
            items.push(json!({"type": "agentMessage", "text": message}));
        }
        turns.push(json!({
            "id": prompt.ts.to_string(),
            "status": if stop.is_some() { "completed" } else { "inProgress" },
            "items": items,
        }));
    };
    for event in events {
        match event.event.as_str() {
            "UserPromptSubmit" => {
                if let Some(previous) = open.replace(event) {
                    push(previous, None);
                }
            }
            "Stop" => {
                if let Some(prompt) = open.take() {
                    push(prompt, Some(event));
                }
            }
            _ => {}
        }
    }
    if let Some(prompt) = open {
        push(prompt, None);
    }
    turns
}

#[cfg(test)]
mod tests;

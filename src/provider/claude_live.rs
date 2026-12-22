//! Observes native Claude Code sessions through Claude's lifecycle hooks.

use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{accounts, live::TurnStatus};

pub(super) const LIVE_ENV: &str = "ANGELOS_CLAUDE_LIVE";
const REGISTRATION: &str = "angelos-claude-active.json";
const SNAPSHOT: &str = "activity.json";
const MAX_HOOK_INPUT: u64 = 1024 * 1024;
const EVENTS: [&str; 6] = [
    "SessionStart",
    "UserPromptSubmit",
    "Stop",
    "StopFailure",
    "Interrupt",
    "SessionEnd",
];

fn settings_json(executable: &Path) -> Value {
    let hook = json!([{"hooks": [{"type": "command", "command": executable, "args": ["agent", "hook", "claude"], "timeout": 5}]}]);
    let hooks: serde_json::Map<_, _> = EVENTS
        .into_iter()
        .map(|event| (event.into(), hook.clone()))
        .collect();
    json!({"hooks": hooks, "permissions": {"allow": ["mcp__angelos"]}})
}

fn mcp_config_json(executable: &Path, home: &Path) -> Value {
    let mut config = json!({"mcpServers": {"angelos": {
        "type": "stdio",
        "command": executable,
        "args": ["agent", "serve"],
        "env": {"ANGELOS_AGENT": home},
    }}});
    if let Some(data) = crate::preview::data() {
        config["mcpServers"]["angelos"]["env"][crate::preview::CHILD_DATA_ENV] = json!(data);
    }
    config
}

#[derive(Deserialize)]
struct Hook {
    session_id: Uuid,
    cwd: PathBuf,
    #[serde(flatten)]
    event: HookEvent,
}

#[derive(Deserialize)]
#[serde(tag = "hook_event_name")]
enum HookEvent {
    SessionStart,
    UserPromptSubmit,
    Stop,
    StopFailure,
    Interrupt,
    SessionEnd,
    #[serde(other)]
    Other,
}

#[derive(Deserialize, Serialize)]
struct Activity {
    conversation: Uuid,
    cwd: PathBuf,
    binding: PathBuf,
    status: TurnStatus,
}

impl Activity {
    fn restore_status(home: &Path, conversation: Uuid) -> TurnStatus {
        match TurnStatus::restore(home, &conversation.to_string()) {
            Some(TurnStatus::Completed) => TurnStatus::Completed,
            _ => TurnStatus::Idle,
        }
    }

    fn apply(&mut self, home: &Path, hook: Hook) -> io::Result<bool> {
        if matches!(hook.event, HookEvent::SessionStart) {
            if hook.cwd.canonicalize()? != self.cwd {
                return Ok(false);
            }
            accounts::write_atomic(&self.binding, hook.session_id.to_string().as_bytes())?;
            if hook.session_id != self.conversation {
                self.conversation = hook.session_id;
                self.status = Self::restore_status(home, self.conversation);
            } else if self.status == TurnStatus::Working {
                self.status = TurnStatus::Idle;
            }
            return Ok(true);
        }
        if hook.session_id != self.conversation {
            return Ok(false);
        }
        let status = match hook.event {
            HookEvent::UserPromptSubmit => TurnStatus::Working,
            HookEvent::Stop if self.status == TurnStatus::Working => TurnStatus::Completed,
            HookEvent::StopFailure | HookEvent::Interrupt | HookEvent::SessionEnd
                if self.status == TurnStatus::Working =>
            {
                TurnStatus::Idle
            }
            _ => return Ok(false),
        };
        let changed = self.status != status;
        self.status = status;
        Ok(changed)
    }
}

fn read_snapshot(dir: &Path) -> io::Result<Activity> {
    Ok(serde_json::from_slice(&fs::read(dir.join(SNAPSHOT))?)?)
}

fn snapshot_lock(dir: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(dir.join("activity.lock"))
}

fn record_hook(dir: &Path, hook: Hook) -> io::Result<()> {
    // The desktop creates this lock in each live directory. A late hook never
    // recreates a directory or writes into a different launch's state.
    let lock = snapshot_lock(dir)?;
    lock.lock()?;
    let Some(home) = dir.parent() else {
        return Ok(());
    };
    if !active_dir(home).is_ok_and(|active| active == dir) {
        return Ok(());
    }
    let mut activity = read_snapshot(dir)?;
    let previous = (activity.conversation, activity.status);
    if activity.apply(home, hook)? {
        accounts::write_json_atomic(&dir.join(SNAPSHOT), &activity)?;
        let current = (activity.conversation, activity.status);
        if previous != current {
            current.1.save(home, &current.0.to_string());
        }
    }
    Ok(())
}

pub(super) fn run_hook(input: &mut dyn io::Read) -> io::Result<()> {
    let Some(dir) = std::env::var_os(LIVE_ENV).map(PathBuf::from) else {
        return Ok(());
    };
    let hook = serde_json::from_reader(input.take(MAX_HOOK_INPUT))?;
    record_hook(&dir, hook)
}

pub(super) struct LiveHost {
    directory: tempfile::TempDir,
    registration: PathBuf,
    status: Arc<AtomicU8>,
    stopped: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl LiveHost {
    pub(super) fn start(
        home: &Path,
        executable: &Path,
        conversation: Uuid,
        binding: PathBuf,
        cwd: &Path,
    ) -> io::Result<Self> {
        let directory = tempfile::Builder::new()
            .prefix("angelos-claude-")
            .tempdir_in(home)?;
        let dir = directory.path();
        let registration = home.join(REGISTRATION);
        let activity = Activity {
            conversation,
            cwd: cwd.canonicalize()?,
            binding,
            status: Activity::restore_status(home, conversation),
        };
        fs::File::create(dir.join("activity.lock"))?;
        accounts::write_json_atomic(&dir.join(SNAPSHOT), &activity)?;
        accounts::write_json_atomic(&dir.join("settings.json"), &settings_json(executable))?;
        accounts::write_json_atomic(&dir.join("mcp.json"), &mcp_config_json(executable, home))?;
        let status = Arc::new(AtomicU8::new(activity.status as u8));
        let stopped = Arc::new(AtomicBool::new(false));
        let worker = thread::Builder::new()
            .name("angelos-claude-activity".into())
            .spawn({
                let (dir, status, stopped) =
                    (dir.to_owned(), Arc::clone(&status), Arc::clone(&stopped));
                move || {
                    let mut previous = None;
                    while !stopped.load(Ordering::Acquire) {
                        if let Ok(lock) = snapshot_lock(&dir)
                            && lock.try_lock_shared().is_ok()
                        {
                            let stamp = fs::metadata(dir.join(SNAPSHOT))
                                .and_then(|metadata| metadata.modified())
                                .ok();
                            if stamp != previous
                                && let Ok(snapshot) = read_snapshot(&dir)
                            {
                                status.store(snapshot.status as u8, Ordering::Relaxed);
                                previous = stamp;
                            }
                            let _ = lock.unlock();
                        }
                        thread::park_timeout(Duration::from_millis(250));
                    }
                }
            })?;
        let host = Self {
            directory,
            registration,
            status,
            stopped,
            worker: Some(worker),
        };
        accounts::write_json_atomic(&host.registration, &host.dir())?;
        Ok(host)
    }

    pub(super) fn dir(&self) -> &Path {
        self.directory.path()
    }

    pub(super) fn settings_path(&self) -> PathBuf {
        self.dir().join("settings.json")
    }

    pub(super) fn mcp_config_path(&self) -> PathBuf {
        self.dir().join("mcp.json")
    }

    pub(super) fn turn_status(&self) -> TurnStatus {
        match self.status.load(Ordering::Relaxed) {
            value if value == TurnStatus::Working as u8 => TurnStatus::Working,
            value if value == TurnStatus::Completed as u8 => TurnStatus::Completed,
            _ => TurnStatus::Idle,
        }
    }
}

impl Drop for LiveHost {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
        let lock = snapshot_lock(self.dir());
        let _lock = lock.ok().filter(|lock| lock.lock().is_ok());
        let _ = fs::remove_file(&self.registration);
    }
}

fn active_dir(home: &Path) -> io::Result<PathBuf> {
    let dir: PathBuf = serde_json::from_slice(&fs::read(home.join(REGISTRATION))?)?;
    if dir.parent() != Some(home)
        || !dir
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("angelos-claude-"))
    {
        return Err(crate::i18n::io_message(
            io::ErrorKind::InvalidData,
            "claudeActivityFolderInvalid",
        ));
    }
    Ok(dir)
}

#[cfg(test)]
mod tests;

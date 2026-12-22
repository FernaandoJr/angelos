//! Experimental, explicitly addressed WhatsApp self-chat messages.

mod policy;
mod target;
mod transport;

use std::{
    future::pending,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use serde::{Deserialize, Serialize};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
};

use policy::{Seen, reply_text, unix_seconds};
use target::Binding;
pub(crate) use target::Selection;
pub(crate) use transport::Link;
use transport::{Request, Transport};

const DATABASE: &str = "session.sqlite3";
const REPLAY: &str = "seen.json";

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct Config {
    enabled: bool,
    linked: bool,
    binding: Option<Binding>,
}

#[derive(Clone, Default)]
pub(crate) struct Snapshot {
    pub(crate) enabled: bool,
    pub(crate) linked: bool,
    pub(crate) bound: Option<Selection>,
    pub(crate) branch: Option<String>,
    pub(crate) running: bool,
    pub(crate) changing: bool,
    pub(crate) link: Option<Link>,
    pub(crate) notice: Option<Notice>,
}

#[derive(Clone, Copy)]
pub(crate) enum Notice {
    Storage,
    Busy,
    Destination,
    Delivery,
    UnlinkOnPhone,
}

pub(crate) enum Command {
    Pair,
    Resume,
    Pause,
    Unlink,
    Bind(Selection),
    Unbind,
}

pub(crate) struct Bridge {
    actions: mpsc::Sender<Command>,
    stop: watch::Sender<bool>,
    finished: watch::Receiver<bool>,
}

impl Bridge {
    pub(crate) fn start(data: PathBuf) -> io::Result<(Self, watch::Receiver<Snapshot>)> {
        let (actions, commands) = mpsc::channel(8);
        let (status, snapshots) = watch::channel(Snapshot::default());
        let (stop, stopping) = watch::channel(false);
        let (finished, completion) = watch::channel(false);
        std::thread::Builder::new()
            .name("angelos-whatsapp".into())
            .spawn(move || {
                match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => {
                        runtime.block_on(Worker::run(data, commands, status, stopping));
                        runtime.shutdown_background();
                    }
                    Err(_) => {
                        record("runtime_failed");
                        status.send_modify(|snapshot| snapshot.link = Some(Link::Failed));
                    }
                }
                finished.send_replace(true);
            })?;
        Ok((
            Self {
                actions,
                stop,
                finished: completion,
            },
            snapshots,
        ))
    }

    pub(crate) fn command(&self, command: Command) -> bool {
        self.actions.try_send(command).is_ok()
    }

    pub(crate) fn shutdown(&self) -> impl Future<Output = ()> + use<> {
        self.stop.send_replace(true);
        let mut finished = self.finished.clone();
        async move {
            // Completion also wakes the desktop if the worker exits without publishing.
            let _ = finished.wait_for(|done| *done).await;
        }
    }
}

struct Turn {
    revoked: Arc<AtomicBool>,
    task: JoinHandle<(Request, io::Result<Option<String>>)>,
}

type TurnResult = Result<(Request, io::Result<Option<String>>), tokio::task::JoinError>;

struct Worker {
    data: PathBuf,
    directory: PathBuf,
    config: Config,
    seen: Seen,
    storage_invalid: bool,
    status: watch::Sender<Snapshot>,
    transport: Option<Transport>,
    turn: Option<Turn>,
}

impl Worker {
    async fn run(
        data: PathBuf,
        mut commands: mpsc::Receiver<Command>,
        status: watch::Sender<Snapshot>,
        mut stopping: watch::Receiver<bool>,
    ) {
        let directory = data.join("whatsapp");
        let config = load_config(&directory);
        let seen = Seen::load(&directory.join(REPLAY));
        let storage_invalid = config.is_err() || seen.is_err();
        let mut worker = Self {
            data,
            directory,
            config: config.unwrap_or_default(),
            seen: seen.unwrap_or_default(),
            storage_invalid,
            status,
            transport: None,
            turn: None,
        };
        worker.publish_config();
        if worker.storage_invalid {
            worker.notice(Some(Notice::Storage));
        } else if worker.config.enabled && worker.config.linked && !*stopping.borrow() {
            worker.connect(false).await;
        }
        loop {
            if *stopping.borrow() {
                break;
            }
            let (link, requests) = worker.transport.as_mut().map_or((None, None), |transport| {
                (Some(&mut transport.link), Some(&mut transport.requests))
            });
            tokio::select! {
                biased;
                _ = stopping.changed() => break,
                command = commands.recv() => match command {
                    Some(command) => worker.command(command).await,
                    None => break,
                },
                link = link_changed(link) => worker.link_changed(link).await,
                request = receive(requests) => match request {
                    Some(request) => worker.start_turn(request),
                    None => worker.link_changed(Link::Failed).await,
                },
                result = finish(worker.turn.as_mut()) => worker.complete_turn(result).await,
            }
        }
        worker.disconnect(false).await;
    }

    async fn command(&mut self, command: Command) {
        if self.storage_invalid && !matches!(command, Command::Unlink) {
            self.notice(Some(Notice::Storage));
            return;
        }
        self.status.send_modify(|snapshot| snapshot.changing = true);
        self.notice(None);
        match command {
            Command::Pair | Command::Resume => {
                if self.transport.is_none() {
                    let pair = matches!(command, Command::Pair);
                    if (pair || self.config.linked)
                        && self.save(Config {
                            enabled: true,
                            ..self.config.clone()
                        })
                    {
                        self.connect(pair).await;
                    }
                }
            }
            Command::Pause => {
                let next = Config {
                    enabled: false,
                    ..self.config.clone()
                };
                if !self.save(next) {
                    self.config.enabled = false;
                    self.publish_config();
                }
                self.disconnect(false).await;
            }
            Command::Unlink => {
                // Disable automatic reconnection before attempting a remote revocation.
                if !self.save(Config::default()) {
                    self.config.enabled = false;
                    self.publish_config();
                }
                let confirmed = self.disconnect(true).await;
                match clear_store(&self.directory) {
                    Ok(()) => {
                        self.config = Config::default();
                        self.seen = Seen::default();
                        self.storage_invalid = false;
                        self.publish_config();
                        if !confirmed {
                            self.notice(Some(Notice::UnlinkOnPhone));
                        }
                    }
                    Err(_) => {
                        self.storage_invalid = true;
                        self.notice(Some(Notice::Storage));
                    }
                }
            }
            Command::Bind(selection) => {
                let data = self.data.clone();
                match tokio::task::spawn_blocking(move || Binding::new(&data, selection)).await {
                    Ok(Ok(binding)) => {
                        self.revoke();
                        self.save(Config {
                            binding: Some(binding),
                            ..self.config.clone()
                        });
                    }
                    _ => self.notice(Some(Notice::Destination)),
                }
            }
            Command::Unbind => {
                self.revoke();
                self.save(Config {
                    binding: None,
                    ..self.config.clone()
                });
            }
        }
        self.status
            .send_modify(|snapshot| snapshot.changing = false);
    }

    async fn connect(&mut self, allow_qr: bool) {
        self.publish_link(Some(Link::Connecting));
        match Transport::start(&self.directory.join(DATABASE), allow_qr).await {
            Ok(transport) => self.transport = Some(transport),
            Err(_) => {
                record("connect_failed");
                self.publish_link(Some(Link::Failed));
            }
        }
    }

    async fn link_changed(&mut self, link: Link) {
        match link {
            Link::Ready(..) if !self.config.linked => {
                if !self.save(Config {
                    linked: true,
                    ..self.config.clone()
                }) {
                    self.disconnect(false).await;
                    return;
                }
            }
            Link::LoggedOut | Link::PairRequired => {
                self.save(Config::default());
                self.disconnect(false).await;
            }
            Link::Failed => {
                self.disconnect(false).await;
            }
            Link::Connecting => self.revoke(),
            _ => {}
        }
        self.publish_link(Some(link));
    }

    async fn disconnect(&mut self, unlink: bool) -> bool {
        self.revoke();
        self.publish_link(None);
        match self.transport.take() {
            Some(transport) => transport.stop(unlink).await,
            None => false,
        }
    }

    fn start_turn(&mut self, mut request: Request) {
        let Some(binding) = self
            .config
            .binding
            .clone()
            .filter(|_| self.config.enabled && self.config.linked)
        else {
            return;
        };
        if !self
            .transport
            .as_ref()
            .is_some_and(|transport| transport.same_connection(&request))
        {
            return;
        }
        if !self.reserve_turn(&request.id) {
            return;
        }
        let revoked = Arc::new(AtomicBool::new(false));
        let data = self.data.clone();
        let prompt = std::mem::take(&mut request.body);
        let task = tokio::task::spawn_blocking({
            let revoked = revoked.clone();
            move || {
                crate::diagnostics::correlated(uuid::Uuid::new_v4().to_string(), || {
                    let reply =
                        binding
                            .send(&data, &prompt, revoked.clone())
                            .and_then(|messages| {
                                if revoked.load(Ordering::Acquire) {
                                    return Ok(None);
                                }
                                binding.verify(&data)?;
                                Ok(reply_text(&messages))
                            });
                    (request, reply)
                })
            }
        });
        self.turn = Some(Turn { revoked, task });
        self.status.send_modify(|snapshot| {
            snapshot.running = true;
            snapshot.notice = None;
        });
    }

    fn reserve_turn(&mut self, id: &str) -> bool {
        match self
            .seen
            .remember(&self.directory.join(REPLAY), id, unix_seconds())
        {
            Ok(false) => false,
            Ok(true) if self.turn.is_none() => true,
            Ok(true) => {
                self.notice(Some(Notice::Busy));
                false
            }
            Err(_) => {
                self.notice(Some(Notice::Storage));
                false
            }
        }
    }

    async fn complete_turn(&mut self, result: TurnResult) {
        let revoked = self
            .turn
            .take()
            .is_none_or(|turn| turn.revoked.load(Ordering::Acquire));
        self.status.send_modify(|snapshot| snapshot.running = false);
        if revoked {
            record("turn_revoked");
            return;
        }
        match result {
            Ok((request, Ok(Some(reply)))) => {
                if let Some(transport) = &self.transport {
                    if transport.reply(&request, reply).await.is_ok() {
                        record("reply_sent");
                    } else {
                        self.notice(Some(Notice::Delivery));
                    }
                }
            }
            Ok((_, Ok(None))) => self.notice(Some(Notice::Delivery)),
            _ => self.notice(Some(Notice::Destination)),
        }
    }

    fn revoke(&self) {
        if let Some(turn) = &self.turn {
            turn.revoked.store(true, Ordering::Release);
        }
    }

    fn save(&mut self, next: Config) -> bool {
        if crate::platform::create_data_dir(&self.directory)
            .and_then(|()| {
                crate::accounts::write_json_atomic(&self.directory.join("config.json"), &next)
            })
            .is_err()
        {
            self.notice(Some(Notice::Storage));
            return false;
        }
        self.config = next;
        self.publish_config();
        true
    }

    fn publish_config(&self) {
        self.status.send_modify(|snapshot| {
            snapshot.enabled = self.config.enabled;
            snapshot.linked = self.config.linked;
            snapshot.bound = self
                .config
                .binding
                .as_ref()
                .map(|binding| binding.selection.clone());
            snapshot.branch = self
                .config
                .binding
                .as_ref()
                .map(|binding| binding.branch_label().to_owned());
        });
    }

    fn publish_link(&self, link: Option<Link>) {
        self.status.send_modify(|snapshot| snapshot.link = link);
    }

    fn notice(&self, notice: Option<Notice>) {
        if let Some(notice) = notice {
            record(match notice {
                Notice::Storage => "local_store_failed",
                Notice::Busy => "busy",
                Notice::Destination => "destination_failed",
                Notice::Delivery => "delivery_failed",
                Notice::UnlinkOnPhone => "unlink_unconfirmed",
            });
        }
        self.status.send_modify(|snapshot| snapshot.notice = notice);
    }
}

fn load_config(directory: &Path) -> io::Result<Config> {
    match std::fs::read(directory.join("config.json")) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if directory.join(DATABASE).try_exists()? {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "orphaned WhatsApp session",
                ));
            }
            Ok(Config::default())
        }
        Err(error) => Err(error),
    }
}

fn clear_store(directory: &Path) -> io::Result<()> {
    for name in [
        "config.json",
        DATABASE,
        "session.sqlite3-journal",
        "session.sqlite3-wal",
        "session.sqlite3-shm",
        REPLAY,
    ] {
        match std::fs::remove_file(directory.join(name)) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

async fn link_changed(link: Option<&mut watch::Receiver<Link>>) -> Link {
    let Some(link) = link else {
        return pending().await;
    };
    match link.changed().await {
        Ok(()) => link.borrow_and_update().clone(),
        Err(_) => Link::Failed,
    }
}

async fn receive(requests: Option<&mut mpsc::Receiver<Request>>) -> Option<Request> {
    match requests {
        Some(requests) => requests.recv().await,
        None => pending().await,
    }
}

async fn finish(turn: Option<&mut Turn>) -> TurnResult {
    match turn {
        Some(turn) => (&mut turn.task).await,
        None => pending().await,
    }
}

fn record(outcome: &'static str) {
    crate::diagnostics::event("whatsapp.gateway", serde_json::json!({"outcome": outcome}));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn disabled_desktop_never_creates_the_whatsapp_store() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let (service, mut snapshots) = Bridge::start(fixture.path().to_owned())?;
        snapshots.changed().await.map_err(io::Error::other)?;
        let snapshot = snapshots.borrow();
        assert!(!snapshot.enabled && !snapshot.linked && snapshot.link.is_none());
        drop(snapshot);
        service.shutdown().await;
        assert!(!fixture.path().join("whatsapp").exists());
        Ok(())
    }

    #[test]
    fn an_orphaned_session_stays_disabled_until_its_files_are_removed() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        std::fs::write(fixture.path().join(DATABASE), b"synthetic orphan")?;
        assert!(load_config(fixture.path()).is_err());
        clear_store(fixture.path())?;
        assert!(!load_config(fixture.path())?.enabled);
        Ok(())
    }

    #[tokio::test]
    async fn damaged_replay_ledger_requires_explicit_unlink_before_retry() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let directory = fixture.path().join("whatsapp");
        std::fs::create_dir(&directory)?;
        std::fs::write(directory.join(REPLAY), b"incomplete journal")?;
        let (service, mut snapshots) = Bridge::start(fixture.path().to_owned())?;
        snapshots
            .wait_for(|snapshot| matches!(snapshot.notice, Some(Notice::Storage)))
            .await
            .map_err(io::Error::other)?;
        assert!(service.command(Command::Pair));
        assert!(service.command(Command::Unlink));
        snapshots
            .wait_for(|snapshot| {
                !snapshot.changing && matches!(snapshot.notice, Some(Notice::UnlinkOnPhone))
            })
            .await
            .map_err(io::Error::other)?;
        service.shutdown().await;
        assert!(!directory.join(REPLAY).exists());
        assert!(!directory.join(DATABASE).exists());
        Ok(())
    }

    #[tokio::test]
    async fn pausing_discards_the_response_of_an_in_flight_turn() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let directory = fixture.path().join("whatsapp");
        std::fs::create_dir(&directory)?;
        let (status, output) = watch::channel(Snapshot {
            enabled: true,
            linked: true,
            running: true,
            ..Snapshot::default()
        });
        let (did_finish, result) = tokio::sync::oneshot::channel();
        let revoked = Arc::new(AtomicBool::new(false));
        let mut worker = Worker {
            data: fixture.path().to_owned(),
            directory,
            config: Config {
                enabled: true,
                linked: true,
                ..Config::default()
            },
            seen: Seen::default(),
            storage_invalid: false,
            status,
            transport: None,
            turn: Some(Turn {
                revoked: Arc::clone(&revoked),
                task: tokio::spawn(async move { result.await.expect("fixture completion") }),
            }),
        };
        assert!(!worker.reserve_turn("while-busy"));
        assert!(matches!(output.borrow().notice, Some(Notice::Busy)));
        worker.command(Command::Pause).await;
        assert!(revoked.load(Ordering::Acquire));
        assert!(!output.borrow().enabled);
        assert!(output.borrow().linked);
        assert!(output.borrow().running);
        assert!(!load_config(&worker.directory)?.enabled);
        assert!(
            did_finish
                .send((
                    Request {
                        id: "synthetic".into(),
                        body: String::new(),
                        connection: std::time::Instant::now(),
                        chat: "12025550100@s.whatsapp.net"
                            .parse()
                            .map_err(io::Error::other)?,
                    },
                    Ok(Some("Angelos\n\nlate reply".into()))
                ))
                .is_ok()
        );
        let result = finish(worker.turn.as_mut()).await;
        worker.complete_turn(result).await;
        assert!(!output.borrow().running);
        assert!(output.borrow().notice.is_none());
        assert!(!worker.reserve_turn("while-busy"));
        assert!(worker.reserve_turn("next-request"));
        Ok(())
    }
}

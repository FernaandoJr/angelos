//! Local host and client transport for persistent project terminals.

mod agent;
mod agent_client;

pub(crate) use agent::OpenAgent;
pub(crate) use agent_client::PreparedAgent;

use std::{
    collections::VecDeque,
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use gpui_terminal::{
    ConnectionState, GridSize, PtyCommand, PtyTransport, Terminal, TerminalBuilder, TerminalSink,
    Transport,
};
use interprocess::TryClone;
use interprocess::local_socket::traits::{ListenerExt as _, Stream as _};
use interprocess::local_socket::{
    GenericFilePath, GenericNamespaced, ListenerNonblockingMode, ListenerOptions,
    Stream as LocalSocketStream, ToFsName, ToNsName,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub(crate) const PROTOCOL_VERSION: u16 = 2;
const ENDPOINT_FILE: &str = "terminal-host-v2.json";
const HOST_BIN_DIRECTORY: &str = "terminal-host-bin";
const MAX_MESSAGE: u64 = 9 * 1024 * 1024;
const HOST_RUNNING: u8 = 0;
const HOST_STOPPING: u8 = 1;
const HOST_STOPPED: u8 = 2;
const EXITED_SESSION_RETENTION: Duration = Duration::from_secs(60);

pub(crate) type SessionId = Uuid;

#[derive(Clone, Copy)]
pub(crate) struct Launch {
    pub(crate) project: Option<Uuid>,
    pub(crate) id: SessionId,
    pub(crate) restore: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct SessionDescriptor {
    pub(crate) session_id: SessionId,
    pub(crate) profile_id: String,
    pub(crate) project_id: Option<Uuid>,
    pub(crate) chat_id: Option<Uuid>,
    pub(crate) working_directory: String,
    pub(crate) shell: String,
    pub(crate) rows: u16,
    pub(crate) columns: u16,
    pub(crate) host_generation: Uuid,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct CommandSpec {
    pub(crate) program: String,
    pub(crate) args: Vec<String>,
    pub(crate) working_directory: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Request {
    HostStatus,
    ListSessions,
    CreateSession {
        descriptor: SessionDescriptor,
        command: CommandSpec,
    },
    OpenAgent(agent::OpenAgent),
    ReattachAgent {
        agent: agent::OpenAgent,
        instance: Uuid,
    },
    RotateAgent {
        source: agent::OpenAgent,
        instance: Uuid,
        candidates: Vec<String>,
        failure: crate::live::QuotaFailure,
        policy: crate::account_rotation::Policy,
    },
    AgentStatus {
        session_id: SessionId,
    },
    CancelAgentOpen {
        session_id: SessionId,
        instance: Uuid,
    },
    StopAgentForSignIn {
        session_id: SessionId,
    },
    StopAgent {
        agent: agent::OpenAgent,
        instance: Uuid,
    },
    AttachSession {
        session_id: SessionId,
    },
    ResumeSession {
        session_id: SessionId,
        instance: Uuid,
        next_sequence: u64,
    },
    Input {
        session_id: SessionId,
        bytes: Vec<u8>,
    },
    Resize {
        session_id: SessionId,
        rows: u16,
        columns: u16,
    },
    CloseSession {
        session_id: SessionId,
    },
    ShutdownHost,
    Detach,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Event {
    HostReady {
        generation: Uuid,
    },
    Sessions {
        sessions: Vec<SessionDescriptor>,
    },
    AgentOpened {
        descriptor: SessionDescriptor,
        worktree: Option<Uuid>,
        #[serde(default)]
        instance: Option<Uuid>,
    },
    AgentRotationFailed {
        source_stopped: bool,
        conflict: bool,
    },
    AgentStatus(agent::AgentStatus),
    AgentStoppedForSignIn {
        stopped: bool,
    },
    AgentStopped,
    SessionCreated {
        descriptor: SessionDescriptor,
    },
    SessionOutput {
        session_id: SessionId,
        sequence: u64,
        bytes: Vec<u8>,
    },
    Replay {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instance: Option<Uuid>,
        chunks: Vec<OutputChunk>,
    },
    SessionExit {
        session_id: SessionId,
        code: Option<i32>,
    },
    Error {
        code: ErrorCode,
        detail: String,
    },
    ShutdownAccepted,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ErrorCode {
    Unauthorized,
    UnsupportedVersion,
    InvalidRequest,
    UnknownSession,
    SessionBusy,
    StaleGeneration,
    ReplayUnavailable,
    HostUnavailable,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct Envelope<T> {
    pub(crate) version: u16,
    pub(crate) request_id: Uuid,
    pub(crate) capability: String,
    pub(crate) body: T,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct HostEndpoint {
    address: String,
    capability: String,
    generation: Uuid,
}

struct HostSession {
    instance: Uuid,
    descriptor: SessionDescriptor,
    terminal: Terminal<PtyTransport>,
    replay: ReplayBuffer,
    subscriber: Option<Subscriber>,
    exited_at: Option<Instant>,
    _activity: Option<crate::projects::ActivityGuard>,
    agent: Option<agent::HostedAgent>,
}

type Sessions = Arc<Mutex<std::collections::HashMap<SessionId, HostSession>>>;

#[derive(Clone)]
struct Subscriber {
    id: Uuid,
    events: mpsc::SyncSender<Event>,
    lagged: Arc<AtomicBool>,
}

impl HostSession {
    fn publish(&mut self, event: Event) {
        if let Some(subscriber) = &self.subscriber
            && subscriber.events.try_send(event).is_err()
        {
            subscriber.lagged.store(true, Ordering::Release);
        }
    }

    fn owned_by(&self, client: Uuid) -> bool {
        self.subscriber
            .as_ref()
            .is_some_and(|subscriber| subscriber.id == client)
    }
}

pub(crate) struct HostTransport {
    requests: mpsc::SyncSender<Request>,
    session_id: SessionId,
    exited: Arc<AtomicBool>,
    closing: Arc<AtomicBool>,
}

impl HostTransport {
    pub(crate) fn spawn(
        launch: Launch,
        command: PtyCommand,
        sink: TerminalSink,
    ) -> io::Result<Self> {
        Self::spawn_worker(
            launch.id,
            launch.restore,
            sink,
            move |sink, exited, closing, pending| {
                Self::connect(launch, &command, sink, exited, closing, pending)
            },
        )
    }

    fn spawn_worker(
        session_id: SessionId,
        restore: bool,
        sink: TerminalSink,
        connect: impl FnOnce(
            &TerminalSink,
            &AtomicBool,
            &AtomicBool,
            mpsc::Receiver<Request>,
        ) -> io::Result<()>
        + Send
        + 'static,
    ) -> io::Result<Self> {
        let exited = Arc::new(AtomicBool::new(false));
        let closing = Arc::new(AtomicBool::new(false));
        let worker_exited = Arc::clone(&exited);
        let worker_closing = Arc::clone(&closing);
        let (requests, pending) = mpsc::sync_channel(32);
        sink.set_connection_state(if restore {
            ConnectionState::Reconnecting
        } else {
            ConnectionState::Connecting
        });
        thread::Builder::new()
            .name("angelos-terminal-host-input".into())
            .spawn(move || {
                if let Err(error) = connect(&sink, &worker_exited, &worker_closing, pending) {
                    worker_exited.store(true, std::sync::atomic::Ordering::Release);
                    sink.set_connection_state(ConnectionState::Unavailable);
                    crate::diagnostics::event(
                        "terminal.host.connect_failed",
                        serde_json::json!({
                            "session": session_id,
                            "restore": restore,
                            "kind": format!("{:?}", error.kind()),
                            "detail": error.to_string(),
                        }),
                    );
                    sink.input_failed(error.into());
                    sink.exited(gpui_terminal::ExitReport::new(None));
                }
            })?;
        Ok(Self {
            requests,
            session_id,
            exited,
            closing,
        })
    }

    fn connect(
        launch: Launch,
        command: &PtyCommand,
        sink: &TerminalSink,
        exited: &AtomicBool,
        closing: &AtomicBool,
        pending: mpsc::Receiver<Request>,
    ) -> io::Result<()> {
        let (program, args, cwd) = command.host_components().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "terminal command is not UTF-8")
        })?;
        let endpoint = if launch.restore {
            read_endpoint_file()?
        } else {
            connect_or_start_host()?
        };
        let working_directory = cwd.into_os_string().into_string().map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "terminal directory is not UTF-8",
            )
        })?;
        let mut connection = HostConnection::open(&endpoint)?;
        let HostConnection { reader, writer } = &mut connection;
        let descriptor = SessionDescriptor {
            session_id: launch.id,
            profile_id: "desktop".into(),
            project_id: launch.project,
            chat_id: None,
            working_directory: working_directory.clone(),
            shell: program.clone(),
            rows: sink.size().rows as u16,
            columns: sink.size().columns as u16,
            host_generation: endpoint.generation,
        };
        if launch.restore {
            send_request(writer, &endpoint.capability, Request::ListSessions)?;
            let Event::Sessions { sessions } = read_event(reader)? else {
                return Err(io::Error::other(
                    "terminal host did not return its session catalog",
                ));
            };
            if !sessions
                .iter()
                .any(|saved| matches_terminal(saved, &descriptor))
            {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "the previous terminal session is unavailable",
                ));
            }
        } else {
            send_request(
                writer,
                &endpoint.capability,
                Request::CreateSession {
                    descriptor,
                    command: CommandSpec {
                        program,
                        args,
                        working_directory,
                    },
                },
            )?;
            match read_event(reader)? {
                Event::SessionCreated { .. } => {}
                Event::Error { detail, .. } => return Err(io::Error::other(detail)),
                _ => return Err(io::Error::other("terminal host rejected session creation")),
            }
        }
        connection.run(
            ClientSession {
                endpoint: &endpoint,
                id: launch.id,
                restored: launch.restore,
                agent: None,
            },
            sink,
            exited,
            closing,
            &pending,
        )
    }
}

#[derive(Clone, Copy)]
struct ClientSession<'a> {
    endpoint: &'a HostEndpoint,
    id: SessionId,
    restored: bool,
    agent: Option<&'a agent_client::AgentClient>,
}

impl HostConnection {
    fn run(
        mut self,
        session: ClientSession<'_>,
        sink: &TerminalSink,
        exited: &AtomicBool,
        closing: &AtomicBool,
        pending: &mpsc::Receiver<Request>,
    ) -> io::Result<()> {
        let ClientSession {
            endpoint,
            id: session_id,
            restored,
            agent,
        } = session;
        let mut request = Request::AttachSession { session_id };
        let mut restoring = restored;
        loop {
            let attachment = self.attach(endpoint, request)?;
            let instance = attachment.instance;
            sink.set_connection_state(if restoring {
                ConnectionState::Restored
            } else {
                ConnectionState::Connected
            });
            let outcome = self.forward(session, sink, closing, pending, attachment)?;
            match outcome {
                AttachmentEnd::Detached => return Ok(()),
                AttachmentEnd::Exited(code) => {
                    exited.store(true, Ordering::Release);
                    sink.set_connection_state(ConnectionState::Exited);
                    sink.exited(gpui_terminal::ExitReport::new(code));
                    return Ok(());
                }
                AttachmentEnd::Lost {
                    next_sequence,
                    error,
                } => {
                    let instance = instance.ok_or(error)?;
                    sink.set_connection_state(ConnectionState::Reconnecting);
                    restoring = true;
                    // Reuse the original endpoint. A new host or PTY must not receive queued input.
                    self = Self::open(endpoint)?;
                    if let Some(agent) = agent {
                        agent.reattach(&mut self, endpoint)?;
                    }
                    request = Request::ResumeSession {
                        session_id,
                        instance,
                        next_sequence,
                    };
                }
            }
        }
    }
}

struct HostConnection {
    reader: BufReader<LocalSocketStream>,
    writer: Arc<Mutex<LocalSocketStream>>,
}

struct Attachment {
    instance: Option<Uuid>,
    chunks: Vec<OutputChunk>,
    requested_sequence: Option<u64>,
}

enum AttachmentEnd {
    Detached,
    Exited(Option<i32>),
    Lost {
        next_sequence: u64,
        error: io::Error,
    },
}

impl HostConnection {
    fn open(endpoint: &HostEndpoint) -> io::Result<Self> {
        let stream = LocalSocketStream::connect(socket_name(&endpoint.address)?)?;
        Ok(Self {
            writer: Arc::new(Mutex::new(stream.try_clone()?)),
            reader: BufReader::new(stream),
        })
    }

    fn attach(&mut self, endpoint: &HostEndpoint, request: Request) -> io::Result<Attachment> {
        let resume = match &request {
            Request::ResumeSession {
                instance,
                next_sequence,
                ..
            } => Some((*instance, *next_sequence)),
            _ => None,
        };
        let deadline = Instant::now() + Duration::from_secs(1);
        let event = loop {
            send_request(&self.writer, &endpoint.capability, request.clone())?;
            let event = read_event(&mut self.reader)?;
            if !matches!(
                event,
                Event::Error {
                    code: ErrorCode::SessionBusy,
                    ..
                }
            ) || Instant::now() >= deadline
            {
                break event;
            }
            thread::sleep(Duration::from_millis(25));
        };
        match event {
            Event::Replay { instance, chunks }
                if resume.is_none_or(|(id, _)| instance == Some(id)) =>
            {
                Ok(Attachment {
                    instance,
                    chunks,
                    requested_sequence: resume.map(|(_, next)| next),
                })
            }
            Event::Error { detail, .. } => Err(io::Error::other(detail)),
            _ => Err(io::Error::other(
                "terminal host did not acknowledge attachment",
            )),
        }
    }

    fn forward(
        self,
        session: ClientSession<'_>,
        sink: &TerminalSink,
        closing: &AtomicBool,
        pending: &mpsc::Receiver<Request>,
        attachment: Attachment,
    ) -> io::Result<AttachmentEnd> {
        let ClientSession {
            endpoint,
            id: session_id,
            agent,
            ..
        } = session;
        let Self { writer, mut reader } = self;
        let (finished, completion) = mpsc::sync_channel(1);
        let output_sink = sink.clone();
        let status = agent.map(agent_client::AgentClient::status_cache);
        thread::Builder::new()
            .name("angelos-terminal-host-reader".into())
            .spawn(move || {
                let outcome = read_attachment(
                    &mut reader,
                    &output_sink,
                    session_id,
                    attachment,
                    status.as_deref(),
                );
                let _ = finished.send(outcome);
            })?;
        let capability = &endpoint.capability;
        let mut outcome = None;
        let mut write_error = None;
        let mut next_observation = Instant::now();
        while !closing.load(Ordering::Acquire) {
            match completion.try_recv() {
                Ok(result) => {
                    outcome = Some(result);
                    break;
                }
                Err(mpsc::TryRecvError::Disconnected) => break,
                Err(mpsc::TryRecvError::Empty) => {}
            }
            if agent.is_some() && Instant::now() >= next_observation {
                if let Err(error) =
                    send_request(&writer, capability, Request::AgentStatus { session_id })
                {
                    write_error = Some(error);
                    break;
                }
                next_observation = Instant::now() + Duration::from_millis(250);
            }
            match pending.recv_timeout(Duration::from_millis(50)) {
                Ok(request) if !closing.load(Ordering::Acquire) => {
                    if let Err(error) = send_request(&writer, capability, request) {
                        write_error = Some(error);
                        break;
                    }
                }
                Ok(_) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
        if closing.load(Ordering::Acquire) {
            send_request(&writer, capability, Request::CloseSession { session_id })?;
        }
        let detaching = send_request(&writer, capability, Request::Detach);
        drop(writer);
        if let Some(outcome) = outcome {
            return outcome;
        }
        if let Some(error) = write_error {
            return Err(error);
        }
        detaching?;
        Ok(AttachmentEnd::Detached)
    }
}

fn read_attachment(
    reader: &mut BufReader<LocalSocketStream>,
    sink: &TerminalSink,
    session_id: SessionId,
    attachment: Attachment,
    agent: Option<&Mutex<agent::AgentStatus>>,
) -> io::Result<AttachmentEnd> {
    let mut next_sequence = attachment
        .requested_sequence
        .or_else(|| attachment.chunks.first().map(|chunk| chunk.sequence))
        .unwrap_or(0);
    for chunk in attachment.chunks {
        if chunk.sequence != next_sequence {
            return Err(io::Error::other(
                "terminal host returned discontinuous replay",
            ));
        }
        sink.output(&chunk.bytes);
        next_sequence += 1;
    }
    loop {
        match read_event(reader) {
            Ok(Event::SessionOutput {
                session_id: id,
                sequence,
                bytes,
            }) if id == session_id => {
                if sequence != next_sequence {
                    return Ok(AttachmentEnd::Lost {
                        next_sequence,
                        error: io::Error::other("terminal output sequence was interrupted"),
                    });
                }
                sink.output(&bytes);
                next_sequence += 1;
            }
            Ok(Event::SessionExit {
                session_id: id,
                code,
            }) if id == session_id => return Ok(AttachmentEnd::Exited(code)),
            Ok(Event::AgentStatus(mut latest)) if agent.is_some() => {
                if let Some(cache) = agent
                    && let Ok(mut current) = cache.lock()
                {
                    if !current.approvals.is_empty() {
                        current.approvals.append(&mut latest.approvals);
                        current.approvals.truncate(128);
                        latest.approvals = std::mem::take(&mut current.approvals);
                    }
                    *current = latest;
                }
            }
            Ok(Event::Error {
                code: ErrorCode::ReplayUnavailable,
                detail,
            }) => {
                return Ok(AttachmentEnd::Lost {
                    next_sequence,
                    error: io::Error::other(detail),
                });
            }
            Ok(Event::Error { detail, .. }) => return Err(io::Error::other(detail)),
            Ok(_) => return Err(io::Error::other("unexpected terminal host event")),
            Err(error) => {
                return Ok(AttachmentEnd::Lost {
                    next_sequence,
                    error,
                });
            }
        }
    }
}

fn matches_terminal(saved: &SessionDescriptor, requested: &SessionDescriptor) -> bool {
    saved.session_id == requested.session_id
        && saved.host_generation == requested.host_generation
        && saved.project_id == requested.project_id
        && saved.profile_id == requested.profile_id
        && saved.chat_id == requested.chat_id
        && saved.working_directory == requested.working_directory
}

impl Transport for HostTransport {
    fn write(&mut self, bytes: &[u8]) -> gpui_terminal::Result<()> {
        if self.exited.load(std::sync::atomic::Ordering::Acquire) {
            return Err(gpui_terminal::Error::Closed);
        }
        if bytes.len() > 1024 * 1024 + 16 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "terminal input exceeds 1 MiB",
            )
            .into());
        }
        self.requests
            .try_send(Request::Input {
                session_id: self.session_id,
                bytes: bytes.to_vec(),
            })
            .map_err(|error| channel_error(error).into())
    }

    fn resize(&mut self, size: GridSize) -> gpui_terminal::Result<()> {
        if self.exited.load(std::sync::atomic::Ordering::Acquire) {
            return Ok(());
        }
        self.requests
            .try_send(Request::Resize {
                session_id: self.session_id,
                rows: size.rows as u16,
                columns: size.columns as u16,
            })
            .map_err(|error| channel_error(error).into())
    }

    fn terminate(&mut self) -> gpui_terminal::Result<()> {
        self.closing.store(true, Ordering::Release);
        // A full queue already wakes the writer. Prioritize close over queued input.
        let _ = self.requests.try_send(Request::Detach);
        Ok(())
    }
}

pub(crate) fn run_host() -> io::Result<()> {
    run_host_at(crate::platform::data_dir()?)
}

pub(crate) fn run_host_at(data: PathBuf) -> io::Result<()> {
    crate::platform::create_data_dir(&data)?;
    let host_lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(data.join("terminal-host-v2.lock"))?;
    host_lock.try_lock()?;
    let host_bins = data.join(HOST_BIN_DIRECTORY);
    if let Ok(entries) = fs::read_dir(&host_bins) {
        let current_exe = std::env::current_exe()?.canonicalize()?;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let staged_copy = Path::new(&name)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .is_some_and(|stem| Uuid::parse_str(stem).is_ok());
            let path = entry.path();
            if staged_copy
                && entry.file_type().is_ok_and(|kind| kind.is_file())
                && path.canonicalize().is_ok_and(|path| path != current_exe)
            {
                let _ = fs::remove_file(path);
            }
        }
    }
    let address = if cfg!(windows) {
        format!("angelos-terminal-host-{}", Uuid::new_v4())
    } else {
        data.join("terminal-host-v2.sock")
            .to_string_lossy()
            .into_owned()
    };
    let listener = listen(&address, ListenerNonblockingMode::Accept)?;
    let endpoint = HostEndpoint {
        address,
        capability: format!("{}{}", Uuid::new_v4(), Uuid::new_v4()),
        generation: Uuid::new_v4(),
    };
    write_endpoint(&data, &endpoint)?;
    let sessions: Sessions = Arc::new(Mutex::new(std::collections::HashMap::new()));
    let data = Arc::new(data);
    let stopping = Arc::new(AtomicU8::new(HOST_RUNNING));
    let mut last_reap = Instant::now();
    for stream in listener.incoming() {
        if stopping.load(Ordering::Acquire) == HOST_STOPPED {
            break;
        }
        if last_reap.elapsed() >= Duration::from_secs(5) {
            last_reap = Instant::now();
            reap_exited(&sessions, last_reap)?;
        }
        let stream = match stream {
            Ok(stream) => stream,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25));
                continue;
            }
            Err(error) => return Err(error),
        };
        let sessions = Arc::clone(&sessions);
        let endpoint = endpoint.clone();
        let data = Arc::clone(&data);
        let stopping = Arc::clone(&stopping);
        thread::Builder::new()
            .name("angelos-terminal-host-client".into())
            .spawn(move || {
                let _ = handle_client(stream, &endpoint, &sessions, &data, &stopping);
            })?;
    }
    fs::remove_file(data.join(ENDPOINT_FILE))
}

fn reap_exited(sessions: &Sessions, now: Instant) -> io::Result<()> {
    let expired: Vec<_> = sessions
        .lock()
        .map_err(lock_error)?
        .extract_if(|_, session| {
            session.subscriber.is_none()
                && session.exited_at.is_some_and(|exited| {
                    now.saturating_duration_since(exited) >= EXITED_SESSION_RETENTION
                })
        })
        .map(|(_, session)| session)
        .collect();
    // Runtime teardown can wait on child processes. Release the catalog first.
    drop(expired);
    Ok(())
}

fn handle_client(
    stream: LocalSocketStream,
    endpoint: &HostEndpoint,
    sessions: &Sessions,
    data: &Path,
    stopping: &AtomicU8,
) -> io::Result<()> {
    let writer = Arc::new(Mutex::new(stream.try_clone()?));
    let (events, output) = mpsc::sync_channel::<Event>(32);
    let client = Subscriber {
        id: Uuid::new_v4(),
        events,
        lagged: Arc::new(AtomicBool::new(false)),
    };
    let events = &client.events;
    let writer_task = {
        let writer = Arc::clone(&writer);
        let lagged = Arc::clone(&client.lagged);
        thread::spawn(move || {
            for event in output {
                if lagged.load(Ordering::Acquire) {
                    let _ = write_event(
                        &writer,
                        &Event::Error {
                            code: ErrorCode::ReplayUnavailable,
                            detail: "terminal output client fell behind".into(),
                        },
                    );
                    break;
                }
                if write_event(&writer, &event).is_err() {
                    break;
                }
            }
        })
    };
    let mut reader = BufReader::new(stream);
    let mut shutdown_requested = false;
    let mut verified_agent = None;
    loop {
        let mut frame = Vec::new();
        if !matches!(reader.by_ref().take(MAX_MESSAGE).read_until(b'\n', &mut frame), Ok(size) if size > 0)
            || frame.last() != Some(&b'\n')
        {
            break;
        }
        let envelope: Envelope<Request> = match serde_json::from_slice(&frame) {
            Ok(envelope) => envelope,
            Err(error) => {
                let _ = events.try_send(Event::Error {
                    code: ErrorCode::InvalidRequest,
                    detail: error.to_string(),
                });
                continue;
            }
        };
        if let Err(error) = envelope.validate(&endpoint.capability) {
            let _ = events.try_send(Event::Error {
                code: envelope.rejection_code(&error),
                detail: error.to_string(),
            });
            continue;
        }
        if matches!(envelope.body, Request::Detach) {
            break;
        }
        if matches!(envelope.body, Request::ShutdownHost) {
            shutdown_requested = stopping
                .compare_exchange(
                    HOST_RUNNING,
                    HOST_STOPPING,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok();
            break;
        }
        if let Err(error) = handle_request(
            envelope.body,
            endpoint.generation,
            &client,
            sessions,
            data,
            stopping,
            &mut verified_agent,
        ) {
            let _ = events.try_send(Event::Error {
                code: match error.kind() {
                    io::ErrorKind::NotFound => ErrorCode::UnknownSession,
                    io::ErrorKind::PermissionDenied => ErrorCode::Unauthorized,
                    _ => ErrorCode::InvalidRequest,
                },
                detail: error.to_string(),
            });
        }
    }
    if let Ok(mut sessions) = sessions.lock() {
        for session in sessions.values_mut() {
            if session.owned_by(client.id) {
                session.subscriber = None;
            }
        }
    }
    if shutdown_requested {
        let _launch = agent::LAUNCH.lock().map_err(lock_error)?;
        let closed = std::mem::take(&mut *sessions.lock().map_err(lock_error)?);
        drop(closed);
        let _ = events.try_send(Event::ShutdownAccepted);
    }
    drop(client);
    let _ = writer_task.join();
    if shutdown_requested {
        stopping.store(HOST_STOPPED, Ordering::Release);
    }
    Ok(())
}

fn handle_request(
    request: Request,
    generation: Uuid,
    client: &Subscriber,
    sessions: &Sessions,
    data: &Path,
    stopping: &AtomicU8,
    verified_agent: &mut Option<(Uuid, Uuid)>,
) -> io::Result<()> {
    let events = &client.events;
    match request {
        Request::HostStatus => events
            .try_send(Event::HostReady { generation })
            .map_err(channel_error),
        Request::ListSessions => {
            let sessions = sessions.lock().map_err(lock_error)?;
            events
                .try_send(Event::Sessions {
                    sessions: sessions
                        .values()
                        .map(|session| session.descriptor.clone())
                        .collect(),
                })
                .map_err(channel_error)
        }
        Request::CreateSession {
            descriptor,
            command,
        } => {
            let id = descriptor.session_id;
            if descriptor.host_generation != generation
                || descriptor.working_directory != command.working_directory
                || descriptor.shell != command.program
                || !(1..=512).contains(&descriptor.rows)
                || !(1..=512).contains(&descriptor.columns)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid terminal descriptor",
                ));
            }
            let mut table = sessions.lock().map_err(lock_error)?;
            if stopping.load(Ordering::Acquire) != HOST_RUNNING {
                return Err(io::Error::other("terminal host is stopping"));
            }
            if let Some(session) = table.get(&id) {
                let saved = &session.descriptor;
                if !matches_terminal(saved, &descriptor) {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "terminal identity changed",
                    ));
                }
                return events
                    .try_send(Event::SessionCreated {
                        descriptor: saved.clone(),
                    })
                    .map_err(channel_error);
            }
            if table.len() >= 32 {
                return Err(io::Error::other("terminal host session limit reached"));
            }
            let directory = Path::new(&command.working_directory).canonicalize()?;
            let mut activity = None;
            if let Some(project_id) = descriptor.project_id {
                let project = crate::projects::list_in(data)?
                    .into_iter()
                    .find(|project| project.id == project_id)
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::NotFound, "terminal project unavailable")
                    })?;
                activity = Some(project.session_guard(data)?);
                if project.resolve_directory(&directory)? != directory {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "terminal directory changed",
                    ));
                }
            } else if !directory.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::NotADirectory,
                    "terminal directory unavailable",
                ));
            }
            let command = PtyCommand::new(command.program)
                .args(command.args)
                .cwd(crate::platform::terminal_directory(&directory));
            install_session(&mut table, sessions, &descriptor, command, activity, None)?;
            events
                .try_send(Event::SessionCreated { descriptor })
                .map_err(channel_error)
        }
        Request::OpenAgent(open) => agent::authorize_session(
            sessions,
            data,
            generation,
            &open,
            stopping,
            verified_agent,
            events,
        ),
        Request::ReattachAgent {
            agent: mut open,
            instance,
        } => {
            open.expected_instance = Some(instance);
            agent::authorize_session(
                sessions,
                data,
                generation,
                &open,
                stopping,
                verified_agent,
                events,
            )
        }
        Request::RotateAgent {
            mut source,
            instance,
            candidates,
            failure,
            policy,
        } => {
            source.expected_instance = Some(instance);
            *verified_agent = None;
            match agent::rotate_session(
                sessions, data, generation, &source, stopping, candidates, failure, policy,
            ) {
                Ok((descriptor, worktree, instance)) => {
                    *verified_agent = Some((source.chat, instance));
                    events
                        .try_send(Event::AgentOpened {
                            descriptor,
                            worktree,
                            instance: Some(instance),
                        })
                        .map_err(channel_error)
                }
                Err((error, source_stopped)) => {
                    crate::diagnostics::event(
                        "codex.account_handoff.failed",
                        serde_json::json!({
                            "chat": source.chat, "source_stopped": source_stopped, "error_kind": format!("{:?}", error.kind())
                        }),
                    );
                    events
                        .try_send(Event::AgentRotationFailed {
                            source_stopped,
                            conflict: error.kind() == io::ErrorKind::AlreadyExists,
                        })
                        .map_err(channel_error)
                }
            }
        }
        Request::AgentStatus { session_id } => {
            let table = sessions.lock().map_err(lock_error)?;
            let session = table
                .get(&session_id)
                .filter(|session| *verified_agent == Some((session_id, session.instance)))
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotFound, "agent session unavailable")
                })?;
            let runtime = session.agent.as_ref().ok_or(io::ErrorKind::NotFound)?;
            let (runtime, path, attached) = (
                Arc::clone(&runtime.runtime),
                runtime.path.clone(),
                session.owned_by(client.id),
            );
            drop(table);
            let Some((mut status, identity)) = agent::status(&runtime, &path, attached)? else {
                return Ok(());
            };
            status.thread = identity.and_then(|identity| identity.read().ok().flatten());
            events
                .try_send(Event::AgentStatus(status))
                .map_err(channel_error)
        }
        Request::StopAgentForSignIn { session_id } => {
            let stopped = agent::stop_for_sign_in(sessions, session_id, *verified_agent)?;
            events
                .try_send(Event::AgentStoppedForSignIn { stopped })
                .map_err(channel_error)
        }
        Request::StopAgent {
            agent: open,
            instance,
        } => {
            agent::stop_saved(sessions, data, &open, instance)?;
            events.try_send(Event::AgentStopped).map_err(channel_error)
        }
        Request::CancelAgentOpen {
            session_id,
            instance,
        } => {
            let mut table = sessions.lock().map_err(lock_error)?;
            if *verified_agent == Some((session_id, instance))
                && table.get(&session_id).is_some_and(|session| {
                    session.instance == instance
                        && session.agent.is_some()
                        && session.subscriber.is_none()
                })
            {
                let cancelled = table.remove(&session_id);
                drop(table);
                drop(cancelled);
            }
            Ok(())
        }
        Request::AttachSession { session_id } | Request::ResumeSession { session_id, .. } => {
            let mut sessions = sessions.lock().map_err(lock_error)?;
            let session = sessions
                .get_mut(&session_id)
                .filter(|session| {
                    session.agent.is_none()
                        || *verified_agent == Some((session_id, session.instance))
                })
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown session"))?;
            if session.subscriber.is_some() {
                return events
                    .try_send(Event::Error {
                        code: ErrorCode::SessionBusy,
                        detail: "terminal already attached".into(),
                    })
                    .map_err(channel_error);
            }
            let chunks = if let Request::ResumeSession {
                instance,
                next_sequence,
                ..
            } = request
            {
                if instance != session.instance {
                    return events
                        .try_send(Event::Error {
                            code: ErrorCode::StaleGeneration,
                            detail: "the terminal process was replaced".into(),
                        })
                        .map_err(channel_error);
                }
                let Some(chunks) = session.replay.replay_from(next_sequence) else {
                    return events
                        .try_send(Event::Error {
                            code: ErrorCode::ReplayUnavailable,
                            detail: "requested terminal output is outside the replay window".into(),
                        })
                        .map_err(channel_error);
                };
                chunks
            } else {
                session.replay.chunks.iter().cloned().collect()
            };
            events
                .try_send(Event::Replay {
                    instance: Some(session.instance),
                    chunks,
                })
                .map_err(channel_error)?;
            if let Some(report) = session.terminal.exit_report() {
                events
                    .try_send(Event::SessionExit {
                        session_id,
                        code: report.code,
                    })
                    .map_err(channel_error)?;
            }
            session.subscriber = Some(client.clone());
            Ok(())
        }
        Request::Input { session_id, bytes } => {
            let sessions = sessions.lock().map_err(lock_error)?;
            let session = sessions
                .get(&session_id)
                .filter(|session| session.owned_by(client.id))
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown session"))?;
            session
                .terminal
                .write(&bytes)
                .map_err(|error| io::Error::other(error.to_string()))
        }
        Request::Resize {
            session_id,
            rows,
            columns,
        } => {
            let sessions = sessions.lock().map_err(lock_error)?;
            let session = sessions
                .get(&session_id)
                .filter(|session| session.owned_by(client.id))
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown session"))?;
            session
                .terminal
                .resize(GridSize {
                    rows: rows as usize,
                    columns: columns as usize,
                })
                .map_err(|error| io::Error::other(error.to_string()))
        }
        Request::CloseSession { session_id } => {
            let mut sessions = sessions.lock().map_err(lock_error)?;
            if sessions
                .get(&session_id)
                .is_some_and(|session| session.owned_by(client.id))
                && let Some(session) = sessions.remove(&session_id)
            {
                drop(sessions);
                drop(session);
            }
            Ok(())
        }
        Request::Detach => Ok(()),
        Request::ShutdownHost => Ok(()),
    }
}

fn install_session(
    table: &mut std::collections::HashMap<SessionId, HostSession>,
    sessions: &Sessions,
    descriptor: &SessionDescriptor,
    command: PtyCommand,
    activity: Option<crate::projects::ActivityGuard>,
    agent: Option<agent::HostedAgent>,
) -> io::Result<Uuid> {
    let id = descriptor.session_id;
    let instance = Uuid::new_v4();
    let output_sessions = Arc::downgrade(sessions);
    let exit_sessions = Arc::downgrade(sessions);
    let terminal = TerminalBuilder::new()
        .without_grid_output()
        .size(GridSize {
            rows: descriptor.rows as usize,
            columns: descriptor.columns as usize,
        })
        .on_output(move |bytes| {
            if let Some(table) = output_sessions.upgrade()
                && let Ok(mut sessions) = table.lock()
                && let Some(session) = sessions.get_mut(&id)
                && session.instance == instance
                && let Some(chunk) = session.replay.append(bytes)
            {
                session.publish(Event::SessionOutput {
                    session_id: id,
                    sequence: chunk.sequence,
                    bytes: chunk.bytes,
                });
            }
        })
        .on_exit(move |report| {
            if let Some(table) = exit_sessions.upgrade()
                && let Ok(mut sessions) = table.lock()
                && let Some(session) = sessions.get_mut(&id)
                && session.instance == instance
            {
                session.exited_at = Some(Instant::now());
                session.publish(Event::SessionExit {
                    session_id: id,
                    code: report.code,
                });
            }
        })
        .connect(|sink| PtyTransport::spawn(&command, sink))
        .map_err(|error| io::Error::other(error.to_string()))?;
    table.insert(
        id,
        HostSession {
            instance,
            descriptor: descriptor.clone(),
            terminal,
            replay: ReplayBuffer::new(2 * 1024 * 1024, 20_000)?,
            subscriber: None,
            exited_at: None,
            _activity: activity,
            agent,
        },
    );
    Ok(instance)
}

fn channel_error<T>(error: mpsc::TrySendError<T>) -> io::Error {
    match error {
        mpsc::TrySendError::Full(_) => {
            io::Error::new(io::ErrorKind::WouldBlock, "terminal host queue is full")
        }
        mpsc::TrySendError::Disconnected(_) => io::Error::new(
            io::ErrorKind::BrokenPipe,
            "terminal host client disconnected",
        ),
    }
}
fn lock_error<T>(_: std::sync::PoisonError<T>) -> io::Error {
    io::Error::other("terminal host state lock poisoned")
}

fn send_request(
    stream: &Arc<Mutex<LocalSocketStream>>,
    capability: &str,
    request: Request,
) -> io::Result<()> {
    let envelope = Envelope::new(capability.to_owned(), request);
    write_frame(stream, &envelope)
}

fn write_event(stream: &Arc<Mutex<LocalSocketStream>>, event: &Event) -> io::Result<()> {
    write_frame(stream, event)
}

fn write_frame(stream: &Mutex<LocalSocketStream>, message: &impl Serialize) -> io::Result<()> {
    let mut frame = serde_json::to_vec(message)?;
    frame.push(b'\n');
    if frame.len() as u64 > MAX_MESSAGE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "terminal host frame exceeds limit",
        ));
    }
    let mut stream = stream.lock().map_err(lock_error)?;
    stream.write_all(&frame)
}

fn read_event(reader: &mut BufReader<LocalSocketStream>) -> io::Result<Event> {
    let mut frame = Vec::new();
    reader.take(MAX_MESSAGE).read_until(10, &mut frame)?;
    if frame.last() != Some(&10) {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "terminal host closed",
        ));
    }
    serde_json::from_slice(&frame).map_err(io::Error::other)
}

fn endpoint_path() -> io::Result<PathBuf> {
    Ok(crate::platform::data_dir()?.join(ENDPOINT_FILE))
}
fn read_endpoint_file() -> io::Result<HostEndpoint> {
    Ok(serde_json::from_slice(&fs::read(endpoint_path()?)?)?)
}

pub(crate) fn verify_sessions(expected: &[(Option<Uuid>, Uuid)]) -> io::Result<()> {
    if expected.is_empty() {
        return Ok(());
    }
    let (generation, event) = query_host(Request::ListSessions)?;
    let Event::Sessions { sessions } = event else {
        return Err(io::Error::other(
            "terminal host did not return its session catalog",
        ));
    };
    if expected.iter().any(|(project, terminal)| {
        !sessions.iter().any(|session| {
            session.session_id == *terminal
                && session.project_id == *project
                && session.host_generation == generation
        })
    }) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "terminal host session unavailable",
        ));
    }
    Ok(())
}

pub(crate) fn stop_host() -> io::Result<()> {
    let (_, event) = query_host(Request::ShutdownHost)?;
    match event {
        Event::ShutdownAccepted => Ok(()),
        _ => Err(io::Error::other(
            "terminal host did not acknowledge shutdown",
        )),
    }
}

fn query_host(request: Request) -> io::Result<(Uuid, Event)> {
    let endpoint = read_endpoint_file()?;
    let stream = LocalSocketStream::connect(socket_name(&endpoint.address)?)?;
    let writer = Arc::new(Mutex::new(stream.try_clone()?));
    send_request(&writer, &endpoint.capability, request)?;
    Ok((
        endpoint.generation,
        read_event(&mut BufReader::new(stream))?,
    ))
}
fn write_endpoint(data: &Path, endpoint: &HostEndpoint) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(data)?;
    serde_json::to_writer(&mut file, endpoint)?;
    file.persist(data.join(ENDPOINT_FILE))
        .map_err(|error| error.error)?;
    Ok(())
}
fn listen(
    address: &str,
    mode: ListenerNonblockingMode,
) -> io::Result<interprocess::local_socket::Listener> {
    let options = ListenerOptions::new()
        .name(socket_name(address)?)
        .nonblocking(mode);
    #[cfg(windows)]
    let options = {
        use interprocess::os::windows::{
            local_socket::ListenerOptionsExt, security_descriptor::SecurityDescriptor,
        };
        // Deny network logons and grant access to the pipe object's owner.
        let sddl = widestring::U16CString::from_str("D:P(D;;GA;;;NU)(A;;GA;;;OW)")
            .map_err(io::Error::other)?;
        options.security_descriptor(SecurityDescriptor::deserialize(&sddl)?)
    };
    #[cfg(unix)]
    let options = {
        use interprocess::os::unix::local_socket::ListenerOptionsExt;
        remove_stale_socket(address)?;
        options.mode(0o600)
    };
    options.create_sync()
}

#[cfg(unix)]
fn remove_stale_socket(address: &str) -> io::Result<()> {
    use std::os::unix::fs::FileTypeExt;

    match fs::symlink_metadata(address) {
        Ok(metadata) if metadata.file_type().is_socket() => {}
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "terminal host socket path is occupied by another file",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    match LocalSocketStream::connect(socket_name(address)?) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "terminal host socket is already live",
        )),
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => fs::remove_file(address),
        Err(error) => Err(error),
    }
}

fn socket_name(address: &str) -> io::Result<interprocess::local_socket::Name<'static>> {
    if cfg!(windows) {
        address.to_owned().to_ns_name::<GenericNamespaced>()
    } else {
        PathBuf::from(address).to_fs_name::<GenericFilePath>()
    }
}

fn connect_or_start_host() -> io::Result<HostEndpoint> {
    if let Ok(endpoint) = read_endpoint_file()
        && LocalSocketStream::connect(socket_name(&endpoint.address)?).is_ok()
    {
        return Ok(endpoint);
    }
    let data = crate::platform::data_dir()?;
    crate::platform::create_data_dir(&data)?;
    let _startup = crate::platform::lock_file(&data.join("terminal-host-start.lock"))?;
    if let Ok(endpoint) = read_endpoint_file()
        && LocalSocketStream::connect(socket_name(&endpoint.address)?).is_ok()
    {
        return Ok(endpoint);
    }
    let executable = std::env::current_exe()?;
    let host_bins = data.join(HOST_BIN_DIRECTORY);
    crate::platform::create_data_dir(&host_bins)?;
    let host_executable = host_bins.join(format!(
        "{}{}",
        Uuid::new_v4(),
        if cfg!(windows) { ".exe" } else { "" }
    ));
    fs::copy(&executable, &host_executable)?;
    let mut command = Command::new(&host_executable);
    if let Some(data) = crate::preview::data() {
        command.env(crate::preview::CHILD_DATA_ENV, data);
    }
    command
        .arg("--terminal-host-data")
        .arg(data)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child: Child = command.spawn().inspect_err(|_| {
        let _ = fs::remove_file(&host_executable);
    })?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(endpoint) = read_endpoint_file()
            && LocalSocketStream::connect(socket_name(&endpoint.address)?).is_ok()
        {
            return Ok(endpoint);
        }
        if child.try_wait()?.is_some() {
            let _ = fs::remove_file(&host_executable);
            return Err(io::Error::other("terminal host exited during startup"));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(&host_executable);
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "terminal host did not start",
            ));
        }
        thread::sleep(Duration::from_millis(50));
    }
}

impl<T> Envelope<T> {
    pub(crate) fn new(capability: String, body: T) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            request_id: Uuid::new_v4(),
            capability,
            body,
        }
    }

    pub(crate) fn validate(&self, expected_capability: &str) -> io::Result<()> {
        if self.version != PROTOCOL_VERSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported protocol version",
            ));
        }
        if self.capability != expected_capability {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "unauthorized terminal host connection",
            ));
        }
        Ok(())
    }

    fn rejection_code(&self, error: &io::Error) -> ErrorCode {
        if error.kind() == io::ErrorKind::PermissionDenied {
            ErrorCode::Unauthorized
        } else if self.version != PROTOCOL_VERSION {
            ErrorCode::UnsupportedVersion
        } else {
            ErrorCode::InvalidRequest
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct OutputChunk {
    pub(crate) sequence: u64,
    pub(crate) bytes: Vec<u8>,
}

#[derive(Debug)]
pub(crate) struct ReplayBuffer {
    max_bytes: usize,
    max_lines: usize,
    bytes: usize,
    lines: usize,
    next_sequence: u64,
    chunks: VecDeque<OutputChunk>,
}

impl ReplayBuffer {
    pub(crate) fn new(max_bytes: usize, max_lines: usize) -> io::Result<Self> {
        if max_bytes == 0 || max_lines == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "replay limits must be positive",
            ));
        }
        Ok(Self {
            max_bytes,
            max_lines,
            bytes: 0,
            lines: 0,
            next_sequence: 0,
            chunks: VecDeque::new(),
        })
    }

    pub(crate) fn append(&mut self, bytes: &[u8]) -> Option<OutputChunk> {
        if bytes.is_empty() || bytes.len() > self.max_bytes {
            return None;
        }
        let chunk = OutputChunk {
            sequence: self.next_sequence,
            bytes: bytes.to_vec(),
        };
        self.next_sequence = self.next_sequence.saturating_add(1);
        self.bytes += chunk.bytes.len();
        self.lines += line_count(&chunk.bytes);
        self.chunks.push_back(chunk.clone());
        self.trim();
        Some(chunk)
    }

    fn replay_from(&self, next: u64) -> Option<Vec<OutputChunk>> {
        let first = self
            .chunks
            .front()
            .map_or(self.next_sequence, |chunk| chunk.sequence);
        if next < first || next > self.next_sequence {
            return None;
        }
        Some(
            self.chunks
                .iter()
                .skip((next - first) as usize)
                .cloned()
                .collect(),
        )
    }

    fn trim(&mut self) {
        while self.bytes > self.max_bytes || self.lines > self.max_lines {
            let Some(chunk) = self.chunks.pop_front() else {
                break;
            };
            self.bytes -= chunk.bytes.len();
            self.lines -= line_count(&chunk.bytes);
        }
    }
}

fn line_count(bytes: &[u8]) -> usize {
    bytes.iter().filter(|byte| **byte == b'\n').count().max(1)
}

#[cfg(test)]
mod tests;

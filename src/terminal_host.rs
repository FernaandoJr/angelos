//! Versioned messages and bounded replay state shared by the desktop and the
//! future background terminal host.
//!
//! This module deliberately has no GPUI or process ownership code. Keeping the
//! protocol independent lets the host and desktop tests exercise reconnect and
//! replay behavior before PTY creation moves out of the desktop process.

use std::{
    collections::VecDeque,
    fs,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use gpui_terminal::{
    GridSize, PtyCommand, PtyTransport, Terminal, TerminalBuilder, TerminalSink, Transport,
};
use interprocess::TryClone;
use interprocess::local_socket::traits::{ListenerExt as _, Stream as _};
use interprocess::local_socket::{
    GenericFilePath, GenericNamespaced, ListenerOptions, Stream as LocalSocketStream, ToFsName,
    ToNsName,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub(crate) const PROTOCOL_VERSION: u16 = 1;
const ENDPOINT_FILE: &str = "terminal-host.json";
const MAX_MESSAGE: usize = 4 * 1024 * 1024;

pub(crate) type SessionId = Uuid;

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
    AttachSession {
        session_id: SessionId,
        after_sequence: u64,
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
    SessionCreated {
        descriptor: SessionDescriptor,
    },
    SessionOutput {
        session_id: SessionId,
        sequence: u64,
        bytes: Vec<u8>,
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
    descriptor: SessionDescriptor,
    terminal: Terminal<PtyTransport>,
    replay: ReplayBuffer,
    subscribers: Vec<mpsc::Sender<Event>>,
}

type Sessions = Arc<Mutex<std::collections::HashMap<SessionId, HostSession>>>;

pub(crate) struct HostTransport {
    stream: Arc<Mutex<LocalSocketStream>>,
    session_id: SessionId,
    exited: Arc<std::sync::atomic::AtomicBool>,
}

impl HostTransport {
    pub(crate) fn spawn(
        requested_session_id: Option<SessionId>,
        command: &PtyCommand,
        sink: TerminalSink,
    ) -> io::Result<Self> {
        let (program, args, cwd) = command.host_components().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "terminal command is not UTF-8")
        })?;
        let endpoint = connect_or_start_host()?;
        let stream = LocalSocketStream::connect(socket_name(&endpoint.address)?)?;
        let writer = Arc::new(Mutex::new(stream.try_clone()?));
        let session_id = requested_session_id.unwrap_or_else(Uuid::new_v4);
        let descriptor = SessionDescriptor {
            session_id,
            profile_id: "desktop".into(),
            project_id: None,
            chat_id: None,
            working_directory: cwd.to_string_lossy().into_owned(),
            shell: program.clone(),
            rows: sink.size().rows as u16,
            columns: sink.size().columns as u16,
            host_generation: endpoint.generation,
        };
        send_request(
            &writer,
            &endpoint.capability,
            Request::CreateSession {
                descriptor,
                command: CommandSpec {
                    program,
                    args,
                    working_directory: cwd.to_string_lossy().into_owned(),
                },
            },
        )?;
        let mut reader = BufReader::new(stream);
        let created = read_event(&mut reader)?;
        if !matches!(created, Event::SessionCreated { .. }) {
            return Err(io::Error::other("terminal host rejected session creation"));
        }
        send_request(
            &writer,
            &endpoint.capability,
            Request::AttachSession {
                session_id,
                after_sequence: u64::MAX,
            },
        )?;
        let exited = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reader_exited = Arc::clone(&exited);
        thread::Builder::new()
            .name("angelos-terminal-host-reader".into())
            .spawn(move || {
                while let Ok(event) = read_event(&mut reader) {
                    match event {
                        Event::SessionOutput { bytes, .. } => sink.output(&bytes),
                        Event::SessionExit { code, .. } => {
                            reader_exited.store(true, std::sync::atomic::Ordering::Release);
                            sink.exited(gpui_terminal::ExitReport::new(code));
                            break;
                        }
                        Event::Error { .. } => {}
                        _ => {}
                    }
                }
                reader_exited.store(true, std::sync::atomic::Ordering::Release);
            })?;
        Ok(Self {
            stream: writer,
            session_id,
            exited,
        })
    }
}

impl Transport for HostTransport {
    fn write(&mut self, bytes: &[u8]) -> gpui_terminal::Result<()> {
        send_request(
            &self.stream,
            &read_endpoint_file()?.capability,
            Request::Input {
                session_id: self.session_id,
                bytes: bytes.to_vec(),
            },
        )
        .map_err(gpui_terminal::Error::transport)
    }

    fn resize(&mut self, size: GridSize) -> gpui_terminal::Result<()> {
        send_request(
            &self.stream,
            &read_endpoint_file()?.capability,
            Request::Resize {
                session_id: self.session_id,
                rows: size.rows as u16,
                columns: size.columns as u16,
            },
        )
        .map_err(gpui_terminal::Error::transport)
    }

    fn terminate(&mut self) -> gpui_terminal::Result<()> {
        if !self.exited.load(std::sync::atomic::Ordering::Acquire) {
            send_request(
                &self.stream,
                &read_endpoint_file()?.capability,
                Request::CloseSession {
                    session_id: self.session_id,
                },
            )
            .map_err(gpui_terminal::Error::transport)?;
        }
        Ok(())
    }
}

pub(crate) fn run_host() -> io::Result<()> {
    run_host_at(crate::platform::data_dir()?)
}

pub(crate) fn run_host_at(data: PathBuf) -> io::Result<()> {
    crate::platform::create_data_dir(&data)?;
    let address = if cfg!(windows) {
        format!("angelos-terminal-host-{}", Uuid::new_v4())
    } else {
        data.join("terminal-host.sock")
            .to_string_lossy()
            .into_owned()
    };
    let listener = ListenerOptions::new()
        .name(socket_name(&address)?)
        .create_sync()?;
    let endpoint = HostEndpoint {
        address,
        capability: format!("{}{}", Uuid::new_v4(), Uuid::new_v4()),
        generation: Uuid::new_v4(),
    };
    write_endpoint(&data, &endpoint)?;
    let sessions: Sessions = Arc::new(Mutex::new(std::collections::HashMap::new()));
    for stream in listener.incoming() {
        let stream = stream?;
        let sessions = Arc::clone(&sessions);
        let endpoint = endpoint.clone();
        thread::Builder::new()
            .name("angelos-terminal-host-client".into())
            .spawn(move || {
                let _ = handle_client(stream, &endpoint, &sessions);
            })?;
    }
    Ok(())
}

fn handle_client(
    stream: LocalSocketStream,
    endpoint: &HostEndpoint,
    sessions: &Sessions,
) -> io::Result<()> {
    let writer = Arc::new(Mutex::new(stream.try_clone()?));
    let (events, output) = mpsc::channel::<Event>();
    let writer_task = {
        let writer = Arc::clone(&writer);
        thread::spawn(move || {
            for event in output {
                if write_event(&writer, &event).is_err() {
                    break;
                }
            }
        })
    };
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if line.len() > MAX_MESSAGE {
            break;
        }
        let envelope: Envelope<Request> = match serde_json::from_str(&line) {
            Ok(envelope) => envelope,
            Err(error) => {
                let _ = events.send(Event::Error {
                    code: ErrorCode::InvalidRequest,
                    detail: error.to_string(),
                });
                continue;
            }
        };
        if let Err(error) = envelope.validate(&endpoint.capability) {
            let _ = events.send(Event::Error {
                code: if error.kind() == io::ErrorKind::PermissionDenied {
                    ErrorCode::Unauthorized
                } else {
                    ErrorCode::UnsupportedVersion
                },
                detail: error.to_string(),
            });
            continue;
        }
        if handle_request(envelope.body, endpoint.generation, sessions, &events).is_err() {
            let _ = events.send(Event::Error {
                code: ErrorCode::InvalidRequest,
                detail: "request failed".into(),
            });
        }
    }
    drop(events);
    let _ = writer_task.join();
    Ok(())
}

fn handle_request(
    request: Request,
    generation: Uuid,
    sessions: &Sessions,
    events: &mpsc::Sender<Event>,
) -> io::Result<()> {
    match request {
        Request::HostStatus => events
            .send(Event::HostReady { generation })
            .map_err(channel_error),
        Request::ListSessions => {
            let sessions = sessions.lock().map_err(lock_error)?;
            events
                .send(Event::Sessions {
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
            if sessions.lock().map_err(lock_error)?.contains_key(&id) {
                return events
                    .send(Event::SessionCreated { descriptor })
                    .map_err(channel_error);
            }
            let output_sessions = Arc::clone(sessions);
            let exit_sessions = Arc::clone(sessions);
            let terminal = TerminalBuilder::new()
                .size(GridSize {
                    rows: descriptor.rows as usize,
                    columns: descriptor.columns as usize,
                })
                .on_output(move |bytes| {
                    if let Ok(mut sessions) = output_sessions.lock()
                        && let Some(session) = sessions.get_mut(&id)
                        && let Some(chunk) = session.replay.append(bytes)
                    {
                        session.subscribers.retain(|subscriber| {
                            subscriber
                                .send(Event::SessionOutput {
                                    session_id: id,
                                    sequence: chunk.sequence,
                                    bytes: chunk.bytes.clone(),
                                })
                                .is_ok()
                        });
                    }
                })
                .on_exit(move |report| {
                    if let Ok(mut sessions) = exit_sessions.lock()
                        && let Some(session) = sessions.get_mut(&id)
                    {
                        session.subscribers.retain(|subscriber| {
                            subscriber
                                .send(Event::SessionExit {
                                    session_id: id,
                                    code: report.code,
                                })
                                .is_ok()
                        });
                    }
                })
                .connect(|sink| {
                    PtyTransport::spawn(
                        &PtyCommand::new(command.program)
                            .args(command.args)
                            .cwd(PathBuf::from(command.working_directory)),
                        sink,
                    )
                })
                .map_err(|error| io::Error::other(error.to_string()))?;
            let mut sessions = sessions.lock().map_err(lock_error)?;
            sessions.insert(
                id,
                HostSession {
                    descriptor: descriptor.clone(),
                    terminal,
                    replay: ReplayBuffer::new(2 * 1024 * 1024, 20_000)?,
                    subscribers: Vec::new(),
                },
            );
            events
                .send(Event::SessionCreated { descriptor })
                .map_err(channel_error)
        }
        Request::AttachSession {
            session_id,
            after_sequence,
        } => {
            let mut sessions = sessions.lock().map_err(lock_error)?;
            let session = sessions
                .get_mut(&session_id)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown session"))?;
            let replay = session
                .replay
                .after(after_sequence)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "replay gap"))?;
            for chunk in replay {
                events
                    .send(Event::SessionOutput {
                        session_id,
                        sequence: chunk.sequence,
                        bytes: chunk.bytes,
                    })
                    .map_err(channel_error)?;
            }
            session.subscribers.push(events.clone());
            Ok(())
        }
        Request::Input { session_id, bytes } => {
            let sessions = sessions.lock().map_err(lock_error)?;
            let session = sessions
                .get(&session_id)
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
            if let Some(session) = sessions.remove(&session_id) {
                drop(session);
            }
            Ok(())
        }
        Request::ShutdownHost => events.send(Event::ShutdownAccepted).map_err(channel_error),
    }
}

fn channel_error<T>(_: mpsc::SendError<T>) -> io::Error {
    io::Error::new(
        io::ErrorKind::BrokenPipe,
        "terminal host client disconnected",
    )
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
    let mut stream = stream.lock().map_err(lock_error)?;
    serde_json::to_writer(&mut *stream, &envelope)?;
    stream.write_all(b"\n")?;
    stream.flush()
}

fn write_event(stream: &Arc<Mutex<LocalSocketStream>>, event: &Event) -> io::Result<()> {
    let mut stream = stream.lock().map_err(lock_error)?;
    serde_json::to_writer(&mut *stream, event)?;
    stream.write_all(b"\n")?;
    stream.flush()
}

fn read_event(reader: &mut BufReader<LocalSocketStream>) -> io::Result<Event> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "terminal host closed",
        ));
    }
    serde_json::from_str(&line).map_err(io::Error::other)
}

fn endpoint_path() -> io::Result<PathBuf> {
    Ok(crate::platform::data_dir()?.join(ENDPOINT_FILE))
}
fn read_endpoint_file() -> io::Result<HostEndpoint> {
    Ok(serde_json::from_slice(&fs::read(endpoint_path()?)?)?)
}
fn write_endpoint(data: &Path, endpoint: &HostEndpoint) -> io::Result<()> {
    let path = data.join(ENDPOINT_FILE);
    fs::write(&path, serde_json::to_vec(endpoint)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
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
    let executable = std::env::current_exe()?;
    let host_executable = crate::platform::data_dir()?.join(format!(
        "terminal-host-{}{}",
        Uuid::new_v4(),
        if cfg!(windows) { ".exe" } else { "" }
    ));
    fs::copy(&executable, &host_executable)?;
    let mut command = Command::new(host_executable);
    if let Some(data) = crate::preview::data() {
        command.args([
            "--terminal-host-data",
            data.as_os_str().to_string_lossy().as_ref(),
        ]);
    } else {
        command.arg("--terminal-host");
    }
    let mut child: Child = command.spawn()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(endpoint) = read_endpoint_file()
            && LocalSocketStream::connect(socket_name(&endpoint.address)?).is_ok()
        {
            return Ok(endpoint);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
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

    pub(crate) fn after(&self, sequence: u64) -> Option<Vec<OutputChunk>> {
        let Some(first) = self.chunks.front().map(|chunk| chunk.sequence) else {
            return Some(Vec::new());
        };
        if sequence.saturating_add(1) < first {
            return None;
        }
        Some(
            self.chunks
                .iter()
                .filter(|chunk| chunk.sequence > sequence)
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
mod tests {
    use super::*;

    #[test]
    fn envelope_rejects_wrong_version_and_capability() {
        let mut envelope = Envelope::new("secret".into(), Request::HostStatus);
        assert!(envelope.validate("secret").is_ok());
        envelope.capability = "other".into();
        assert_eq!(
            envelope.validate("secret").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        envelope.capability = "secret".into();
        envelope.version += 1;
        assert_eq!(
            envelope.validate("secret").unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn envelope_round_trips_typed_requests_as_json() -> io::Result<()> {
        let envelope = Envelope::new(
            "secret".into(),
            Request::Resize {
                session_id: Uuid::new_v4(),
                rows: 32,
                columns: 120,
            },
        );
        let encoded = serde_json::to_vec(&envelope)?;
        let decoded: Envelope<Request> = serde_json::from_slice(&encoded)?;
        assert_eq!(decoded, envelope);
        Ok(())
    }

    #[test]
    fn replay_buffer_assigns_sequences_and_replays_recent_chunks() -> io::Result<()> {
        let mut replay = ReplayBuffer::new(8, 3)?;
        assert_eq!(replay.append(b"one\n").unwrap().sequence, 0);
        assert_eq!(replay.append(b"two\n").unwrap().sequence, 1);
        assert_eq!(replay.after(0).unwrap().len(), 1);
        assert_eq!(replay.after(1).unwrap().len(), 0);
        Ok(())
    }

    #[test]
    fn replay_buffer_reports_a_gap_after_old_output_is_trimmed() -> io::Result<()> {
        let mut replay = ReplayBuffer::new(5, 10)?;
        replay.append(b"one");
        replay.append(b"two");
        replay.append(b"three");
        assert!(replay.after(0).is_none());
        assert_eq!(replay.after(1).unwrap().len(), 1);
        Ok(())
    }

    #[test]
    fn replay_buffer_rejects_unbounded_configuration_and_chunks() {
        assert!(ReplayBuffer::new(0, 1).is_err());
        assert!(ReplayBuffer::new(1, 0).is_err());
        let mut replay = ReplayBuffer::new(2, 2).unwrap();
        assert!(replay.append(b"too large").is_none());
    }
}

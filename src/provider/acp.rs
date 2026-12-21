//! Bounded stdio transport for ACP setup and session metadata requests.

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

pub(super) mod session;

const MAX_FRAME: usize = 1024 * 1024;

pub(super) struct Client {
    child: Child,
    input: ChildStdin,
    frames: Option<Receiver<io::Result<Value>>>,
    reader: Option<JoinHandle<()>>,
    next_id: u64,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Initialization {
    protocol_version: u16,
    #[serde(default)]
    pub(super) agent_capabilities: Capabilities,
    pub(super) agent_info: Option<AgentInfo>,
    #[serde(default)]
    pub(super) auth_methods: Vec<AuthMethod>,
}

#[derive(Deserialize)]
pub(super) struct AuthMethod {
    pub(super) id: String,
}

#[derive(Deserialize)]
pub(super) struct AgentInfo {
    pub(super) name: String,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Capabilities {
    #[serde(default)]
    pub(super) load_session: bool,
}

impl Client {
    pub(super) fn spawn(command: &mut Command) -> io::Result<Self> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take().expect("ACP stdin is piped");
        let output = child.stdout.take().expect("ACP stdout is piped");
        #[cfg(windows)]
        let job = match crate::platform::attach_kill_on_close_job(&child) {
            Ok(job) => job,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        let (sender, frames) = mpsc::sync_channel(32);
        let reader = thread::Builder::new()
            .name("angelos-acp-stdout".into())
            .spawn(move || {
                let mut stream = BufReader::new(output);
                loop {
                    let frame = read_frame(&mut stream);
                    let done = frame.is_err();
                    if sender.send(frame).is_err() || done {
                        break;
                    }
                }
            });
        let reader = match reader {
            Ok(reader) => reader,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        Ok(Self {
            child,
            input,
            frames: Some(frames),
            reader: Some(reader),
            next_id: 1,
            #[cfg(windows)]
            job: Some(job),
        })
    }

    pub(super) fn initialize(&mut self, timeout: Duration) -> io::Result<Initialization> {
        let result: Initialization = self.request(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {},
                "clientInfo": {"name": "Angelos", "version": env!("CARGO_PKG_VERSION")}
            }),
            timeout,
        )?;
        if result.protocol_version != 1 {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Unsupported,
                "incompatibleAcpVersion",
            ));
        }
        Ok(result)
    }

    pub(super) fn request<T: DeserializeOwned>(
        &mut self,
        method: &str,
        params: impl Serialize,
        timeout: Duration,
    ) -> io::Result<T> {
        let id = self.next_id;
        self.next_id += 1;
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(crate::i18n::io_message(
                    io::ErrorKind::TimedOut,
                    "cliTimedOut",
                ));
            }
            let message = self
                .frames
                .as_ref()
                .expect("ACP reader is active")
                .recv_timeout(remaining)
                .map_err(|error| match error {
                    RecvTimeoutError::Timeout => {
                        crate::i18n::io_message(io::ErrorKind::TimedOut, "cliTimedOut")
                    }
                    RecvTimeoutError::Disconnected => {
                        crate::i18n::io_message(io::ErrorKind::UnexpectedEof, "acpSessionEnded")
                    }
                })??;
            if message.get("method").is_some() {
                if let Some(id) = message.get("id") {
                    self.write(&json!({"jsonrpc": "2.0", "id": id, "error": {
                        "code": -32601, "message": "Method not supported by this client"
                    }}))?;
                }
                continue;
            }
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(result) = message.get("result") {
                return serde::Deserialize::deserialize(result).map_err(io::Error::other);
            }
            let code = message["error"]["code"].as_i64().unwrap_or(-32603);
            if code == -32000 {
                return Err(crate::i18n::io_message(
                    io::ErrorKind::PermissionDenied,
                    "providerSignInRequired",
                ));
            }
            return Err(io::Error::other(crate::i18n::UiError::with_args(
                "acpRequestFailed",
                [("method", method.to_owned()), ("code", code.to_string())],
            )));
        }
    }

    fn write(&mut self, message: &Value) -> io::Result<()> {
        let mut frame = serde_json::to_vec(message)?;
        if frame.len() >= MAX_FRAME {
            return Err(crate::i18n::io_message(
                io::ErrorKind::InvalidInput,
                "acpFrameTooLarge",
            ));
        }
        frame.push(b'\n');
        self.input.write_all(&frame)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.frames.take();
        #[cfg(windows)]
        self.job.take();
        #[cfg(target_os = "linux")]
        if let Some(group) = rustix::process::Pid::from_raw(self.child.id() as i32) {
            let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        // A grandchild can retain stdout after the server exits. Join only once
        // it closes, so closing an Angelos tab never waits for that grandchild.
        if let Some(reader) = self.reader.take()
            && reader.is_finished()
        {
            let _ = reader.join();
        }
    }
}

fn read_frame(input: &mut impl BufRead) -> io::Result<Value> {
    let mut line = Vec::new();
    input.take(MAX_FRAME as u64).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Err(crate::i18n::io_message(
            io::ErrorKind::UnexpectedEof,
            "acpSessionEnded",
        ));
    }
    if line.last() != Some(&b'\n') {
        return Err(crate::i18n::io_message(
            io::ErrorKind::InvalidData,
            "acpInvalidFrame",
        ));
    }
    let message: Value = serde_json::from_slice(&line)?;
    if message["jsonrpc"] != "2.0" {
        return Err(crate::i18n::io_message(
            io::ErrorKind::InvalidData,
            "invalidJsonRpcVersion",
        ));
    }
    Ok(message)
}

#[cfg(test)]
#[test]
fn frames_accept_unicode_and_crlf_and_reject_unterminated_or_oversize_data() {
    let valid = "{\"jsonrpc\":\"2.0\",\"result\":\"ação\"}\r\n";
    assert_eq!(read_frame(&mut valid.as_bytes()).unwrap()["result"], "ação");
    assert!(read_frame(&mut &b"{}"[..]).is_err());
    let oversized = [vec![b' '; MAX_FRAME], vec![b'\n']].concat();
    assert!(read_frame(&mut oversized.as_slice()).is_err());
}

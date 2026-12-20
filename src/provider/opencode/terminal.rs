use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use gpui_pre_reqwest::{StatusCode, Url, blocking::Client, redirect::Policy};
use gpui_terminal::PtyCommand;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{DelegationControl, DelegationEndpoint, DelegationTarget, UsageSource, server};
use crate::usage::{self, AccountIdentity, TokenCounts, TokenUsage};

const ACTIVE: &str = "angelos-opencode-terminal.json";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const REPLY_TIMEOUT: Duration = Duration::from_secs(110);

pub(super) struct Terminal {
    active: PathBuf,
    _runtime: tempfile::TempDir,
    _server: server::Server,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Address {
    port_file: PathBuf,
    token: String,
    #[serde(default)]
    workspace_session: Option<uuid::Uuid>,
    #[serde(default)]
    checkout: Option<crate::live::CheckoutIdentity>,
}

impl Terminal {
    pub(super) fn attach(
        home: &Path,
        server: server::Server,
        terminal: PtyCommand,
        directory: &Path,
        checkout: Option<(uuid::Uuid, &Path)>,
    ) -> io::Result<(PtyCommand, Self)> {
        let runtime = tempfile::Builder::new()
            .prefix("angelos-tui-")
            .tempdir_in(home)?;
        let plugin = runtime.path().join("terminal.mjs");
        fs::write(&plugin, include_bytes!("terminal.mjs"))?;
        let plugin = Url::from_file_path(plugin).map_err(|_| {
            crate::i18n::io_message(io::ErrorKind::Other, "opencodeInvalidPluginPath")
        })?;
        let config = runtime.path().join("tui.json");
        fs::write(
            &config,
            serde_json::to_vec(&json!({"plugin": [plugin.as_str()]}))?,
        )?;
        let address = Address {
            port_file: runtime.path().join("port"),
            token: uuid::Uuid::new_v4().simple().to_string(),
            workspace_session: checkout.map(|(chat, _)| chat),
            checkout: checkout
                .map(|(_, path)| crate::live::CheckoutIdentity::capture(path))
                .transpose()?,
        };
        let terminal = terminal
            .env("HOME", runtime.path())
            .env("USERPROFILE", runtime.path())
            .env("XDG_CONFIG_HOME", runtime.path().join("config"))
            .env("OPENCODE_TUI_CONFIG", config)
            .env("ANGELOS_OPENCODE_RELAY_FILE", &address.port_file)
            .env("ANGELOS_OPENCODE_RELAY_TOKEN", &address.token)
            .env("ANGELOS_OPENCODE_SERVER_URL", &server.url)
            .env("ANGELOS_OPENCODE_DIRECTORY", directory)
            .env("OPENCODE_SERVER_PASSWORD", &server.password);
        let active = home.join(ACTIVE);
        crate::accounts::write_atomic(&active, &serde_json::to_vec(&address)?)?;
        Ok((
            terminal,
            Self {
                active,
                _runtime: runtime,
                _server: server,
            },
        ))
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.active);
    }
}

impl DelegationEndpoint for super::OpenCode {
    fn capture(&self, home: &Path) -> io::Result<Box<dyn DelegationTarget>> {
        let mut target = Target::connect(home)?;
        target.conversation = target.current_conversation()?;
        Ok(Box::new(target))
    }
}

struct Target {
    active: PathBuf,
    address: Address,
    port: u16,
    client: Client,
    conversation: String,
}

impl Target {
    fn connect(home: &Path) -> io::Result<Self> {
        check_open(home)?;
        let active = home.join(ACTIVE);
        let address = read_address(&active)?;
        let port = fs::read_to_string(&address.port_file)?
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|&port| port != 0)
            .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Other, "opencodeInvalidPort"))?;
        Ok(Self {
            active,
            address,
            port,
            client: Client::builder()
                .no_proxy()
                .redirect(Policy::none())
                .timeout(REQUEST_TIMEOUT)
                .build()
                .map_err(io::Error::other)?,
            conversation: String::new(),
        })
    }

    fn request(
        &self,
        path: &str,
        body: Option<Value>,
    ) -> io::Result<gpui_pre_reqwest::blocking::Response> {
        if let Some(checkout) = &self.address.checkout {
            checkout.validate()?;
        }
        if read_address(&self.active)? != self.address {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "opencodeTerminalReopened",
            ));
        }
        let url = format!("http://127.0.0.1:{}{path}", self.port);
        let request = match body {
            Some(body) => self
                .client
                .post(url)
                .header("Content-Type", "application/json")
                .body(body.to_string()),
            None => self.client.get(url),
        };
        request
            .bearer_auth(&self.address.token)
            .send()
            .map_err(io::Error::other)
    }

    fn read_usage(&self) -> io::Result<UsageObservation> {
        let first = self.request("/usage", None);
        let timed_out = match &first {
            Ok(response) => response.status() == StatusCode::GATEWAY_TIMEOUT,
            Err(error) => error
                .get_ref()
                .and_then(|source| source.downcast_ref::<gpui_pre_reqwest::Error>())
                .is_some_and(|error| error.is_timeout()),
        };
        if timed_out {
            return decode(self.request("/usage", None)?);
        }
        decode(first?)
    }

    fn current_conversation(&self) -> io::Result<String> {
        let result: Value = decode(self.request("/conversation", None)?)?;
        result
            .get("conversation")
            .and_then(Value::as_str)
            .filter(|id| server::valid_session(id))
            .map(str::to_owned)
            .ok_or_else(|| {
                crate::i18n::io_message(io::ErrorKind::Other, "opencodeNoSelectedConversation")
            })
    }
}

impl DelegationTarget for Target {
    fn conversation(&self) -> &str {
        &self.conversation
    }

    fn context(&self) -> io::Result<Value> {
        self.check_conversation(None)?;
        Ok(
            json!({"thread_id": self.conversation, "workspace_session": self.address.workspace_session}),
        )
    }

    fn check_workspace(&self, chat: uuid::Uuid, path: &Path) -> io::Result<()> {
        if self.address.workspace_session != Some(chat)
            || self.address.checkout.as_ref()
                != Some(&crate::live::CheckoutIdentity::capture(path)?)
        {
            return Err(io::Error::other(
                "The live OpenCode conversation belongs to a different checkout or chat.",
            ));
        }
        Ok(())
    }

    fn check_conversation(&self, expected: Option<&str>) -> io::Result<()> {
        if expected.is_some_and(|id| id != self.conversation)
            || self.current_conversation()? != self.conversation
        {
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
        control: Option<&DelegationControl>,
    ) -> io::Result<Vec<String>> {
        self.check_conversation(None)?;
        let message = message_id()?;
        if let Some(control) = control {
            control.begin_send()?;
        }
        let response = self.request(
            "/submit",
            Some(json!({
                "session": self.conversation,
                "message": message,
                "text": format!("Mensagem de {sender} pelo Angelos:\n\n{body}"),
            })),
        )?;
        if response.status() == StatusCode::CONFLICT {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "opencodeConversationBusy",
            ));
        }
        if response.status() != StatusCode::ACCEPTED {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "opencodeDelegationNotAccepted",
            ));
        }
        if let Some(control) = control {
            control.mark_running(&message);
        }
        let reply = format!("/reply?session={}&message={message}", self.conversation);
        let deadline = Instant::now() + REPLY_TIMEOUT;
        while Instant::now() < deadline {
            match self.request(&reply, None) {
                Ok(response)
                    if matches!(
                        response.status(),
                        StatusCode::NO_CONTENT | StatusCode::GATEWAY_TIMEOUT
                    ) => {}
                Ok(response) => return decode(response),
                Err(error)
                    if error
                        .get_ref()
                        .and_then(|source| source.downcast_ref::<gpui_pre_reqwest::Error>())
                        .is_some_and(|error| error.is_timeout()) => {}
                Err(error) => return Err(error),
            }
            thread::sleep(Duration::from_millis(350));
        }
        Err(crate::i18n::io_message(
            io::ErrorKind::TimedOut,
            "opencodeDelegationTimeout",
        ))
    }
}

impl UsageSource for super::OpenCode {
    fn refresh_open_session(&self, home: &Path, _manual: bool) -> io::Result<()> {
        let target = Target::connect(home)?;
        let observation = target.read_usage()?;
        if !server::valid_session(&observation.conversation) {
            return Err(crate::i18n::io_message(
                io::ErrorKind::InvalidData,
                "opencodeInvalidConversationData",
            ));
        }
        if let Some(total) = observation.total {
            let tokens = TokenUsage {
                total: total.into(),
                last: observation.last.map(Into::into).unwrap_or_default(),
                model_context_window: None,
            };
            if usage::read(home, Some(&observation.conversation))
                .tokens
                .as_ref()
                != Some(&tokens)
            {
                usage::save_tokens(home, &observation.conversation, tokens)?;
            }
        }
        Ok(())
    }

    fn refresh_closed_profile(&self, _home: &Path, _manual: bool) -> io::Result<()> {
        Ok(())
    }

    fn identity(&self, _home: &Path) -> io::Result<Option<AccountIdentity>> {
        Ok(None)
    }

    fn session_open(&self, home: &Path) -> bool {
        check_open(home).is_ok()
    }

    fn usage_conversation(&self, home: &Path) -> Option<String> {
        check_open(home).ok()?;
        let address = read_address(&home.join(ACTIVE)).ok()?;
        let id = fs::read_to_string(address.port_file.with_extension("conversation")).ok()?;
        server::valid_session(&id).then_some(id)
    }
}

#[derive(Deserialize)]
struct UsageObservation {
    conversation: String,
    total: Option<NativeTokens>,
    last: Option<NativeTokens>,
}

#[derive(Deserialize)]
struct NativeTokens {
    input: u64,
    output: u64,
    reasoning: u64,
    cache: NativeCache,
}

#[derive(Deserialize)]
struct NativeCache {
    read: u64,
    write: u64,
}

impl From<NativeTokens> for TokenCounts {
    fn from(tokens: NativeTokens) -> Self {
        // OpenCode reports uncached input and visible output separately.
        let input = tokens
            .input
            .saturating_add(tokens.cache.read)
            .saturating_add(tokens.cache.write);
        let output = tokens.output.saturating_add(tokens.reasoning);
        Self {
            input_tokens: input,
            cached_input_tokens: tokens.cache.read,
            output_tokens: output,
            reasoning_output_tokens: tokens.reasoning,
            total_tokens: input.saturating_add(output),
        }
    }
}

fn check_open(home: &Path) -> io::Result<()> {
    let lock = fs::OpenOptions::new()
        .write(true)
        .open(home.join("angelos-session.lock"))?;
    match lock.try_lock() {
        Err(fs::TryLockError::WouldBlock) => Ok(()),
        Err(error) => Err(error.into()),
        Ok(()) => Err(crate::i18n::io_message(
            io::ErrorKind::Other,
            "opencodeTerminalClosed",
        )),
    }
}

fn read_address(path: &Path) -> io::Result<Address> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn decode<T: serde::de::DeserializeOwned>(
    response: gpui_pre_reqwest::blocking::Response,
) -> io::Result<T> {
    use io::Read;
    let response = response.error_for_status().map_err(io::Error::other)?;
    Ok(serde_json::from_reader(response.take(1024 * 1024))?)
}

fn message_id() -> io::Result<String> {
    // OpenCode orders messages by ID. Match its six-byte ascending time prefix.
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    let prefix = (time.as_millis() << 12) & 0xffff_ffff_ffff;
    Ok(format!(
        "msg_{prefix:012x}{}",
        &uuid::Uuid::new_v4().simple().to_string()[..14]
    ))
}

#[cfg(test)]
#[test]
fn usage_retries_only_the_read_after_a_gateway_timeout() -> io::Result<()> {
    with_test_relay(
        &[
            ("GET /usage", "504 Gateway Timeout", ""),
            (
                "GET /usage",
                "200 OK",
                r#"{"conversation":"ses_fixture","total":{"input":5,"output":2,"reasoning":0,"cache":{"read":0,"write":0}}}"#,
            ),
        ],
        |target| {
            let observation = target.read_usage()?;
            assert_eq!(observation.conversation, "ses_fixture");
            assert_eq!(observation.total.expect("usage counter").input, 5);
            Ok(())
        },
    )
}

#[cfg(test)]
#[test]
fn delegation_retries_reply_read_without_resubmitting() -> io::Result<()> {
    with_test_relay(
        &[
            (
                "GET /conversation",
                "200 OK",
                r#"{"conversation":"ses_fixture"}"#,
            ),
            ("POST /submit", "202 Accepted", ""),
            ("GET /reply?", "504 Gateway Timeout", ""),
            ("GET /reply?", "200 OK", r#"["fixture response"]"#),
        ],
        |target| {
            assert_eq!(
                Box::new(target).send("sender", "test message", None)?,
                ["fixture response"]
            );
            Ok(())
        },
    )
}

#[cfg(test)]
fn with_test_relay(
    responses: &'static [(&str, &str, &str)],
    exercise: impl FnOnce(Target) -> io::Result<()>,
) -> io::Result<()> {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{Ipv4Addr, TcpListener},
    };

    let fixture = tempfile::tempdir()?;
    let active = fixture.path().join(ACTIVE);
    let address = Address {
        port_file: fixture.path().join("port"),
        token: "fixture".into(),
        workspace_session: None,
        checkout: None,
    };
    fs::write(&active, serde_json::to_vec(&address)?)?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let target = Target {
        active,
        address,
        port: listener.local_addr()?.port(),
        client: Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .map_err(io::Error::other)?,
        conversation: "ses_fixture".into(),
    };
    let relay = thread::spawn(move || -> io::Result<()> {
        for &(path, status, body) in responses {
            let (mut socket, _) = listener.accept()?;
            socket.set_read_timeout(Some(Duration::from_secs(2)))?;
            let mut request = BufReader::new(&socket);
            let mut line = String::new();
            request.read_line(&mut line)?;
            assert!(line.starts_with(path), "{line}");
            let mut body_len = 0;
            loop {
                line.clear();
                request.read_line(&mut line)?;
                let line = line.trim();
                if line.is_empty() {
                    break;
                }
                if let Some((key, value)) = line.split_once(':')
                    && key.eq_ignore_ascii_case("content-length")
                {
                    body_len = value.trim().parse().map_err(io::Error::other)?;
                }
            }
            request.read_exact(&mut vec![0; body_len])?;
            write!(
                socket,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )?;
        }
        Ok(())
    });
    exercise(target)?;
    relay.join().expect("fixture relay")?;
    Ok(())
}

use std::{
    io::{self, BufRead, BufReader, Read},
    net::SocketAddrV4,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use gpui_pre_reqwest::{blocking::Client, redirect::Policy};
use serde::Deserialize;

const STARTUP_TIMEOUT: Duration = Duration::from_secs(20);

pub(super) struct Server {
    child: Child,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
    pub(super) url: String,
    pub(super) password: String,
    http: Client,
}

impl Server {
    pub(super) fn start(mut command: Command, cwd: &Path) -> io::Result<Self> {
        let http = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(STARTUP_TIMEOUT)
            .build()
            .map_err(io::Error::other)?;
        let password = uuid::Uuid::new_v4().simple().to_string();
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
        let child = command
            .args(["serve", "--pure", "--hostname", "127.0.0.1", "--port", "0"])
            .current_dir(cwd)
            .env("OPENCODE_SERVER_PASSWORD", &password)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut server = Self {
            child,
            #[cfg(windows)]
            job: None,
            url: String::new(),
            password,
            http,
        };
        #[cfg(windows)]
        {
            server.job = Some(crate::platform::attach_kill_on_close_job(&server.child)?);
        }
        let stdout = server.child.stdout.take().expect("server stdout is piped");
        let (sender, receiver) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("angelos-opencode-stdout".into())
            .spawn(move || {
                let mut stream = BufReader::new(stdout);
                let mut line = String::new();
                let address = stream
                    .by_ref()
                    .take(1024)
                    .read_line(&mut line)
                    .and_then(|_| server_address(&line));
                let _ = sender.send(address);
                let _ = io::copy(&mut stream, &mut io::sink());
            })?;
        let address = receiver.recv_timeout(STARTUP_TIMEOUT).map_err(|_| {
            io::Error::new(io::ErrorKind::TimedOut, "O servidor OpenCode não iniciou.")
        })??;
        server.url = format!("http://{address}");
        #[derive(Deserialize)]
        struct HealthResponse {
            healthy: bool,
            version: String,
        }
        let health: HealthResponse = server.request("/global/health", false)?;
        if !health.healthy || !semver::Version::parse(&health.version).is_ok_and(|v| v.major == 1) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Este conector requer OpenCode 1.x.",
            ));
        }
        Ok(server)
    }

    pub(super) fn session(&self, cwd: &Path, saved: Option<&str>) -> io::Result<(String, PathBuf)> {
        #[derive(Deserialize)]
        struct Session {
            id: String,
            directory: PathBuf,
        }
        let session: Session = match saved {
            Some(id) if valid_session(id) => self.request(&format!("/session/{id}"), false)?,
            Some(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "ID de conversa do OpenCode inválido.",
                ));
            }
            None => self.request("/session", true)?,
        };
        if !valid_session(&session.id)
            || saved.is_some_and(|id| id != session.id)
            || session.directory.canonicalize()? != cwd.canonicalize()?
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "O OpenCode retornou outra conversa.",
            ));
        }
        Ok((session.id, session.directory))
    }

    fn request<T: serde::de::DeserializeOwned>(&self, path: &str, create: bool) -> io::Result<T> {
        let url = format!("{}{path}", self.url);
        let request = if create {
            self.http
                .post(url)
                .header("Content-Type", "application/json")
                .body("{}")
        } else {
            self.http.get(url)
        };
        let response = request
            .basic_auth("opencode", Some(&self.password))
            .send()
            .and_then(|response| response.error_for_status())
            .map_err(io::Error::other)?;
        Ok(serde_json::from_reader(response.take(1024 * 1024))?)
    }
}

fn server_address(line: &str) -> io::Result<SocketAddrV4> {
    line.split_whitespace()
        .last()
        .and_then(|url| url.strip_prefix("http://"))
        .and_then(|address| address.parse::<SocketAddrV4>().ok())
        .filter(|address| address.ip().is_loopback() && address.port() != 0)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Endereço local do OpenCode inválido.",
            )
        })
}

pub(super) fn valid_session(id: &str) -> bool {
    id.strip_prefix("ses_").is_some_and(|suffix| {
        !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}

impl Drop for Server {
    fn drop(&mut self) {
        #[cfg(windows)]
        self.job.take();
        #[cfg(target_os = "linux")]
        if let Some(group) = rustix::process::Pid::from_raw(self.child.id() as i32) {
            let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

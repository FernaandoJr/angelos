use super::*;

enum RpcTransport<'a> {
    Socket(Box<WebSocket<TcpStream>>),
    Stdio {
        input: Box<dyn Write + 'a>,
        output: Box<dyn BufRead + 'a>,
    },
}

#[derive(Debug)]
pub(super) struct RpcRejection(String);

impl std::fmt::Display for RpcRejection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for RpcRejection {}

pub(super) struct Rpc<'a> {
    transport: RpcTransport<'a>,
    next_id: u64,
    pub(super) deadline: Instant,
}

pub(super) fn connect_relay_upstream(
    endpoint: &Endpoint,
    stopped: &AtomicBool,
) -> io::Result<WebSocket<TcpStream>> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match connect_socket(endpoint) {
            Ok(socket) => return Ok(socket),
            Err(_) if !stopped.load(Ordering::Acquire) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(60));
            }
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("Codex upstream WebSocket handshake: {error}"),
                ));
            }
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
    pub(super) fn run_automatic_window_turn(&mut self, thread: &str) -> io::Result<()> {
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

    pub(super) fn connect(endpoint: &Endpoint) -> io::Result<Self> {
        Self::connect_until(endpoint, Instant::now() + Duration::from_secs(2))
    }

    pub(super) fn connect_until(endpoint: &Endpoint, deadline: Instant) -> io::Result<Self> {
        Self::initialize(
            RpcTransport::Socket(Box::new(connect_socket(endpoint)?)),
            deadline,
        )
    }

    pub(super) fn over_stdio(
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

    pub(super) fn write(&mut self, message: Value) -> io::Result<()> {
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

    pub(super) fn read(&mut self) -> io::Result<Value> {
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
                    return Err(crate::i18n::io_message(
                        io::ErrorKind::Other,
                        "codexSessionClosed",
                    ));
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

    pub(super) fn call(&mut self, method: &str, params: Value) -> io::Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        self.write(json!({"jsonrpc":"2.0","method":method,"id":id,"params":params}))?;
        loop {
            let mut message = self.read()?;
            if message["id"] != id {
                continue;
            }
            if let Some(error) = message.get("error") {
                return Err(io::Error::other(RpcRejection(format!(
                    "Codex {method}: {error}"
                ))));
            }
            return Ok(message["result"].take());
        }
    }
}

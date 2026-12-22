use super::*;

const QUEUE_WAIT: Duration = Duration::from_secs(40);
const REPLY_WAIT: Duration = Duration::from_secs(114);
const QUEUE_TICKET_TTL: Duration = QUEUE_WAIT
    .saturating_add(REPLY_WAIT)
    .saturating_add(Duration::from_secs(5));

pub(super) struct QueueTicket(pub(super) PathBuf);

impl Drop for QueueTicket {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub(super) fn queue_directory(endpoint: &Endpoint) -> PathBuf {
    endpoint.token_file.with_file_name("delegation-queue")
}

pub(super) fn queue_head(directory: &Path) -> io::Result<Option<PathBuf>> {
    let mut head: Option<(SystemTime, PathBuf)> = None;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let modified = metadata.modified()?;
        if modified.elapsed().is_ok_and(|age| age > QUEUE_TICKET_TTL) {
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
    control: Option<&crate::delegations::DelegationControl>,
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
        if control.is_some_and(crate::delegations::DelegationControl::cancelled) {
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
            if checkout.git_dir.is_none() {
                return Ok(info);
            }
            let repo = crate::git::Repository::discover(&checkout.root)?;
            let rows = repo.checkouts()?;
            let row = rows
                .iter()
                .find(|row| row.path.canonicalize().as_ref().ok() == Some(&repo.root))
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
            return Err(io::Error::other(
                "The live Codex conversation belongs to a different checkout or chat.",
            ));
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
    control: Option<&crate::delegations::DelegationControl>,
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

pub(super) fn thread_is_active(rpc: &mut Rpc<'_>, thread: &str) -> io::Result<bool> {
    let state = rpc.call(
        "thread/read",
        json!({"threadId": thread, "includeTurns": false}),
    )?;
    Ok(state["thread"]["status"]["type"] == "active")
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

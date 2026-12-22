use super::*;

pub(super) struct RelayContext<'a> {
    pub(super) endpoint: &'a Endpoint,
    pub(super) home: &'a Path,
    pub(super) checkpoint: &'a Path,
    pub(super) cwd: Option<&'a Path>,
    pub(super) relocate_thread: Option<&'a str>,
    pub(super) stopped: &'a AtomicBool,
    pub(super) state: &'a RelayState,
    pub(super) permissions: CodexPermissions,
}

pub(super) fn run_relay(listener: TcpListener, context: RelayContext<'_>) {
    let RelayContext {
        endpoint,
        home,
        stopped,
        state,
        ..
    } = &context;
    while !stopped.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Err(error) = relay_terminal(stream, &context)
                    && !stopped.load(Ordering::Acquire)
                {
                    diagnostics::event(
                        "codex.relay.error",
                        json!({
                            "profile": diagnostics::profile(home),
                            "chat": endpoint.workspace_session,
                            "kind": format!("{:?}", error.kind()),
                            "detail": error.to_string(),
                        }),
                    );
                }
                state
                    .approvals
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clear();
                state
                    .quota_fallback
                    .turn_pending
                    .store(false, Ordering::Release);
                state
                    .quota_fallback
                    .failure
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .take();
                if let Err(error) = endpoint.clear_binding() {
                    eprintln!("Vínculo da conversa Codex: {error}");
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                eprintln!("Servidor local do terminal Codex: {error}");
                return;
            }
        }
    }
}

fn relay_terminal(stream: TcpStream, context: &RelayContext<'_>) -> io::Result<()> {
    let RelayContext {
        endpoint,
        home,
        checkpoint: checkpoint_path,
        cwd,
        relocate_thread,
        stopped,
        state,
        permissions,
    } = *context;
    let RelayState {
        approvals,
        completed_turn,
        unfinished_work,
        turn_status,
        quota_fallback,
        selected_thread,
    } = state;
    let bearer = format!(
        "Bearer {}",
        fs::read_to_string(&endpoint.token_file)?.trim()
    );
    // The listener is polled, but the accepted stream must wait for the
    // complete handshake even on platforms that inherit nonblocking mode.
    stream.set_nonblocking(false)?;
    let handshake_timeout = Duration::from_secs(3);
    stream.set_read_timeout(Some(handshake_timeout))?;
    stream.set_write_timeout(Some(handshake_timeout))?;
    let mut terminal =
        tungstenite::accept_hdr(stream, move |request: &Request, response: Response| {
            if request
                .headers()
                .get(AUTHORIZATION)
                .and_then(|value| value.to_str().ok())
                == Some(bearer.as_str())
            {
                return Ok(response);
            }
            let mut error = ErrorResponse::new(None);
            *error.status_mut() = StatusCode::UNAUTHORIZED;
            Err(error)
        })
        .map_err(|error| io::Error::other(format!("Terminal WebSocket handshake: {error}")))?;
    let mut server = connect_relay_upstream(endpoint, stopped)?;
    for socket in [&terminal, &server] {
        socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(15)))?;
        socket.get_ref().set_nodelay(true)?;
    }

    let mut selection_requests = Vec::new();
    let mut selected: Option<TrackedThread> = None;
    let mut apply_launch_permissions = true;
    let mut checkpoint_id = None;
    let mut next_checkpoint = None;
    let mut pending_turn = None;
    let mut active_turn = Value::Null;
    let mut pending_plan = false;
    while !stopped.load(Ordering::Acquire) {
        if let Some(mut message) = read_frame(&mut terminal)? {
            let mut turn_binding = None;
            if let Some(mut request) = json_frame(&message) {
                log_packet(home, "to_codex", &request, message.len());
                match request["method"].as_str() {
                    Some("turn/start") => {
                        turn_binding = Some(endpoint.binding_lock()?);
                        pending_turn = request.get("id").cloned();
                        quota_fallback.turn_pending.store(true, Ordering::Release);
                        quota_fallback
                            .failure
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .take();
                    }
                    Some("thread/start" | "thread/resume" | "thread/fork")
                        if request.get("id").is_some() =>
                    {
                        let _guard = endpoint.binding_lock()?;
                        endpoint.clear_binding()?;
                        active_turn = Value::Null;
                        pending_plan = false;
                        unfinished_work.store(false, Ordering::Release);
                        *selected_thread
                            .lock()
                            .unwrap_or_else(|error| error.into_inner()) = None;
                        selection_requests.push(request["id"].clone());
                        if apply_launch_permissions {
                            permissions.configure_thread(&mut request["params"]);
                        }
                        if let (Some(thread), Some(cwd)) = (relocate_thread, cwd)
                            && request["method"] == "thread/resume"
                            && request["params"]["threadId"] == thread
                        {
                            request["params"]["cwd"] =
                                json!(crate::platform::terminal_directory(cwd));
                        }
                        message = Message::Text(request.to_string().into());
                    }
                    _ => {}
                }
            }
            if stopped.load(Ordering::Acquire) || !forward_frame(&mut server, message)? {
                break;
            }
            drop(turn_binding);
        }

        if let Some(message) = read_frame(&mut server)? {
            if let Some(response) = json_frame(&message) {
                log_packet(home, "from_codex", &response, message.len());
                if pending_turn.is_some() && pending_turn.as_ref() == response.get("id") {
                    pending_turn = None;
                    if response.get("error").is_some() {
                        quota_fallback.turn_pending.store(false, Ordering::Release);
                    }
                }
                crate::usage::observe_codex(home, &response);
                if response["method"] == "account/rateLimits/updated" {
                    crate::account_rotation::desktop::notify(home);
                }
                observe_approval(approvals, &response);
                if checkpoint_id.as_ref() == response.get("id") && checkpoint_id.is_some() {
                    checkpoint_id = None;
                    if let Some(thread) = selected.as_mut() {
                        thread.observe_rollout(&response["result"]["thread"]);
                        thread.checkpoint(checkpoint_path)?;
                    }
                    continue;
                }
                if let Some(index) = selection_requests
                    .iter()
                    .position(|id| id == &response["id"])
                {
                    selection_requests.remove(index);
                    let record = &response["result"]["thread"];
                    if let Some(id) = record["id"].as_str()
                        && cwd.is_none_or(|cwd| thread_in_checkout(record, cwd))
                    {
                        if apply_launch_permissions {
                            apply_launch_permissions = false;
                            let result = &response["result"];
                            diagnostics::event(
                                "codex.permissions.applied",
                                json!({
                                    "profile": diagnostics::profile(home), "thread": id,
                                    "requested_approval_policy": permissions.approval_policy,
                                    "requested_sandbox": permissions.sandbox,
                                    "approval_policy": result["approvalPolicy"].as_str(),
                                    "sandbox": result["sandbox"]["type"].as_str(),
                                }),
                            );
                        }
                        if let Some(path) = record["path"]
                            .as_str()
                            .map(Path::new)
                            .filter(|path| path.is_file())
                            && let Err(error) = crate::usage::seed_tokens(home, id, path)
                        {
                            diagnostics::event(
                                "usage.history_failed",
                                json!({"profile": diagnostics::profile(home), "kind": format!("{:?}", error.kind())}),
                            );
                        }
                        let mut thread = TrackedThread {
                            id: id.to_owned(),
                            rollout: None,
                            checkpointed: false,
                        };
                        thread.observe_rollout(record);
                        thread.checkpoint(checkpoint_path)?;
                        if selected
                            .as_ref()
                            .is_none_or(|previous| previous.id != thread.id)
                        {
                            let saved = TurnStatus::restore(home, &thread.id);
                            let status = record["turns"]
                                .as_array()
                                .and_then(|turns| turns.last())
                                .map(TurnStatus::from_turn)
                                .or(saved)
                                .unwrap_or_default();
                            if saved.unwrap_or_default() != status {
                                status.save(home, &thread.id);
                            }
                            turn_status.store(status as u8, Ordering::Relaxed);
                        }
                        selected = Some(thread);
                        next_checkpoint = None;
                    } else if record["id"].is_string() {
                        selected = None;
                        turn_status.store(TurnStatus::Idle as u8, Ordering::Relaxed);
                        checkpoint_id = None;
                        next_checkpoint = None;
                    }
                    if selection_requests.is_empty()
                        && let Some(thread) = &selected
                    {
                        let _guard = endpoint.binding_lock()?;
                        accounts::write_atomic(
                            &endpoint.active_thread_path(),
                            thread.id.as_bytes(),
                        )?;
                        *selected_thread
                            .lock()
                            .unwrap_or_else(|error| error.into_inner()) = Some(thread.id.clone());
                        record_activity(endpoint, &json!({"threadId":thread.id}));
                        if thread.checkpointed
                            && turn_status.load(Ordering::Relaxed) != TurnStatus::Working as u8
                            && usage::read(home, None)
                                .limits
                                .is_some_and(|limits| limits.exhausted(usage::now()))
                        {
                            *quota_fallback
                                .failure
                                .lock()
                                .unwrap_or_else(|error| error.into_inner()) = Some(QuotaFailure {
                                thread: thread.id.clone(),
                                completed_turn: completed_turn.load(Ordering::Acquire),
                            });
                        }
                    }
                }
                if !active_turn.is_null()
                    && response["method"] == "turn/plan/updated"
                    && response["params"]["turnId"] == active_turn
                {
                    pending_plan = plan_has_unfinished_steps(&response["params"]["plan"]);
                }
                if matches!(
                    response["method"].as_str(),
                    Some("turn/started" | "turn/completed")
                ) && let Some(thread) = &mut selected
                    && response["params"]["threadId"] == thread.id
                {
                    record_activity(endpoint, &response["params"]);
                    let status = if response["method"] == "turn/completed" {
                        let turn = &response["params"]["turn"];
                        let completed = turn["status"] == "completed";
                        let interrupted = is_quota_failure(turn);
                        unfinished_work.store(
                            interrupted
                                || (completed
                                    && !active_turn.is_null()
                                    && turn["id"] == active_turn
                                    && pending_plan),
                            Ordering::Release,
                        );
                        active_turn = Value::Null;
                        pending_plan = false;
                        let sequence = COMPLETED_TURN_SEQUENCE.fetch_add(1, Ordering::Relaxed) + 1;
                        completed_turn.store(sequence, Ordering::Release);
                        // Codex can finish the turn that uses the last of the quota.
                        // Switch at that boundary without requiring another failed prompt.
                        let exhausted = completed
                            && usage::read(home, None)
                                .limits
                                .is_some_and(|limits| limits.exhausted(usage::now()));
                        if interrupted || exhausted {
                            *quota_fallback
                                .failure
                                .lock()
                                .unwrap_or_else(|error| error.into_inner()) = Some(QuotaFailure {
                                thread: thread.id.clone(),
                                completed_turn: sequence,
                            });
                        }
                        TurnStatus::from_turn(&response["params"]["turn"])
                    } else {
                        active_turn = response["params"]["turn"]["id"].clone();
                        pending_plan = false;
                        unfinished_work.store(false, Ordering::Release);
                        quota_fallback
                            .failure
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .take();
                        TurnStatus::Working
                    };
                    status.save(home, &thread.id);
                    turn_status.store(status as u8, Ordering::Relaxed);
                    quota_fallback.turn_pending.store(false, Ordering::Release);
                    if response["method"] == "turn/completed" {
                        crate::account_rotation::desktop::notify(home);
                    }
                    thread.checkpoint(checkpoint_path)?;
                    if !thread.checkpointed {
                        next_checkpoint = Some(Instant::now());
                    }
                }
            }
            if !forward_frame(&mut terminal, message)? {
                break;
            }
        }

        if selection_requests.is_empty()
            && checkpoint_id.is_none()
            && next_checkpoint.is_some_and(|deadline| Instant::now() >= deadline)
            && let Some(thread) = &selected
            && !thread.checkpointed
        {
            let id = json!(format!("angelos-checkpoint-{}", Uuid::new_v4()));
            let request = json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "thread/read",
                "params": { "threadId": thread.id, "includeTurns": false }
            });
            server
                .send(Message::Text(request.to_string().into()))
                .map_err(io::Error::other)?;
            checkpoint_id = Some(id);
            next_checkpoint = Some(Instant::now() + Duration::from_millis(350));
        }
    }
    Ok(())
}

fn plan_has_unfinished_steps(plan: &Value) -> bool {
    plan.as_array().is_some_and(|steps| {
        steps
            .iter()
            .any(|step| matches!(step["status"].as_str(), Some("pending" | "inProgress")))
    })
}

#[test]
fn only_open_codex_plan_steps_request_continuation() {
    assert!(plan_has_unfinished_steps(&json!([
        {"status": "completed"},
        {"status": "pending"}
    ])));
    assert!(plan_has_unfinished_steps(
        &json!([{"status": "inProgress"}])
    ));
    assert!(!plan_has_unfinished_steps(
        &json!([{"status": "completed"}])
    ));
    assert!(!plan_has_unfinished_steps(&json!([])));
    assert!(!plan_has_unfinished_steps(&Value::Null));
}

struct TrackedThread {
    id: String,
    rollout: Option<PathBuf>,
    checkpointed: bool,
}

impl TrackedThread {
    fn observe_rollout(&mut self, record: &Value) {
        if record["id"] == self.id
            && let Some(path) = record["path"].as_str()
        {
            self.rollout = Some(PathBuf::from(path));
        }
    }

    fn checkpoint(&mut self, checkpoint_path: &Path) -> io::Result<()> {
        if !self.checkpointed && self.rollout.as_deref().is_some_and(Path::is_file) {
            accounts::write_atomic(checkpoint_path, self.id.as_bytes())?;
            self.checkpointed = true;
        }
        Ok(())
    }
}

pub(super) fn observe_approval(pending: &Approvals, packet: &Value) {
    let kind = match packet["method"].as_str() {
        Some("item/commandExecution/requestApproval") => "approvalCommand",
        Some("item/fileChange/requestApproval") => "approvalFileChange",
        Some("item/permissions/requestApproval") => "approvalPermission",
        Some("serverRequest/resolved") => {
            let id = &packet["params"]["requestId"];
            if !id.is_null() {
                pending
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .remove(&id.to_string());
            }
            return;
        }
        _ => return,
    };
    if let Some(id) = packet
        .get("id")
        .filter(|id| id.is_number() || id.is_string())
    {
        pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entry(id.to_string())
            .or_insert(Some(kind));
    }
}

fn log_packet(home: &Path, direction: &str, packet: &Value, bytes: usize) {
    let params = &packet["params"];
    let thread = &packet["result"]["thread"];
    let turn = &params["turn"];
    diagnostics::event(
        "codex.protocol",
        json!({
            "direction": direction, "profile": diagnostics::profile(home),
            "method": packet["method"].as_str(), "rpc_id": packet["id"],
            "thread": params["threadId"].as_str().or_else(|| thread["id"].as_str()),
            "turn": params["turnId"].as_str().or_else(|| turn["id"].as_str()),
            "item": params["itemId"].as_str().or_else(|| params["item"]["id"].as_str()),
            "item_type": params["item"]["type"].as_str(),
            "mcp_server": params["item"]["server"].as_str(),
            "mcp_tool": params["item"]["tool"].as_str(),
            "status": turn["status"].as_str(),
            "rpc_error_code": packet["error"]["code"].as_i64(),
            "bytes": bytes,
        }),
    );
}

fn json_frame(message: &Message) -> Option<Value> {
    match message {
        Message::Text(text) => serde_json::from_str(text).ok(),
        _ => None,
    }
}

fn read_frame(socket: &mut WebSocket<TcpStream>) -> io::Result<Option<Message>> {
    match socket.read() {
        Ok(message) => Ok(Some(message)),
        Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
            Ok(Some(Message::Close(None)))
        }
        Err(tungstenite::Error::Io(error))
            if matches!(
                error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(io::Error::other(error)),
    }
}

fn forward_frame(socket: &mut WebSocket<TcpStream>, message: Message) -> io::Result<bool> {
    match message {
        Message::Close(close) => {
            let _ = socket.close(close);
            return Ok(false);
        }
        // Each socket handles control frames on its own WebSocket connection.
        Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
        message => socket.send(message).map_err(io::Error::other)?,
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_thread_keeps_previous_checkpoint_until_rollout_exists() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let marker = home.path().join(LAST_THREAD);
        let rollout = home.path().join("new.jsonl");
        fs::write(&marker, "previous-thread")?;
        let mut selected = TrackedThread {
            id: "new-thread".into(),
            rollout: None,
            checkpointed: false,
        };

        selected.observe_rollout(&json!({"id":"another-thread","path":&marker}));
        selected.checkpoint(&marker)?;
        assert_eq!(fs::read_to_string(&marker)?, "previous-thread");

        selected.observe_rollout(&json!({"id":"new-thread","path":&rollout}));
        selected.checkpoint(&marker)?;
        assert_eq!(fs::read_to_string(&marker)?, "previous-thread");

        fs::write(rollout, "{}")?;
        selected.checkpoint(&marker)?;
        assert_eq!(fs::read_to_string(&marker)?, "new-thread");
        Ok(())
    }
}

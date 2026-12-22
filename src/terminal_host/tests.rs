use super::*;

#[test]
fn project_pty_retains_its_process_and_output_between_clients() -> io::Result<()> {
    exercise_pty_reconnect(true)
}

#[test]
fn standalone_pty_retains_its_process_and_output_between_clients() -> io::Result<()> {
    exercise_pty_reconnect(false)
}

fn exercise_pty_reconnect(project_scoped: bool) -> io::Result<()> {
    let data = tempfile::tempdir()?;
    let folder = tempfile::tempdir()?;
    let directory = folder.path().canonicalize()?;
    let project_id = if project_scoped {
        crate::git::run(&directory, &["init", "-q"])?;
        Some(crate::projects::register_in(data.path(), &directory)?.id)
    } else {
        None
    };
    let working_directory = crate::platform::terminal_directory(&directory)
        .display()
        .to_string();
    let shell = if cfg!(windows) { "cmd.exe" } else { "/bin/sh" };
    let args = if cfg!(windows) {
        vec!["/Q".into()]
    } else {
        Vec::new()
    };
    let generation = Uuid::new_v4();
    let session_id = Uuid::new_v4();
    let descriptor = SessionDescriptor {
        session_id,
        profile_id: "desktop".into(),
        project_id,
        chat_id: None,
        working_directory: working_directory.clone(),
        shell: shell.into(),
        rows: 24,
        columns: 100,
        host_generation: generation,
    };
    let command = CommandSpec {
        program: shell.into(),
        args,
        working_directory,
    };
    let address = if cfg!(windows) {
        format!("angelos-terminal-test-{}", Uuid::new_v4())
    } else {
        data.path().join("pty.sock").display().to_string()
    };
    let listener = listen(&address, ListenerNonblockingMode::Neither)?;
    let endpoint = HostEndpoint {
        address,
        capability: Uuid::new_v4().to_string(),
        generation,
    };
    let sessions = Sessions::default();
    let server = {
        let endpoint = endpoint.clone();
        let sessions = Arc::clone(&sessions);
        let data = data.path().to_owned();
        thread::spawn(move || -> io::Result<()> {
            for stream in listener.incoming().take(2) {
                handle_client(
                    stream?,
                    &endpoint,
                    &sessions,
                    &data,
                    &AtomicU8::new(HOST_RUNNING),
                )?;
            }
            Ok(())
        })
    };
    let connect = || -> io::Result<_> {
        let stream = LocalSocketStream::connect(socket_name(&endpoint.address)?)?;
        Ok((
            Arc::new(Mutex::new(stream.try_clone()?)),
            BufReader::new(stream),
        ))
    };
    let request = |stream: &Arc<Mutex<LocalSocketStream>>, body| {
        send_request(stream, &endpoint.capability, body)
    };
    let (first, mut first_output) = connect()?;
    request(
        &first,
        Request::CreateSession {
            descriptor: descriptor.clone(),
            command,
        },
    )?;
    assert!(matches!(
        read_event(&mut first_output)?,
        Event::SessionCreated { .. }
    ));
    request(&first, Request::AttachSession { session_id })?;
    let mut output = Vec::new();
    let pid = sessions.lock().map_err(lock_error)?[&session_id]
        .terminal
        .process_id();
    assert!(pid.is_some());
    let (output_tx, output_rx) = mpsc::channel();
    let first_client = thread::spawn(move || {
        while let Ok(event) = read_event(&mut first_output) {
            if output_tx.send(event).is_err() {
                break;
            }
        }
    });
    let send_input = |bytes: &[u8]| {
        request(
            &first,
            Request::Input {
                session_id,
                bytes: bytes.to_vec(),
            },
        )
    };
    send_input(if cfg!(windows) {
        b"echo angelos_%PROCESSOR_ARCHITECTURE%_reattach\r"
    } else {
        b"printf 'angelos_%s_reattach\n' alive\n"
    })?;
    let expected = if cfg!(windows) {
        b"angelos_AMD64_reattach".as_slice()
    } else {
        b"angelos_alive_reattach".as_slice()
    };
    let deadline = Instant::now() + Duration::from_secs(15);
    while !output
        .windows(expected.len())
        .any(|bytes| bytes == expected)
    {
        let event = output_rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(io::Error::other)?;
        match event {
            Event::Replay { chunks } => {
                output.extend(chunks.into_iter().flat_map(|chunk| chunk.bytes))
            }
            Event::SessionOutput { bytes, .. } => output.extend(bytes),
            other => {
                return Err(io::Error::other(format!(
                    "unexpected terminal response: {other:?}"
                )));
            }
        }
        if cfg!(windows) && output.ends_with(b"\x1b[6n") {
            send_input(b"\x1b[1;1R")?;
        }
    }
    request(&first, Request::Detach)?;
    drop(first);
    first_client
        .join()
        .map_err(|_| io::Error::other("terminal client panicked"))?;
    let (second, mut second_output) = connect()?;
    request(&second, Request::ListSessions)?;
    let Event::Sessions { sessions: listed } = read_event(&mut second_output)? else {
        return Err(io::Error::other("missing terminal catalog after reconnect"));
    };
    assert!(
        listed
            .iter()
            .any(|saved| matches_terminal(saved, &descriptor))
    );
    let other = SessionDescriptor {
        project_id: Some(Uuid::new_v4()),
        ..descriptor
    };
    assert!(!listed.iter().any(|saved| matches_terminal(saved, &other)));
    request(&second, Request::AttachSession { session_id })?;
    let Event::Replay { chunks } = read_event(&mut second_output)? else {
        return Err(io::Error::other("missing replay after reconnect"));
    };
    let replay: Vec<_> = chunks.into_iter().flat_map(|chunk| chunk.bytes).collect();
    assert!(
        replay
            .windows(expected.len())
            .any(|bytes| bytes == expected)
    );
    assert_eq!(
        sessions.lock().map_err(lock_error)?[&session_id]
            .terminal
            .process_id(),
        pid
    );
    request(&second, Request::CloseSession { session_id })?;
    request(&second, Request::Detach)?;
    drop(second_output);
    drop(second);
    server
        .join()
        .map_err(|_| io::Error::other("host panicked"))??;
    assert!(sessions.lock().map_err(lock_error)?.is_empty());
    Ok(())
}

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

use super::*;

#[test]
fn project_pty_retains_its_process_and_output_between_clients() -> io::Result<()> {
    exercise_pty_reconnect(true)
}

#[test]
fn standalone_pty_retains_its_process_and_output_between_clients() -> io::Result<()> {
    exercise_pty_reconnect(false)
}

#[cfg(unix)]
#[test]
fn stale_socket_cleanup_preserves_a_live_listener_and_unrelated_files() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("host.sock");
    let address = path.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    let live = std::os::unix::net::UnixListener::bind(&path)?;
    assert_eq!(
        remove_stale_socket(address).unwrap_err().kind(),
        io::ErrorKind::AddrInUse
    );
    drop(live);
    assert!(path.exists());
    remove_stale_socket(address)?;
    assert!(!path.exists());
    fs::write(&path, b"fixture")?;
    assert_eq!(
        remove_stale_socket(address).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&path)?, b"fixture");
    Ok(())
}

#[test]
fn exited_detached_ptys_are_reaped_after_the_restore_window() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let sessions = Sessions::default();
    let id = Uuid::new_v4();
    let (shell, args) = if cfg!(windows) {
        ("cmd.exe", ["/C", "exit 29"])
    } else {
        ("/bin/sh", ["-c", "exit 29"])
    };
    let descriptor = SessionDescriptor {
        session_id: id,
        profile_id: "desktop".into(),
        project_id: None,
        chat_id: None,
        working_directory: folder.path().display().to_string(),
        shell: shell.into(),
        rows: 24,
        columns: 80,
        host_generation: Uuid::new_v4(),
    };
    {
        let mut table = sessions.lock().map_err(lock_error)?;
        install_session(
            &mut table,
            &sessions,
            &descriptor,
            PtyCommand::new(shell).args(args).cwd(folder.path()),
            None,
            None,
        )?;
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut answered_cursor = false;
    let exited = loop {
        {
            let sessions = sessions.lock().map_err(lock_error)?;
            let session = &sessions[&id];
            if let Some(exited) = session.exited_at {
                break exited;
            }
            if cfg!(windows) && !answered_cursor {
                let output: Vec<_> = session
                    .replay
                    .chunks
                    .iter()
                    .flat_map(|chunk| chunk.bytes.iter().copied())
                    .collect();
                if output.windows(4).any(|bytes| bytes == b"\x1b[6n") {
                    session
                        .terminal
                        .write(b"\x1b[1;1R")
                        .map_err(io::Error::other)?;
                    answered_cursor = true;
                }
            }
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "fixture PTY did not exit",
            ));
        }
        thread::sleep(Duration::from_millis(25));
    };
    reap_exited(&sessions, exited)?;
    assert!(sessions.lock().map_err(lock_error)?.contains_key(&id));
    reap_exited(&sessions, exited + EXITED_SESSION_RETENTION)?;
    assert!(sessions.lock().map_err(lock_error)?.is_empty());
    Ok(())
}

#[test]
fn terminal_client_recovers_a_live_output_gap_without_replaying_applied_bytes() -> io::Result<()> {
    let data = tempfile::tempdir()?;
    let address = if cfg!(windows) {
        format!("angelos-terminal-gap-{}", Uuid::new_v4())
    } else {
        data.path().join("gap.sock").display().to_string()
    };
    let listener = listen(&address, ListenerNonblockingMode::Neither)?;
    let endpoint = HostEndpoint {
        address,
        capability: Uuid::new_v4().to_string(),
        generation: Uuid::new_v4(),
    };
    let id = Uuid::new_v4();
    let instance = Uuid::new_v4();
    let server = thread::spawn(move || -> io::Result<()> {
        let mut incoming = listener.incoming();
        let mut accept = || {
            let stream = incoming.next().ok_or(io::ErrorKind::UnexpectedEof)??;
            let writer = Arc::new(Mutex::new(stream.try_clone()?));
            Ok::<_, io::Error>((BufReader::new(stream), writer))
        };
        let request = |stream: &mut BufReader<LocalSocketStream>| -> io::Result<Request> {
            let mut line = String::new();
            stream.read_line(&mut line)?;
            Ok(serde_json::from_str::<Envelope<Request>>(&line)?.body)
        };
        let (mut first, writer) = accept()?;
        assert_eq!(
            request(&mut first)?,
            Request::AttachSession { session_id: id }
        );
        write_event(
            &writer,
            &Event::Replay {
                instance: Some(instance),
                chunks: vec![OutputChunk {
                    sequence: 0,
                    bytes: b"one ".to_vec(),
                }],
            },
        )?;
        write_event(
            &writer,
            &Event::SessionOutput {
                session_id: id,
                sequence: 2,
                bytes: b"three".to_vec(),
            },
        )?;
        assert_eq!(request(&mut first)?, Request::Detach);
        let (mut second, writer) = accept()?;
        assert_eq!(
            request(&mut second)?,
            Request::ResumeSession {
                session_id: id,
                instance,
                next_sequence: 1,
            }
        );
        write_event(
            &writer,
            &Event::Replay {
                instance: Some(instance),
                chunks: vec![
                    OutputChunk {
                        sequence: 1,
                        bytes: b"two ".to_vec(),
                    },
                    OutputChunk {
                        sequence: 2,
                        bytes: b"three".to_vec(),
                    },
                ],
            },
        )?;
        write_event(
            &writer,
            &Event::SessionExit {
                session_id: id,
                code: Some(42),
            },
        )?;
        assert_eq!(request(&mut second)?, Request::Detach);
        Ok(())
    });
    let output = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&output);
    let exited = AtomicBool::new(false);
    let (_requests, pending) = mpsc::channel();
    let terminal = TerminalBuilder::new()
        .on_output(move |bytes| captured.lock().unwrap().extend_from_slice(bytes))
        .connect(|sink| {
            HostConnection::open(&endpoint)?.run(
                ClientSession {
                    endpoint: &endpoint,
                    id,
                    restored: false,
                    agent: None,
                },
                &sink,
                &exited,
                &AtomicBool::new(false),
                &pending,
            )?;
            // The worker has completed, so this transport is only used to inspect the sink.
            let (requests, _) = mpsc::sync_channel(1);
            Ok::<_, io::Error>(HostTransport {
                requests,
                session_id: id,
                exited: Arc::new(AtomicBool::new(true)),
                closing: Arc::new(AtomicBool::new(false)),
            })
        })?;
    server
        .join()
        .map_err(|_| io::Error::other("fixture host panicked"))??;
    assert_eq!(*output.lock().map_err(lock_error)?, b"one two three");
    assert_eq!(terminal.exit_report().and_then(|exit| exit.code), Some(42));
    assert!(exited.load(Ordering::Acquire));
    assert_eq!(terminal.connection_state(), Some(ConnectionState::Exited));
    Ok(())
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
            for stream in listener.incoming().take(3) {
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
    let mut instance = None;
    let mut next_sequence = 0;
    while !output
        .windows(expected.len())
        .any(|bytes| bytes == expected)
    {
        let event = output_rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(io::Error::other)?;
        match event {
            Event::Replay {
                instance: id,
                chunks,
            } => {
                instance = id;
                if let Some(chunk) = chunks.last() {
                    next_sequence = chunk.sequence + 1;
                }
                output.extend(chunks.into_iter().flat_map(|chunk| chunk.bytes))
            }
            Event::SessionOutput {
                sequence, bytes, ..
            } => {
                next_sequence = sequence + 1;
                output.extend(bytes);
            }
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
    let Event::Replay { chunks, .. } = read_event(&mut second_output)? else {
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
    request(&second, Request::Detach)?;
    drop(second);
    assert!(read_event(&mut second_output).is_err());
    let (third, mut third_output) = connect()?;
    let resume = |instance, next_sequence| {
        request(
            &third,
            Request::ResumeSession {
                session_id,
                instance,
                next_sequence,
            },
        )
    };
    let instance = instance.ok_or_else(|| io::Error::other("missing instance in replay"))?;
    resume(Uuid::new_v4(), next_sequence)?;
    assert!(matches!(
        read_event(&mut third_output)?,
        Event::Error {
            code: ErrorCode::StaleGeneration,
            ..
        }
    ));
    resume(instance, u64::MAX)?;
    assert!(matches!(
        read_event(&mut third_output)?,
        Event::Error {
            code: ErrorCode::ReplayUnavailable,
            ..
        }
    ));
    // Simulate losing the last delivered output frame before the client could parse it.
    let next_sequence = next_sequence
        .checked_sub(1)
        .ok_or_else(|| io::Error::other("missing shell output"))?;
    resume(instance, next_sequence)?;
    let Event::Replay {
        chunks,
        instance: Some(resumed),
    } = read_event(&mut third_output)?
    else {
        return Err(io::Error::other("missing incremental replay"));
    };
    assert_eq!(resumed, instance);
    assert_eq!(
        chunks.first().map(|chunk| chunk.sequence),
        Some(next_sequence)
    );
    assert!(
        chunks
            .windows(2)
            .all(|pair| pair[0].sequence + 1 == pair[1].sequence)
    );
    request(&third, Request::CloseSession { session_id })?;
    request(&third, Request::Detach)?;
    drop(third_output);
    drop(third);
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
    assert_eq!(
        envelope.rejection_code(&envelope.validate("secret").unwrap_err()),
        ErrorCode::UnsupportedVersion
    );
    envelope.version = PROTOCOL_VERSION;
    envelope.capability = "other".into();
    assert_eq!(
        envelope.rejection_code(&envelope.validate("secret").unwrap_err()),
        ErrorCode::Unauthorized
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
    assert_eq!(replay.replay_from(1).unwrap().len(), 1);
    assert_eq!(replay.replay_from(2).unwrap().len(), 0);
    Ok(())
}

#[test]
fn replay_buffer_reports_a_gap_after_old_output_is_trimmed() -> io::Result<()> {
    let mut replay = ReplayBuffer::new(5, 10)?;
    replay.append(b"one");
    replay.append(b"two");
    replay.append(b"three");
    assert!(replay.replay_from(1).is_none());
    assert_eq!(replay.replay_from(2).unwrap().len(), 1);
    Ok(())
}

#[test]
fn replay_buffer_rejects_unbounded_configuration_and_chunks() {
    assert!(ReplayBuffer::new(0, 1).is_err());
    assert!(ReplayBuffer::new(1, 0).is_err());
    let mut replay = ReplayBuffer::new(2, 2).unwrap();
    assert!(replay.append(b"too large").is_none());
}

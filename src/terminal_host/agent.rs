use super::*;
use crate::{
    accounts::{self, Account, AccountId, AgentPermissionMode},
    live::TurnStatus,
    project_sessions::ProjectSessions,
    projects::Project,
    provider::{self, CheckoutRequest, SessionRequest},
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct OpenAgent {
    pub(crate) project: Uuid,
    pub(crate) chat: Uuid,
    pub(crate) account: AccountId,
    pub(crate) worktree: Option<Uuid>,
    pub(crate) thread: Option<String>,
    pub(crate) permissions: AgentPermissionMode,
    pub(crate) rows: u16,
    pub(crate) columns: u16,
    /// A reconnect must use the original runtime. A regular open may start one.
    #[serde(skip)]
    pub(super) expected_instance: Option<Uuid>,
}

impl OpenAgent {
    pub(crate) fn for_chat(
        project: Uuid,
        chat: Uuid,
        binding: &crate::project_sessions::ProjectChat,
        permissions: AgentPermissionMode,
    ) -> Self {
        let grid = gpui_terminal::DEFAULT_GRID_SIZE;
        Self {
            project,
            chat,
            account: binding.account.clone(),
            worktree: binding.worktree,
            thread: binding.thread.clone(),
            permissions,
            rows: grid.rows as u16,
            columns: grid.columns as u16,
            expected_instance: binding.host_instance,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct AgentStatus {
    pub(crate) turn: TurnStatus,
    pub(crate) thread: Option<String>,
    pub(crate) completed_turn: Option<u64>,
    #[serde(default)]
    pub(crate) rotation: Option<crate::live::QuotaFailure>,
    #[serde(default)]
    pub(crate) quota_failure: Option<crate::live::QuotaFailure>,
    #[serde(default)]
    pub(crate) title_source: Option<crate::live::ConversationTitleSource>,
    #[serde(default)]
    pub(crate) approvals: Vec<String>,
}

pub(super) struct HostedAgent {
    pub(super) worktree: Option<Uuid>,
    pub(super) path: PathBuf,
    pub(super) runtime: Arc<Mutex<Box<dyn provider::AgentSession>>>,
    checkout: crate::live::CheckoutIdentity,
}

pub(super) static LAUNCH: Mutex<()> = Mutex::new(());

fn saved_binding(data: &Path, open: &OpenAgent) -> io::Result<()> {
    let state = ProjectSessions::load(data)?;
    if state
        .projects
        .get(&open.project)
        .and_then(|project| project.chats().get(&open.chat))
        .is_some_and(|chat| {
            chat.enabled
                && chat.account == open.account
                && chat.worktree == open.worktree
                && chat.thread == open.thread
                && open
                    .expected_instance
                    .is_none_or(|instance| chat.host_instance == Some(instance))
        })
    {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "agent chat binding changed",
    ))
}

fn project_and_account(data: &Path, open: &OpenAgent) -> io::Result<(Project, Account)> {
    let project = crate::projects::list_in(data)?
        .into_iter()
        .find(|project| project.id == open.project)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "agent project unavailable"))?;
    let account_root = data.join("accounts");
    let account = accounts::read_accounts(&account_root)?
        .into_iter()
        .find(|account| account.id == open.account)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "agent profile unavailable"))?;
    let defaults = accounts::load_workspace_from(&account_root, std::slice::from_ref(&account))?
        .project_defaults;
    Ok((project.with_defaults(&defaults), account))
}

pub(super) fn authorize_session(
    sessions: &Sessions,
    data: &Path,
    generation: Uuid,
    open: &OpenAgent,
    stopping: &AtomicU8,
    verified: &mut Option<(Uuid, Uuid)>,
    events: &mpsc::SyncSender<Event>,
) -> io::Result<()> {
    *verified = None;
    let (descriptor, worktree, instance) =
        open_session_with(sessions, data, generation, open, stopping, |request| {
            provider::registry().start_session(request)
        })?;
    *verified = Some((open.chat, instance));
    events
        .try_send(Event::AgentOpened {
            descriptor,
            worktree,
            instance: Some(instance),
        })
        .map_err(channel_error)
}

fn open_session_with(
    sessions: &Sessions,
    data: &Path,
    generation: Uuid,
    open: &OpenAgent,
    stopping: &AtomicU8,
    start: impl FnOnce(SessionRequest<'_>) -> io::Result<Box<dyn provider::AgentSession>>,
) -> io::Result<(SessionDescriptor, Option<Uuid>, Uuid)> {
    if !(1..=512).contains(&open.rows) || !(1..=512).contains(&open.columns) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid terminal size",
        ));
    }
    let _launch = LAUNCH.lock().map_err(lock_error)?;
    open_locked(sessions, data, generation, open, stopping, open, start)
}

fn open_locked(
    sessions: &Sessions,
    data: &Path,
    generation: Uuid,
    open: &OpenAgent,
    stopping: &AtomicU8,
    authorized: &OpenAgent,
    start: impl FnOnce(SessionRequest<'_>) -> io::Result<Box<dyn provider::AgentSession>>,
) -> io::Result<(SessionDescriptor, Option<Uuid>, Uuid)> {
    if stopping.load(Ordering::Acquire) != HOST_RUNNING {
        return Err(io::Error::other("terminal host is stopping"));
    }
    saved_binding(data, authorized)?;
    let (project, account) = project_and_account(data, open)?;
    let attached = {
        let table = sessions.lock().map_err(lock_error)?;
        table
            .get(&open.chat)
            .map(|session| {
                let hosted = session.agent.as_ref().ok_or_else(identity_changed)?;
                if session.descriptor.project_id != Some(open.project)
                    || session.descriptor.chat_id != Some(open.chat)
                    || session.descriptor.profile_id != open.account
                    || (hosted.worktree != open.worktree
                        && !(open.worktree.is_none() && hosted.worktree == Some(open.chat)))
                    || open
                        .expected_instance
                        .is_some_and(|expected| expected != session.instance)
                {
                    return Err(identity_changed());
                }
                Ok((
                    session.descriptor.clone(),
                    hosted.worktree,
                    session.instance,
                    hosted.path.clone(),
                    hosted.checkout.clone(),
                    Arc::clone(&hosted.runtime),
                ))
            })
            .transpose()?
    };
    if let Some((descriptor, worktree, instance, path, checkout, runtime)) = attached {
        if let Some(expected) = &open.thread
            && runtime
                .lock()
                .map_err(lock_error)?
                .conversation_identity()
                .map(|identity| identity.read())
                .transpose()?
                .flatten()
                .as_ref()
                != Some(expected)
        {
            return Err(identity_changed());
        }
        if crate::delegations::project_directory(&project, data, worktree)? != path {
            return Err(identity_changed());
        }
        checkout.validate()?;
        saved_binding(data, authorized)?;
        return Ok((descriptor, worktree, instance));
    }
    if open.expected_instance.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "the original agent runtime is unavailable",
        ));
    }
    let guard = project.session_guard(data)?;
    let worktree = match open.worktree {
        None if !project.folder_backed => Some(project.ensure_chat_checkout(data, open.chat)?.id),
        saved => saved,
    };
    let path = crate::delegations::project_directory(&project, data, worktree)?;
    let checkout = crate::live::CheckoutIdentity::capture(&path)?;
    let previous = project.previous_checkout_paths(&path);
    let mut runtime = start(SessionRequest {
        account: &account,
        conversation: open.thread.as_deref(),
        checkout: Some(CheckoutRequest {
            path: &path,
            id: open.chat,
            previous,
        }),
        executable: &std::env::current_exe()?,
        permission_mode: open.permissions,
    })?;
    runtime.hold_checkout(guard);
    saved_binding(data, authorized)?;
    let command = runtime
        .terminal()
        .env("ANGELOS_PROJECT_CHAT", open.chat.to_string());
    let descriptor = SessionDescriptor {
        session_id: open.chat,
        profile_id: open.account.clone(),
        project_id: Some(open.project),
        chat_id: Some(open.chat),
        working_directory: path.to_str().ok_or(io::ErrorKind::InvalidInput)?.to_owned(),
        shell: account.provider.to_string(),
        rows: open.rows,
        columns: open.columns,
        host_generation: generation,
    };
    let mut table = sessions.lock().map_err(lock_error)?;
    if stopping.load(Ordering::Acquire) != HOST_RUNNING
        || table.len() >= 32
        || table.contains_key(&open.chat)
    {
        return Err(io::Error::other("agent terminal could not be registered"));
    }
    let instance = install_session(
        &mut table,
        sessions,
        &descriptor,
        command,
        None,
        Some(HostedAgent {
            worktree,
            path,
            runtime: Arc::new(Mutex::new(runtime)),
            checkout,
        }),
    )?;
    Ok((descriptor, worktree, instance))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn rotate_session(
    sessions: &Sessions,
    data: &Path,
    generation: Uuid,
    source: &OpenAgent,
    stopping: &AtomicU8,
    candidates: Vec<AccountId>,
    failure: crate::live::QuotaFailure,
    policy: crate::account_rotation::Policy,
) -> Result<(SessionDescriptor, Option<Uuid>, Uuid), (io::Error, bool)> {
    rotate_session_with(
        sessions,
        data,
        generation,
        source,
        stopping,
        candidates,
        failure,
        policy,
        |request| provider::registry().start_session(request),
    )
}

#[allow(clippy::too_many_arguments)]
fn rotate_session_with(
    sessions: &Sessions,
    data: &Path,
    generation: Uuid,
    source: &OpenAgent,
    stopping: &AtomicU8,
    candidates: Vec<AccountId>,
    failure: crate::live::QuotaFailure,
    policy: crate::account_rotation::Policy,
    start: impl FnOnce(SessionRequest<'_>) -> io::Result<Box<dyn provider::AgentSession>>,
) -> Result<(SessionDescriptor, Option<Uuid>, Uuid), (io::Error, bool)> {
    let mut source_stopped = false;
    let result = (|| {
        let _launch = LAUNCH.lock().map_err(lock_error)?;
        if stopping.load(Ordering::Acquire) != HOST_RUNNING {
            return Err(io::Error::other("terminal host is stopping"));
        }
        saved_binding(data, source)?;
        let instance = source.expected_instance.ok_or_else(identity_changed)?;
        let (runtime, worktree) = {
            let table = sessions.lock().map_err(lock_error)?;
            let session = table
                .get(&source.chat)
                .filter(|session| {
                    session.instance == instance
                        && session.descriptor.project_id == Some(source.project)
                        && session.descriptor.profile_id == source.account
                        && session.descriptor.shell == "codex"
                })
                .ok_or_else(identity_changed)?;
            let hosted = session.agent.as_ref().ok_or_else(identity_changed)?;
            (Arc::clone(&hosted.runtime), hosted.worktree)
        };
        let account_root = data.join("accounts");
        let accounts = accounts::read_accounts(&account_root)?;
        let current = accounts::load_workspace_from(&account_root, &accounts)?;
        if !policy.enabled
            || current.account_rotation.get(&provider::ProviderId::CODEX) != Some(&policy)
        {
            return Err(identity_changed());
        }
        let mut last_error = io::Error::new(io::ErrorKind::NotFound, "no eligible Codex reserve");
        let mut selected = None;
        for id in candidates {
            let Some(account) = accounts.iter().find(|account| {
                account.id == id
                    && account.id != source.account
                    && account.provider == provider::ProviderId::CODEX
            }) else {
                continue;
            };
            let reservation = match crate::account_rotation::reserve_profile(&account.home) {
                Ok(lock) => lock,
                Err(error) => {
                    last_error = error;
                    continue;
                }
            };
            let mut live = runtime.lock().map_err(lock_error)?;
            let preparation = live.prepare_account_fallback(&account.home, &failure, Some(&policy));
            source_stopped = live.account_fallback_stopped();
            drop(live);
            match preparation {
                Ok(handoff) => {
                    selected = Some((id, handoff, reservation));
                    break;
                }
                Err(error) if !source_stopped => last_error = error,
                Err(error) => {
                    last_error = error;
                    break;
                }
            }
        }
        if source_stopped {
            remove_verified(sessions, source.chat, Some((source.chat, instance)))?;
        }
        drop(runtime);
        let (account, handoff, reservation) = selected.ok_or(last_error)?;
        let destination = OpenAgent {
            account,
            worktree,
            thread: Some(failure.thread),
            expected_instance: None,
            ..source.clone()
        };
        let mut continuation = None;
        let opened = open_locked(
            sessions,
            data,
            generation,
            &destination,
            stopping,
            source,
            |request| {
                let live = start(request)?;
                continuation =
                    live.confirm_account_fallback(&handoff.identity, handoff.unfinished)?;
                Ok(live)
            },
        )?;
        let data = data.to_owned();
        let instance = opened.2;
        let sessions = Arc::clone(sessions);
        thread::spawn(move || {
            let _reservation = reservation;
            let deadline = Instant::now() + Duration::from_secs(15);
            while Instant::now() < deadline {
                let committed = ProjectSessions::load(&data).is_ok_and(|state| {
                    state
                        .projects
                        .get(&destination.project)
                        .and_then(|project| project.chats().get(&destination.chat))
                        .is_some_and(|chat| {
                            chat.enabled
                                && chat.host_instance == Some(instance)
                                && chat.account == destination.account
                                && chat.thread == destination.thread
                                && chat.worktree == destination.worktree
                        })
                });
                if committed {
                    if let Some(continuation) = continuation {
                        let result = continuation.submit(
                            destination.project,
                            destination.chat,
                            destination.worktree,
                            destination.account,
                        );
                        let (outcome, turn) = match result {
                            Ok(Some(turn)) => ("started", Some(turn)),
                            Ok(None) => ("superseded", None),
                            Err(_) => ("failed", None),
                        };
                        crate::diagnostics::event(
                            "codex.account_handoff.continuation",
                            serde_json::json!({
                                "chat": destination.chat, "outcome": outcome, "turn": turn
                            }),
                        );
                    }
                    return;
                }
                thread::sleep(Duration::from_millis(100));
            }
            let _ = remove_verified(
                &sessions,
                destination.chat,
                Some((destination.chat, instance)),
            );
        });
        Ok(opened)
    })();
    result.map_err(|error| (error, source_stopped))
}

fn identity_changed() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "hosted agent identity changed",
    )
}

pub(super) fn status(
    runtime: &Mutex<Box<dyn provider::AgentSession>>,
    path: &Path,
    attached: bool,
) -> io::Result<Option<(AgentStatus, Option<crate::live::ConversationIdentity>)>> {
    let runtime = match runtime.try_lock() {
        Ok(runtime) => runtime,
        Err(std::sync::TryLockError::WouldBlock) => return Ok(None),
        Err(std::sync::TryLockError::Poisoned(error)) => return Err(lock_error(error)),
    };
    Ok(Some((
        AgentStatus {
            turn: runtime.turn_status(),
            thread: None,
            completed_turn: runtime.completed_turn_at(path),
            rotation: runtime.quota_witness(),
            quota_failure: runtime.current_quota_failure(),
            title_source: runtime.conversation_title_source(),
            approvals: if attached {
                runtime
                    .take_new_approvals()
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            } else {
                Vec::new()
            },
        },
        runtime.conversation_identity(),
    )))
}

pub(super) fn stop_for_sign_in(
    sessions: &Sessions,
    session_id: SessionId,
    verified: Option<(SessionId, Uuid)>,
) -> io::Result<bool> {
    let _launch = LAUNCH.lock().map_err(lock_error)?;
    let runtime = {
        let table = sessions.lock().map_err(lock_error)?;
        let session = table
            .get(&session_id)
            .filter(|session| verified == Some((session_id, session.instance)))
            .ok_or_else(identity_changed)?;
        Arc::clone(&session.agent.as_ref().ok_or_else(identity_changed)?.runtime)
    };
    if !runtime.lock().map_err(lock_error)?.stop_for_sign_in()? {
        return Ok(false);
    }
    remove_verified(sessions, session_id, verified)?;
    drop(runtime);
    Ok(true)
}

pub(super) fn stop_saved(
    sessions: &Sessions,
    data: &Path,
    scope: &OpenAgent,
    instance: Uuid,
) -> io::Result<()> {
    let _launch = LAUNCH.lock().map_err(lock_error)?;
    let state = ProjectSessions::load(data)?;
    if !state
        .projects
        .get(&scope.project)
        .and_then(|project| project.chats().get(&scope.chat))
        .is_some_and(|binding| {
            binding.account == scope.account && binding.host_instance == Some(instance)
        })
    {
        return Err(identity_changed());
    }
    {
        let table = sessions.lock().map_err(lock_error)?;
        let session = table.get(&scope.chat).ok_or(io::ErrorKind::NotFound)?;
        if session.instance != instance
            || session.descriptor.project_id != Some(scope.project)
            || session.descriptor.chat_id != Some(scope.chat)
            || session.descriptor.profile_id != scope.account
        {
            return Err(identity_changed());
        }
    }
    remove_verified(sessions, scope.chat, Some((scope.chat, instance)))
}

fn remove_verified(
    sessions: &Sessions,
    session_id: SessionId,
    verified: Option<(SessionId, Uuid)>,
) -> io::Result<()> {
    let mut table = sessions.lock().map_err(lock_error)?;
    let session = if let Some(session) = table.get_mut(&session_id)
        && verified == Some((session_id, session.instance))
    {
        session.publish(Event::SessionExit {
            session_id,
            code: None,
        });
        table.remove(&session_id)
    } else {
        return Err(identity_changed());
    };
    drop(table);
    drop(session);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FixtureAgent {
        directory: PathBuf,
        guard: Option<crate::projects::ActivityGuard>,
        stopped: bool,
    }

    impl provider::AgentRuntime for FixtureAgent {
        fn turn_status(&self) -> TurnStatus {
            TurnStatus::Working
        }

        fn stop_for_sign_in(&mut self) -> io::Result<bool> {
            Ok(false)
        }

        fn quota_witness(&self) -> Option<crate::live::QuotaFailure> {
            Some(crate::live::QuotaFailure {
                thread: "terminal-thread".into(),
                completed_turn: 3,
            })
        }

        fn prepare_account_fallback(
            &mut self,
            _: &Path,
            failure: &crate::live::QuotaFailure,
            _: Option<&crate::account_rotation::Policy>,
        ) -> io::Result<crate::live::AccountHandoff> {
            assert_eq!(Some(failure.clone()), self.quota_witness());
            self.stopped = true;
            Ok(crate::live::AccountHandoff {
                identity: "fixture-reserve".into(),
                unfinished: false,
            })
        }

        fn account_fallback_stopped(&self) -> bool {
            self.stopped
        }

        fn confirm_account_fallback(
            &self,
            identity: &str,
            unfinished: bool,
        ) -> io::Result<Option<crate::live::AccountContinuation>> {
            assert_eq!(identity, "fixture-reserve");
            assert!(!unfinished);
            Ok(None)
        }

        fn conversation_identity(&self) -> Option<crate::live::ConversationIdentity> {
            Some(crate::live::ConversationIdentity::Known(
                "terminal-thread".into(),
            ))
        }
    }

    impl provider::AgentSession for FixtureAgent {
        fn terminal(&self) -> PtyCommand {
            let program = if cfg!(windows) { "cmd.exe" } else { "/bin/sh" };
            PtyCommand::new(program).cwd(crate::platform::terminal_directory(&self.directory))
        }

        fn hold_checkout(&mut self, guard: crate::projects::ActivityGuard) {
            self.guard = Some(guard);
        }
    }

    #[test]
    fn hosted_agent_reuses_a_live_thread_and_rejects_a_rebound_chat() -> io::Result<()> {
        let data = tempfile::tempdir()?;
        let repo = tempfile::tempdir()?;
        crate::git::run(repo.path(), &["init", "-q", "-b", "main"])?;
        crate::git::run(
            repo.path(),
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "--allow-empty",
                "-qm",
                "initial",
            ],
        )?;
        let project = crate::projects::register_in(data.path(), repo.path())?;
        let account = accounts::create_account(
            provider::registry(),
            &data.path().join("accounts"),
            &provider::ProviderId::CODEX,
            "Terminal Host Fixture",
        )?;
        let mut saved = ProjectSessions::default();
        let state = saved.projects.entry(project.id).or_default();
        let chat = state.new_chat(account.id.clone(), None);
        state.chat_mut(&chat).unwrap().thread = Some("terminal-thread".into());
        saved.save(data.path())?;

        let sessions = Sessions::default();
        let stopping = AtomicU8::new(HOST_RUNNING);
        let generation = Uuid::new_v4();
        let mut open = OpenAgent {
            project: project.id,
            chat,
            account: account.id,
            worktree: None,
            thread: Some("terminal-thread".into()),
            permissions: AgentPermissionMode::Ask,
            rows: 24,
            columns: 100,
            expected_instance: None,
        };
        let (descriptor, worktree, instance) = open_session_with(
            &sessions,
            data.path(),
            generation,
            &open,
            &stopping,
            |request| {
                assert_eq!(request.conversation, Some("terminal-thread"));
                let checkout = request.checkout.unwrap();
                assert_eq!(checkout.id, chat);
                Ok(Box::new(FixtureAgent {
                    directory: checkout.path.to_owned(),
                    guard: None,
                    stopped: false,
                }))
            },
        )?;
        let pid = sessions.lock().map_err(lock_error)?[&chat]
            .terminal
            .process_id();
        assert!(pid.is_some());
        open.expected_instance = Some(instance);
        saved
            .projects
            .get_mut(&project.id)
            .unwrap()
            .chat_mut(&chat)
            .unwrap()
            .host_instance = Some(instance);
        saved.save(data.path())?;
        let (reattached, _, reattached_instance) =
            open_session_with(&sessions, data.path(), generation, &open, &stopping, |_| {
                Err(io::Error::other("reattach must reuse the provider runtime"))
            })?;
        assert_eq!(descriptor, reattached);
        assert_eq!(instance, reattached_instance);
        let (events, replies) = mpsc::sync_channel(8);
        let client = Subscriber {
            id: Uuid::new_v4(),
            events,
            lagged: Arc::new(AtomicBool::new(false)),
        };
        let mut verified = None;
        let attach = Request::AttachSession { session_id: chat };
        let observe = Request::AgentStatus { session_id: chat };
        assert!(
            handle_request(
                attach.clone(),
                generation,
                &client,
                &sessions,
                data.path(),
                &stopping,
                &mut verified,
            )
            .is_err()
        );
        handle_request(
            Request::ReattachAgent {
                agent: open.clone(),
                instance,
            },
            generation,
            &client,
            &sessions,
            data.path(),
            &stopping,
            &mut verified,
        )?;
        assert!(matches!(replies.try_recv(), Ok(Event::AgentOpened { .. })));
        handle_request(
            observe,
            generation,
            &client,
            &sessions,
            data.path(),
            &stopping,
            &mut verified,
        )?;
        assert!(matches!(
            replies.try_recv(),
            Ok(Event::AgentStatus(AgentStatus {
                turn: TurnStatus::Working,
                thread: Some(thread),
                rotation: Some(rotation),
                ..
            })) if thread == "terminal-thread" && rotation.thread == thread && rotation.completed_turn == 3
        ));
        handle_request(
            Request::StopAgentForSignIn { session_id: chat },
            generation,
            &client,
            &sessions,
            data.path(),
            &stopping,
            &mut verified,
        )?;
        assert!(matches!(
            replies.try_recv(),
            Ok(Event::AgentStoppedForSignIn { stopped: false })
        ));
        handle_request(
            attach,
            generation,
            &client,
            &sessions,
            data.path(),
            &stopping,
            &mut verified,
        )?;
        assert!(matches!(replies.try_recv(), Ok(Event::Replay { .. })));
        {
            let table = sessions.lock().map_err(lock_error)?;
            let session = &table[&chat];
            assert_eq!(session.terminal.process_id(), pid);
            let hosted = session.agent.as_ref().unwrap();
            assert_eq!(
                status(&hosted.runtime, &hosted.path, true)?.unwrap().0.turn,
                TurnStatus::Working
            );
        }
        let reserve = accounts::create_account(
            provider::registry(),
            &data.path().join("accounts"),
            &provider::ProviderId::CODEX,
            "Terminal Host Reserve",
        )?;
        let policy = crate::account_rotation::Policy {
            enabled: true,
            ..Default::default()
        };
        let mut workspace = accounts::WorkspaceState::default();
        workspace
            .account_rotation
            .insert(provider::ProviderId::CODEX, policy.clone());
        fs::write(
            data.path().join("accounts/workspace.json"),
            serde_json::to_vec(&workspace)?,
        )?;
        let failure = crate::live::QuotaFailure {
            thread: "terminal-thread".into(),
            completed_turn: 3,
        };
        let original_account = open.account.clone();
        let mut instance = instance;
        for destination in [&reserve.id, &original_account] {
            let binding = saved
                .projects
                .get_mut(&project.id)
                .unwrap()
                .chat_mut(&chat)
                .unwrap();
            binding.worktree = worktree;
            saved.save(data.path())?;
            open.worktree = worktree;
            let no_reserve = rotate_session_with(
                &sessions,
                data.path(),
                generation,
                &open,
                &stopping,
                vec![open.account.clone()],
                failure.clone(),
                policy.clone(),
                |_| panic!("ineligible reserve must leave the source running"),
            );
            assert!(
                matches!(no_reserve, Err((error, false)) if error.kind() == io::ErrorKind::NotFound)
            );
            assert_eq!(
                sessions.lock().map_err(lock_error)?[&chat].instance,
                instance
            );
            let (rotated, rotated_worktree, next_instance) = rotate_session_with(
                &sessions,
                data.path(),
                generation,
                &open,
                &stopping,
                vec![destination.clone()],
                failure.clone(),
                policy.clone(),
                |request| {
                    assert_eq!(&request.account.id, destination);
                    assert_eq!(request.conversation, Some("terminal-thread"));
                    Ok(Box::new(FixtureAgent {
                        directory: request.checkout.unwrap().path.to_owned(),
                        guard: None,
                        stopped: false,
                    }))
                },
            )
            .map_err(|(error, _)| error)?;
            assert_ne!(next_instance, instance);
            assert_eq!(rotated.session_id, chat);
            assert_eq!(&rotated.profile_id, destination);
            assert_eq!(rotated_worktree, worktree);
            let binding = saved
                .projects
                .get_mut(&project.id)
                .unwrap()
                .chat_mut(&chat)
                .unwrap();
            binding.account = destination.clone();
            binding.host_instance = Some(next_instance);
            saved.save(data.path())?;
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                let home = if destination == &reserve.id {
                    &reserve.home
                } else {
                    break;
                };
                if crate::account_rotation::reserve_profile(home).is_ok() {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "commit must release the reserve lock"
                );
                thread::sleep(Duration::from_millis(25));
            }
            open.account = destination.clone();
            open.expected_instance = Some(next_instance);
            instance = next_instance;
        }
        let binding = saved
            .projects
            .get_mut(&project.id)
            .unwrap()
            .chat_mut(&chat)
            .unwrap();
        binding.worktree = worktree;
        binding.thread = Some("different-thread".into());
        saved.save(data.path())?;
        open.worktree = worktree;
        open.thread = Some("different-thread".into());
        let result =
            open_session_with(&sessions, data.path(), generation, &open, &stopping, |_| {
                Err(io::Error::other(
                    "changed thread must be rejected before launch",
                ))
            });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        let removed = sessions.lock().map_err(lock_error)?.remove(&chat);
        drop(removed);
        let result =
            open_session_with(&sessions, data.path(), generation, &open, &stopping, |_| {
                Err(io::Error::other(
                    "a stale reconnect must not launch a provider",
                ))
            });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NotFound);
        Ok(())
    }

    #[test]
    fn hosted_agent_connections_cannot_attach_to_another_profile_or_project() -> io::Result<()> {
        let data = tempfile::tempdir()?;
        let mut saved = ProjectSessions::default();
        let mut fixture = |name| -> io::Result<_> {
            let account = accounts::create_account(
                provider::registry(),
                &data.path().join("accounts"),
                &provider::ProviderId::CODEX,
                name,
            )?;
            let directory = tempfile::tempdir()?;
            let project = crate::projects::register_folder_in(data.path(), directory.path())?;
            let chat = saved
                .projects
                .entry(project.id)
                .or_default()
                .new_chat(account.id.clone(), None);
            let open = OpenAgent {
                project: project.id,
                chat,
                account: account.id,
                worktree: None,
                thread: None,
                permissions: AgentPermissionMode::Ask,
                rows: 24,
                columns: 80,
                expected_instance: None,
            };
            Ok((directory, open))
        };
        let (_first_directory, first) = fixture("First")?;
        let (_second_directory, second) = fixture("Second")?;
        saved.save(data.path())?;

        let sessions = Sessions::default();
        let stopping = AtomicU8::new(HOST_RUNNING);
        let generation = Uuid::new_v4();
        let open_fixture = |open| {
            open_session_with(
                &sessions,
                data.path(),
                generation,
                open,
                &stopping,
                |request| {
                    Ok(Box::new(FixtureAgent {
                        directory: request.checkout.unwrap().path.to_owned(),
                        guard: None,
                        stopped: false,
                    }))
                },
            )
        };
        let (first, _, first_instance) = open_fixture(&first)?;
        let (second_descriptor, _, second_instance) = open_fixture(&second)?;
        assert_ne!(first.working_directory, second_descriptor.working_directory);
        assert_ne!(first.profile_id, second_descriptor.profile_id);
        let (events, replies) = mpsc::sync_channel(8);
        let client = Subscriber {
            id: Uuid::new_v4(),
            events,
            lagged: Arc::new(AtomicBool::new(false)),
        };
        let mut verified = None;
        let mut request = |body| {
            handle_request(
                body,
                generation,
                &client,
                &sessions,
                data.path(),
                &stopping,
                &mut verified,
            )
        };
        for invalid in [
            OpenAgent {
                account: first.profile_id.clone(),
                ..second.clone()
            },
            OpenAgent {
                project: first.project_id.unwrap(),
                ..second.clone()
            },
        ] {
            assert_eq!(
                request(Request::OpenAgent(invalid)).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
        }
        request(Request::OpenAgent(second.clone()))?;
        assert!(matches!(replies.try_recv(), Ok(Event::AgentOpened { .. })));
        assert!(
            request(Request::StopAgentForSignIn {
                session_id: first.session_id
            })
            .is_err()
        );
        assert!(
            request(Request::AttachSession {
                session_id: first.session_id
            })
            .is_err()
        );
        assert!(
            request(Request::ResumeSession {
                session_id: first.session_id,
                instance: first_instance,
                next_sequence: 0
            })
            .is_err()
        );
        request(Request::ResumeSession {
            session_id: second.chat,
            instance: second_instance,
            next_sequence: 0,
        })?;
        assert!(
            matches!(replies.try_recv(), Ok(Event::Replay { instance: Some(instance), .. }) if instance == second_instance)
        );
        Ok(())
    }
}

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
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct AgentStatus {
    pub(crate) turn: TurnStatus,
    pub(crate) thread: Option<String>,
    pub(crate) completed_turn: Option<u64>,
}

pub(super) struct HostedAgent {
    pub(super) worktree: Option<Uuid>,
    pub(super) path: PathBuf,
    pub(super) runtime: Box<dyn provider::AgentSession>,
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

pub(super) fn open_session(
    sessions: &Sessions,
    data: &Path,
    generation: Uuid,
    open: &OpenAgent,
    stopping: &AtomicU8,
) -> io::Result<(SessionDescriptor, Option<Uuid>, Uuid)> {
    open_session_with(sessions, data, generation, open, stopping, |request| {
        provider::registry().start_session(request)
    })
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
    // Serialize agent launches without blocking input or output on existing PTYs.
    let _launch = LAUNCH.lock().map_err(lock_error)?;
    if stopping.load(Ordering::Acquire) != HOST_RUNNING {
        return Err(io::Error::other("terminal host is stopping"));
    }
    saved_binding(data, open)?;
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
                {
                    return Err(identity_changed());
                }
                Ok((
                    session.descriptor.clone(),
                    hosted.worktree,
                    session.instance,
                    hosted.path.clone(),
                    hosted.checkout.clone(),
                    hosted.runtime.conversation_identity(),
                ))
            })
            .transpose()?
    };
    if let Some((descriptor, worktree, instance, path, checkout, identity)) = attached {
        if let Some(expected) = &open.thread
            && identity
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
        saved_binding(data, open)?;
        return Ok((descriptor, worktree, instance));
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
    saved_binding(data, open)?;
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
            runtime,
            checkout,
        }),
    )?;
    Ok((descriptor, worktree, instance))
}

fn identity_changed() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "hosted agent identity changed",
    )
}

pub(super) fn status(
    session: &HostSession,
) -> io::Result<(AgentStatus, Option<crate::live::ConversationIdentity>)> {
    let agent = session.agent.as_ref().ok_or_else(identity_changed)?;
    Ok((
        AgentStatus {
            turn: agent.runtime.turn_status(),
            thread: None,
            completed_turn: agent.runtime.completed_turn_at(&agent.path),
        },
        agent.runtime.conversation_identity(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FixtureAgent {
        directory: PathBuf,
        guard: Option<crate::projects::ActivityGuard>,
    }

    impl provider::AgentSession for FixtureAgent {
        fn terminal(&self) -> PtyCommand {
            let program = if cfg!(windows) { "cmd.exe" } else { "/bin/sh" };
            PtyCommand::new(program).cwd(crate::platform::terminal_directory(&self.directory))
        }

        fn turn_status(&self) -> TurnStatus {
            TurnStatus::Working
        }

        fn conversation_identity(&self) -> Option<crate::live::ConversationIdentity> {
            Some(crate::live::ConversationIdentity::Known(
                "terminal-thread".into(),
            ))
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
                }))
            },
        )?;
        let pid = sessions.lock().map_err(lock_error)?[&chat]
            .terminal
            .process_id();
        assert!(pid.is_some());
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
            Request::OpenAgent(open.clone()),
            generation,
            &client,
            &sessions,
            data.path(),
            &stopping,
            &mut verified,
        )?;
        assert!(matches!(replies.try_recv(), Ok(Event::AgentOpened { .. })));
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
            assert_eq!(status(session)?.0.turn, TurnStatus::Working);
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
        Ok(())
    }
}

use super::*;
use crate::{
    live::{ConversationIdentity, ConversationTitleSource, TurnStatus},
    project_sessions::ProjectSessions,
    provider::{AgentRuntime, ProviderId},
};

pub(crate) struct PreparedAgent {
    endpoint: HostEndpoint,
    connection: Option<HostConnection>,
    client: AgentClient,
    pub(crate) directory: PathBuf,
    pub(crate) worktree: Option<Uuid>,
    pub(crate) instance: Uuid,
    restored: bool,
}

#[derive(Clone)]
pub(super) struct AgentClient {
    scope: OpenAgent,
    instance: Uuid,
    directory: PathBuf,
    provider: ProviderId,
    status: Arc<Mutex<agent::AgentStatus>>,
    delivered_quota_failure: Arc<Mutex<Option<crate::live::QuotaFailure>>>,
}

impl PreparedAgent {
    pub(crate) fn open(scope: OpenAgent) -> io::Result<Self> {
        let restored = scope.expected_instance.is_some();
        let endpoint = if restored {
            read_endpoint_file()?
        } else {
            connect_or_start_host()?
        };
        let mut connection = HostConnection::open(&endpoint)?;
        let (descriptor, worktree, instance) = connection.open_agent(&endpoint, &scope)?;
        Ok(Self::from_opened(
            endpoint, connection, scope, descriptor, worktree, instance, restored,
        ))
    }

    fn from_opened(
        endpoint: HostEndpoint,
        connection: HostConnection,
        scope: OpenAgent,
        descriptor: SessionDescriptor,
        worktree: Option<Uuid>,
        instance: Uuid,
        restored: bool,
    ) -> Self {
        let directory = PathBuf::from(descriptor.working_directory);
        let status = Arc::new(Mutex::new(agent::AgentStatus::default()));
        Self {
            endpoint,
            connection: Some(connection),
            client: AgentClient {
                scope,
                instance,
                directory: directory.clone(),
                provider: ProviderId::new(descriptor.shell),
                status,
                delivered_quota_failure: Arc::default(),
            },
            directory,
            worktree,
            instance,
            restored,
        }
    }

    pub(crate) fn rotate(
        scope: OpenAgent,
        candidates: Vec<String>,
        failure: crate::live::QuotaFailure,
        policy: crate::account_rotation::Policy,
    ) -> Result<Self, (io::Error, bool)> {
        let instance = scope
            .expected_instance
            .ok_or((io::ErrorKind::InvalidInput.into(), false))?;
        let endpoint = read_endpoint_file().map_err(|error| (error, false))?;
        let mut connection = HostConnection::open(&endpoint).map_err(|error| (error, false))?;
        let thread = failure.thread.clone();
        send_request(
            &connection.writer,
            &endpoint.capability,
            Request::RotateAgent {
                source: scope.clone(),
                instance,
                candidates: candidates.clone(),
                failure,
                policy,
            },
        )
        .map_err(|error| (error, false))?;
        match read_event(&mut connection.reader).map_err(|error| (error, true))? {
            Event::AgentOpened {
                descriptor,
                worktree,
                instance: Some(instance),
            } if descriptor.host_generation == endpoint.generation
                && descriptor.session_id == scope.chat
                && descriptor.chat_id == Some(scope.chat)
                && descriptor.project_id == Some(scope.project)
                && candidates.contains(&descriptor.profile_id) =>
            {
                let destination = OpenAgent {
                    thread: Some(thread),
                    account: descriptor.profile_id.clone(),
                    worktree,
                    expected_instance: Some(instance),
                    ..scope
                };
                Ok(Self::from_opened(
                    endpoint,
                    connection,
                    destination,
                    descriptor,
                    worktree,
                    instance,
                    false,
                ))
            }
            Event::AgentRotationFailed {
                source_stopped,
                conflict,
            } => Err((
                io::Error::new(
                    if conflict {
                        io::ErrorKind::AlreadyExists
                    } else {
                        io::ErrorKind::Other
                    },
                    "Codex host could not switch profiles",
                ),
                source_stopped,
            )),
            Event::Error { detail, .. } => Err((io::Error::other(detail), false)),
            _ => Err((io::ErrorKind::InvalidData.into(), true)),
        }
    }

    pub(crate) fn account(&self) -> &str {
        &self.client.scope.account
    }

    pub(crate) fn runtime(&self) -> Box<dyn AgentRuntime> {
        Box::new(self.client.clone())
    }

    /// Explicitly ends a saved runtime even if the desktop has no attached pane.
    pub(crate) fn stop_saved(scope: OpenAgent) -> io::Result<()> {
        let instance = scope.expected_instance.ok_or(io::ErrorKind::InvalidInput)?;
        let connected = read_endpoint_file().and_then(|endpoint| {
            HostConnection::open(&endpoint).map(|connection| (endpoint, connection))
        });
        let (endpoint, mut connection) = match connected {
            Ok(peer) => peer,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) =>
            {
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        send_request(
            &connection.writer,
            &endpoint.capability,
            Request::StopAgent {
                agent: scope,
                instance,
            },
        )?;
        match read_event(&mut connection.reader)? {
            Event::AgentStopped
            | Event::Error {
                code: ErrorCode::UnknownSession,
                ..
            } => Ok(()),
            Event::Error { detail, .. } => Err(io::Error::other(detail)),
            _ => Err(io::Error::other(
                "terminal host did not confirm agent shutdown",
            )),
        }
    }

    pub(crate) fn attach(mut self, sink: TerminalSink) -> io::Result<HostTransport> {
        let connection = self.connection.take().ok_or(io::ErrorKind::NotConnected)?;
        let client = self.client.clone();
        let endpoint = self.endpoint.clone();
        let restored = self.restored;
        let id = client.scope.chat;
        HostTransport::spawn_worker(id, restored, sink, move |sink, exited, closing, pending| {
            connection.run(
                ClientSession {
                    endpoint: &endpoint,
                    restored,
                    id,
                    agent: Some(&client),
                },
                sink,
                exited,
                closing,
                &pending,
            )
        })
    }
}

impl Drop for PreparedAgent {
    fn drop(&mut self) {
        // Reattaching can be cancelled without stopping the existing conversation.
        if !self.restored
            && let Some(connection) = self.connection.take()
        {
            let endpoint = self.endpoint.clone();
            let request = Request::CancelAgentOpen {
                session_id: self.client.scope.chat,
                instance: self.instance,
            };
            let _ = thread::Builder::new()
                .name("angelos-terminal-host-cancel-open".into())
                .spawn(move || send_request(&connection.writer, &endpoint.capability, request));
        }
    }
}

impl AgentClient {
    pub(super) fn reattach(
        &self,
        connection: &mut HostConnection,
        endpoint: &HostEndpoint,
    ) -> io::Result<()> {
        let data = crate::platform::data_dir()?;
        let state = ProjectSessions::load(&data)?;
        let binding = state
            .projects
            .get(&self.scope.project)
            .and_then(|project| project.chats().get(&self.scope.chat))
            .filter(|chat| {
                chat.host_instance == Some(self.instance) && chat.account == self.scope.account
            })
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "agent chat binding changed",
                )
            })?;
        let scope = OpenAgent::for_chat(
            self.scope.project,
            self.scope.chat,
            binding,
            self.scope.permissions,
        );
        let (descriptor, _, _) = connection.open_agent(endpoint, &scope)?;
        if Path::new(&descriptor.working_directory) != self.directory {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "agent checkout changed",
            ));
        }
        Ok(())
    }

    pub(super) fn status_cache(&self) -> Arc<Mutex<agent::AgentStatus>> {
        Arc::clone(&self.status)
    }
}

impl AgentRuntime for AgentClient {
    fn is_hosted(&self) -> bool {
        true
    }

    fn prompt_input(&self) -> Option<gpui_terminal::PromptInput> {
        (self.provider == ProviderId::CODEX).then_some(crate::provider::codex::PROMPT_INPUT)
    }

    fn take_quota_failure(&self) -> Option<crate::live::QuotaFailure> {
        let failure = self.status.lock().ok()?.quota_failure.clone()?;
        let mut delivered = self.delivered_quota_failure.lock().ok()?;
        if delivered.as_ref() == Some(&failure) {
            return None;
        }
        *delivered = Some(failure.clone());
        Some(failure)
    }

    fn quota_witness(&self) -> Option<crate::live::QuotaFailure> {
        self.status.lock().ok()?.rotation.clone()
    }

    fn turn_status(&self) -> TurnStatus {
        self.status
            .lock()
            .map_or(TurnStatus::default(), |status| status.turn)
    }

    fn conversation_identity(&self) -> Option<ConversationIdentity> {
        self.status
            .lock()
            .ok()?
            .thread
            .clone()
            .map(ConversationIdentity::Known)
    }

    fn conversation_title_source(&self) -> Option<ConversationTitleSource> {
        self.status.lock().ok()?.title_source.clone()
    }

    fn completed_turn_at(&self, checkout: &Path) -> Option<u64> {
        if checkout != self.directory {
            return None;
        }
        self.status.lock().ok()?.completed_turn
    }

    fn stop_for_sign_in(&mut self) -> io::Result<bool> {
        let endpoint = read_endpoint_file()?;
        let mut connection = HostConnection::open(&endpoint)?;
        self.reattach(&mut connection, &endpoint)?;
        send_request(
            &connection.writer,
            &endpoint.capability,
            Request::StopAgentForSignIn {
                session_id: self.scope.chat,
            },
        )?;
        match read_event(&mut connection.reader)? {
            Event::AgentStoppedForSignIn { stopped } => Ok(stopped),
            Event::Error { detail, .. } => Err(io::Error::other(detail)),
            _ => Err(io::Error::other(
                "terminal host did not confirm the sign-in handoff",
            )),
        }
    }

    fn take_new_approvals(&self) -> Vec<&'static str> {
        let Ok(mut status) = self.status.lock() else {
            return Vec::new();
        };
        status
            .approvals
            .drain(..)
            .filter_map(|approval| match approval.as_str() {
                "approvalCommand" => Some("approvalCommand"),
                "approvalFileChange" => Some("approvalFileChange"),
                "approvalPermission" => Some("approvalPermission"),
                _ => None,
            })
            .collect()
    }
}

impl HostConnection {
    fn open_agent(
        &mut self,
        endpoint: &HostEndpoint,
        scope: &OpenAgent,
    ) -> io::Result<(SessionDescriptor, Option<Uuid>, Uuid)> {
        let request = match scope.expected_instance {
            Some(instance) => Request::ReattachAgent {
                agent: scope.clone(),
                instance,
            },
            None => Request::OpenAgent(scope.clone()),
        };
        send_request(&self.writer, &endpoint.capability, request)?;
        match read_event(&mut self.reader)? {
            Event::AgentOpened {
                descriptor,
                worktree,
                instance: Some(instance),
            } if descriptor.session_id == scope.chat
                && descriptor.chat_id == Some(scope.chat)
                && descriptor.project_id == Some(scope.project)
                && descriptor.profile_id == scope.account
                && descriptor.host_generation == endpoint.generation
                && scope
                    .expected_instance
                    .is_none_or(|expected| expected == instance) =>
            {
                Ok((descriptor, worktree, instance))
            }
            Event::Error {
                code: ErrorCode::UnknownSession,
                detail,
            } => Err(io::Error::new(io::ErrorKind::NotFound, detail)),
            Event::Error { detail, .. } => Err(io::Error::other(detail)),
            _ => Err(io::Error::other(
                "terminal host did not confirm the agent runtime",
            )),
        }
    }
}

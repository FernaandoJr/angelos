use std::{env, io};

use serde_json::Value;

use super::{argument, optional_uuid, wait_for_project_chat};
use crate::{
    delegations::{ProjectRoute, project_checkout},
    provider::{Capability, DelegationTarget},
};

pub(super) fn participants() -> io::Result<(crate::accounts::Account, Vec<crate::accounts::Account>)>
{
    let home = env::var_os("ANGELOS_AGENT")
        .ok_or_else(|| io::Error::other("Execute pela sessão aberta no Angelos."))?;
    let mut agents = crate::accounts::accounts()?;
    let index = agents
        .iter()
        .position(|agent| agent.home == std::path::Path::new(&home))
        .ok_or_else(|| io::Error::other("Perfil de origem não encontrado."))?;
    Ok((agents.remove(index), agents))
}

/// The open conversation of `agent`, or why it cannot receive delegations.
pub(super) fn capture_target(
    agent: &crate::accounts::Account,
) -> io::Result<Box<dyn DelegationTarget>> {
    capture_target_in(crate::provider::registry(), agent)
}

pub(crate) fn capture_target_in(
    registry: &crate::provider::Registry,
    agent: &crate::accounts::Account,
) -> io::Result<Box<dyn DelegationTarget>> {
    registry
        .require(&agent.provider, Capability::Delegation)?
        .delegation()
        .ok_or_else(|| io::Error::other("Delegação indisponível."))?
        .capture(&agent.home)
}

pub(super) fn capture_project_target(
    agent: &crate::accounts::Account,
    chat: uuid::Uuid,
) -> io::Result<Box<dyn DelegationTarget>> {
    crate::provider::registry()
        .require(&agent.provider, Capability::Delegation)?
        .delegation()
        .ok_or_else(|| io::Error::other("Delegação indisponível."))?
        .capture_project(&agent.home, chat)
}

pub(super) fn caller_chat(
    state: &crate::project_sessions::ProjectSessions,
    caller: &crate::accounts::Account,
) -> io::Result<Option<(uuid::Uuid, uuid::Uuid)>> {
    let Some(id) = env::var_os("ANGELOS_PROJECT_CHAT").filter(|id| !id.is_empty()) else {
        return Ok(None);
    };
    let id = id
        .to_str()
        .and_then(|id| uuid::Uuid::parse_str(id).ok())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid caller project chat ID.",
            )
        })?;
    let projects = crate::projects::list()?;
    projects
        .iter()
        .find_map(|project| {
            state
                .projects
                .get(&project.id)?
                .chats()
                .get(&id)
                .filter(|chat| chat.account == caller.id && chat.enabled)
                .map(|_| (project.id, id))
        })
        .map(Some)
        .ok_or_else(|| io::Error::other("The caller project chat is no longer available."))
}

enum DestinationSelector<'a> {
    Chat(uuid::Uuid),
    Agent(&'a str),
}

pub(super) struct DelegationRequest<'a> {
    destination: DestinationSelector<'a>,
    expected_thread: Option<&'a str>,
    pub(super) message: &'a str,
    open_if_closed: bool,
}

impl<'a> DelegationRequest<'a> {
    pub(super) fn parse(params: &'a Value, allow_open: bool) -> io::Result<Self> {
        let message = argument(params, "message")?;
        let args = &params["arguments"];
        let chat = optional_uuid(params, "chat_id")?;
        let name = args
            .get("agent")
            .map(|_| argument(params, "agent"))
            .transpose()?;
        let destination = match (chat, name) {
            (Some(chat), None) => DestinationSelector::Chat(chat),
            (None, Some(name)) => DestinationSelector::Agent(name),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Specify either chat_id or agent.",
                ));
            }
        };
        let open_if_closed = match args.get("open_if_closed").filter(|_| allow_open) {
            Some(value) => value.as_bool().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "open_if_closed must be a boolean.",
                )
            })?,
            None => false,
        };
        if open_if_closed && matches!(destination, DestinationSelector::Agent(_)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "open_if_closed requires chat_id.",
            ));
        }
        let expected_thread = args
            .get("thread_id")
            .map(|_| argument(params, "thread_id"))
            .transpose()?;
        Ok(Self {
            destination,
            expected_thread,
            message,
            open_if_closed,
        })
    }
}

pub(super) struct ResolvedDestination {
    pub(super) sender: crate::accounts::Account,
    pub(super) agent: String,
    pub(super) target: Box<dyn DelegationTarget>,
    pub(super) route: Option<ProjectRoute>,
}

pub(super) fn resolve_destination(
    request: &DelegationRequest<'_>,
) -> io::Result<ResolvedDestination> {
    let (sender, mut agents) = participants()?;
    agents.push(sender.clone());
    let data = crate::platform::data_dir()?;
    let state = crate::project_sessions::ProjectSessions::load(&data)?;
    let caller = caller_chat(&state, &sender)?;
    let (chat_id, name) = match request.destination {
        DestinationSelector::Chat(id) => (Some(id), None),
        DestinationSelector::Agent(name) => (None, Some(name)),
    };
    let expected = request.expected_thread;
    if chat_id.is_some() || caller.is_some() {
        let mut candidates = state
            .projects
            .iter()
            .filter(|(project, _)| {
                chat_id.is_some()
                    || caller.is_some_and(|(caller_project, _)| **project == caller_project)
            })
            .flat_map(|(project, session)| {
                session.chats().iter().filter_map(|(id, chat)| {
                    let account = agents.iter().find(|account| account.id == chat.account)?;
                    let matches = chat_id.map_or_else(
                        || name == Some(account.name.as_str()),
                        |requested| requested == *id,
                    );
                    (chat.enabled && matches).then_some((*project, *id, chat, account))
                })
            });
        let (project_id, id, chat, account) = candidates
            .next()
            .ok_or_else(|| io::Error::other("Project chat not found."))?;
        if candidates.next().is_some() {
            return Err(io::Error::other(
                "More than one chat matches. Specify chat_id.",
            ));
        }
        if caller.is_some_and(|(_, sender_id)| sender_id == id)
            || (caller.is_none() && account.id == sender.id)
        {
            return Err(io::Error::other("The destination is the caller."));
        }
        let project = crate::projects::list()?
            .into_iter()
            .find(|project| project.id == project_id)
            .ok_or_else(|| io::Error::other("The destination project is unavailable."))?;
        let capture = || {
            let state = crate::project_sessions::ProjectSessions::load(&data)?;
            let binding = state
                .projects
                .get(&project_id)
                .and_then(|session| session.chats().get(&id))
                .filter(|binding| binding.enabled && binding.account == account.id)
                .ok_or_else(|| io::Error::other("The destination project chat changed."))?;
            Ok::<_, io::Error>(
                binding
                    .worktree
                    .map(|worktree| {
                        project_checkout(&project, &data, worktree).map(|path| (worktree, path))
                    })
                    .transpose()?
                    .and_then(|(worktree, path)| {
                        capture_project_target(account, id)
                            .ok()
                            .map(|target| (worktree, path, target))
                    }),
            )
        };
        let (worktree, path, target) = if request.open_if_closed {
            match capture()? {
                Some(destination) => destination,
                None => {
                    if expected
                        .zip(chat.thread.as_deref())
                        .is_some_and(|(expected, saved)| expected != saved)
                    {
                        return Err(io::Error::other(
                            "The saved destination conversation changed. List agents again.",
                        ));
                    }
                    crate::provider::registry()
                        .require(&account.provider, Capability::Delegation)?;
                    wait_for_project_chat(&data, project_id, id, &account.id, capture)?
                }
            }
        } else {
            let worktree = chat
                .worktree
                .ok_or_else(|| io::Error::other("Open the destination project chat first."))?;
            let path = project_checkout(&project, &data, worktree)?;
            (worktree, path, capture_project_target(account, id)?)
        };
        target.check_workspace(id, &path)?;
        target.check_conversation(expected)?;
        let route = ProjectRoute {
            data,
            project: project_id,
            chat: id,
            account: account.id.clone(),
            worktree,
            checkout: crate::live::CheckoutIdentity::capture(&path)?,
            thread: target.conversation().to_owned(),
        };
        return Ok(ResolvedDestination {
            sender,
            agent: account.name.clone(),
            target,
            route: Some(route),
        });
    }
    let mut matches = agents
        .iter()
        .filter(|agent| Some(agent.name.as_str()) == name && agent.id != sender.id);
    let account = matches
        .next()
        .ok_or_else(|| io::Error::other("Destination not found."))?;
    if matches.next().is_some() {
        return Err(io::Error::other("More than one agent has that name."));
    }
    if state.projects.values().any(|session| {
        session
            .chats()
            .values()
            .any(|chat| chat.enabled && chat.account == account.id)
    }) {
        return Err(io::Error::other(
            "Specify chat_id for a project destination.",
        ));
    }
    let target = capture_target(account)?;
    target.check_conversation(expected)?;
    Ok(ResolvedDestination {
        sender,
        agent: account.name.clone(),
        target,
        route: None,
    })
}

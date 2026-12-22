mod routing;
mod usage;

pub(crate) use routing::capture_target_in;
use routing::{
    DelegationRequest, ResolvedDestination, caller_chat, capture_target, participants,
    resolve_destination,
};
use usage::get_usage;

use std::{
    collections::HashMap,
    env,
    io::{self, BufRead, Read, Write},
    sync::Arc,
};

use crate::{
    delegations::{
        DelegationControl, DelegationState as State, capture_project_target, project_checkout,
    },
    diagnostics,
    provider::Capability,
};
use serde_json::{Value, json};

#[cfg(test)]
use crate::delegations::ProjectRoute;

const MAX_REQUEST_LINE_BYTES: usize = 1024 * 1024;

fn read_request_line(input: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<usize> {
    line.clear();
    let length = (&mut *input)
        .take((MAX_REQUEST_LINE_BYTES + 1) as u64)
        .read_until(b'\n', line)?;
    if length > MAX_REQUEST_LINE_BYTES && !line.ends_with(b"\n") {
        input.skip_until(b'\n')?;
    }
    Ok(length)
}

pub fn serve() -> io::Result<()> {
    let mut jobs = HashMap::new();
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    let mut input = stdin.lock();
    let mut line = Vec::new();
    loop {
        let length = read_request_line(&mut input, &mut line)?;
        if length == 0 {
            break;
        }
        if length > MAX_REQUEST_LINE_BYTES {
            writeln!(
                stdout,
                "{}",
                json!({
                    "jsonrpc": "2.0", "id": null,
                    "error": {"code": -32600, "message": "MCP request exceeds the 1 MiB line limit"}
                })
            )?;
            stdout.flush()?;
            continue;
        }
        let Ok(request) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let Some(id) = request.get("id") else {
            continue;
        };
        let response = match request["method"].as_str() {
            Some("initialize") => json!({
                "protocolVersion": "2025-03-26",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "angelos", "version": env!("CARGO_PKG_VERSION")}
            }),
            Some("ping") => json!({}),
            Some("tools/list") => {
                let mut listing = json!({"tools": [
                    {"name":"list_projects","description":"List Angelos projects with stable IDs and configured chat counts.","inputSchema":{"type":"object","properties":{"query":{"type":"string","description":"Optional project name filter."}}}},
                    {"name":"list_agents","description":"List Angelos agents. Supply project_id for the chats configured in a project, or scope=all for chats across projects.","inputSchema":{"type":"object","properties":{"project_id":{"type":"string","format":"uuid"},"scope":{"type":"string","enum":["all"]}}}},
                    {"name":"get_agent","description":"Look up a project chat by its stable ID.","inputSchema":{"type":"object","properties":{"chat_id":{"type":"string","format":"uuid"}},"required":["chat_id"]}},
                    {"name":"list_worktrees","description":"List managed worktrees and their chat bindings in a project.","inputSchema":{"type":"object","properties":{"project_id":{"type":"string","format":"uuid"}},"required":["project_id"]}},
                    {"name":"get_usage","description":"Read provider usage for all Angelos profiles or only your own. Reports quota windows, resets, freshness and conversation tokens. Refresh also evaluates enabled Codex rotation policies. Set refresh=false to read cached usage without evaluating rotation.","inputSchema":{"type":"object","properties":{"scope":{"type":"string","enum":["all","self"],"default":"all"},"refresh":{"type":"boolean","default":true}}}},
                    {"name":"queue_delegation","description":"Queue work on the destination conversation and immediately return a delegation ID. Use delegation_status for progress and response.","inputSchema":{"type":"object","properties":{"agent":{"type":"string","description":"Chat name in the caller project."},"chat_id":{"type":"string","format":"uuid","description":"Stable chat destination, also for cross-project sends."},"message":{"type":"string"},"thread_id":{"type":"string","description":"Expected active thread from list_agents. Refuse delivery if it changed."}},"required":["message"]}},
                    {"name":"delegation_status","description":"Get the state and result of a delegation submitted by this MCP session.","inputSchema":{"type":"object","properties":{"delegation_id":{"type":"string"}},"required":["delegation_id"]}},
                    {"name":"cancel_delegation","description":"Cancel your delegation before its send starts.","inputSchema":{"type":"object","properties":{"delegation_id":{"type":"string"}},"required":["delegation_id"]}},
                    {"name":"send_to_agent","description":"Send a task to another Angelos agent using its configured provider account and wait for its response.","inputSchema":{
                        "type":"object",
                        "properties":{"agent":{"type":"string","description":"Chat name in the caller project."},"chat_id":{"type":"string","format":"uuid","description":"Stable chat destination, also for cross-project sends."},"message":{"type":"string"},"open_if_closed":{"type":"boolean","default":false,"description":"With chat_id, start or resume the destination in the background if needed."},"thread_id":{"type":"string","description":"Expected active thread from list_agents. Refuse delivery if it changed."}},
                        "required":["message"]
                    }}
                ]});
                listing["tools"]
                    .as_array_mut()
                    .unwrap()
                    .extend(crate::theme_ai::tools());
                listing
            }
            Some("tools/call") => match call_tool(id, &request["params"], &mut jobs) {
                Ok(text) => json!({"content":[{"type":"text","text":text}]}),
                Err(error) => {
                    json!({"isError":true,"content":[{"type":"text","text":error.to_string()}]})
                }
            },
            _ => {
                writeln!(
                    stdout,
                    "{}",
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}})
                )?;
                stdout.flush()?;
                continue;
            }
        };
        writeln!(
            stdout,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"result":response})
        )?;
        stdout.flush()?;
    }
    Ok(())
}

struct Job {
    control: Arc<DelegationControl>,
    agent: String,
    thread: String,
    created: std::time::Instant,
}

impl Job {
    fn describe(&self, id: &str) -> String {
        let mut value = match &*self.control.state() {
            State::Pending => json!({"status":"pending"}),
            State::Queued => json!({"status":"queued"}),
            State::Sending => json!({"status":"sending"}),
            State::Running(turn) => json!({"status":"running","turn_id":turn}),
            State::Cancelled => json!({"status":"cancelled"}),
            State::Completed(messages) => json!({"status":"completed","messages":messages}),
            State::Failed(error) => json!({"status":"failed","error":error}),
        };
        value["delegation_id"] = json!(id);
        value["agent"] = json!(self.agent);
        value["thread_id"] = json!(self.thread);
        value.to_string()
    }
}

fn call_tool(id: &Value, params: &Value, jobs: &mut HashMap<String, Job>) -> io::Result<String> {
    match params["name"].as_str() {
        Some("queue_delegation") => queue_delegation(id, params, jobs),
        Some(tool @ ("delegation_status" | "cancel_delegation")) => {
            let id = argument(params, "delegation_id")?;
            let job = jobs
                .get(id)
                .ok_or_else(|| io::Error::other("Delegação desconhecida nesta sessão MCP."))?;
            if tool == "cancel_delegation" {
                job.control.cancel()?;
                diagnostics::event("mcp.delegation.cancel", json!({"call":id}));
            }
            Ok(job.describe(id))
        }
        _ => audited_invoke(id, params),
    }
}

fn argument<'a>(params: &'a Value, name: &str) -> io::Result<&'a str> {
    params["arguments"][name]
        .as_str()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| io::Error::other(format!("Argumento obrigatório: {name}")))
}

fn queue_delegation(
    id: &Value,
    params: &Value,
    jobs: &mut HashMap<String, Job>,
) -> io::Result<String> {
    if jobs.len() >= 64 {
        let oldest = jobs
            .iter()
            .filter(|(_, job)| {
                matches!(
                    *job.control.state(),
                    State::Cancelled | State::Completed(_) | State::Failed(_)
                )
            })
            .min_by_key(|(_, job)| job.created)
            .map(|(id, _)| id.clone());
        if let Some(oldest) = oldest {
            jobs.remove(&oldest);
        } else {
            return Err(io::Error::other(
                "Limite de delegações simultâneas atingido.",
            ));
        }
    }

    let request = DelegationRequest::parse(params, false)?;
    let body = request.message.to_owned();
    let ResolvedDestination {
        sender: source,
        agent,
        target: destination,
        route,
    } = resolve_destination(&request)?;
    let thread = destination.conversation().to_owned();
    let trace = uuid::Uuid::new_v4().to_string();
    let control = DelegationControl::new(route);
    let control = Arc::new(control);
    let sender = source.name.clone();
    let source_id = source.id;
    let request_id = id.clone();
    std::thread::Builder::new().name("angelos-delegation".into()).spawn({
        let control = control.clone();
        let trace = trace.clone();
        let recipient = agent.clone();
        move || diagnostics::correlated(trace, || {
            let started = std::time::Instant::now();
            diagnostics::event("mcp.request", json!({
                "rpc_id": request_id, "tool": "queue_delegation", "sender": source_id,
                "recipient": recipient, "message_bytes": body.len()
            }));
            let result = destination.send(&sender, &body, Some(&control));
            diagnostics::event("mcp.result", json!({
                "rpc_id": request_id, "ok": result.is_ok(), "elapsed_ms": started.elapsed().as_millis(),
                "error_kind": result.as_ref().err().map(|error| format!("{:?}", error.kind()))
            }));
            control.complete(result);
        })
    })?;
    let job = Job {
        control,
        agent,
        thread,
        created: std::time::Instant::now(),
    };
    let reply = job.describe(&trace);
    jobs.insert(trace, job);
    Ok(reply)
}

#[cfg(test)]
mod tests {
    #[test]
    fn oversized_request_is_discarded_without_losing_the_next_frame() -> std::io::Result<()> {
        let mut payload = vec![b'x'; super::MAX_REQUEST_LINE_BYTES + 64];
        payload.extend_from_slice(b"\n{}\n");
        let mut reader = std::io::Cursor::new(payload);
        let mut line = Vec::new();
        assert_eq!(
            super::read_request_line(&mut reader, &mut line)?,
            super::MAX_REQUEST_LINE_BYTES + 1,
        );
        assert_eq!(super::read_request_line(&mut reader, &mut line)?, 3);
        assert_eq!(line, b"{}\n");
        Ok(())
    }

    use super::{DelegationControl, State};

    #[test]
    fn a_queued_route_refuses_a_rebound_chat_before_send() -> std::io::Result<()> {
        use super::ProjectRoute;
        use crate::project_sessions::ProjectSessions;
        use serde_json::json;
        use uuid::Uuid;

        let data = tempfile::tempdir()?;
        let project = Uuid::new_v4();
        let original = Uuid::new_v4();
        let mut state = ProjectSessions::default();
        let session = state.projects.entry(project).or_default();
        let chat = session.enable_account("receiver".into());
        let binding = session.chat_mut(&chat).unwrap();
        binding.worktree = Some(Uuid::new_v4());
        state.save(data.path())?;
        let checkout = serde_json::from_value(json!({"root":data.path(),"git_dir":data.path()}))?;
        let control = DelegationControl::new(Some(ProjectRoute {
            data: data.path().to_owned(),
            project,
            chat,
            account: "receiver".into(),
            worktree: original,
            checkout,
            thread: "captured".into(),
            branch: None,
        }));
        control.mark_queued();
        let error = control.begin_send().unwrap_err();
        assert!(error.to_string().contains("worktree changed"), "{error}");
        assert!(matches!(*control.state(), State::Queued));
        Ok(())
    }

    #[test]
    fn cancel_is_only_allowed_before_send() {
        let pending = DelegationControl::new(None);
        pending.mark_queued();
        pending.cancel().unwrap();
        assert!(pending.begin_send().is_err());
        pending.complete(Ok(vec!["late".into()]));
        assert!(pending.cancelled());

        let sending = DelegationControl::new(None);
        sending.begin_send().unwrap();
        assert!(sending.cancel().is_err());
        sending.mark_running("turn-1");
        assert!(matches!(&*sending.state(), State::Running(id) if id == "turn-1"));
    }
}

fn audited_invoke(id: &Value, params: &Value) -> io::Result<String> {
    let trace = uuid::Uuid::new_v4().to_string();
    diagnostics::correlated(trace, || {
        let started = std::time::Instant::now();
        diagnostics::event(
            "mcp.request",
            json!({
                "rpc_id": id,
                "tool": params["name"],
                "sender": env::var_os("ANGELOS_AGENT").as_deref().map(std::path::Path::new).map(diagnostics::profile),
                "recipient": params["arguments"]["agent"].as_str(),
                "message_bytes": params["arguments"]["message"].as_str().map(str::len),
            }),
        );
        let result = invoke(params);
        diagnostics::event(
            "mcp.result",
            json!({
                "rpc_id": id, "ok": result.is_ok(), "elapsed_ms": started.elapsed().as_millis(),
                "result_bytes": result.as_ref().ok().map(String::len),
                "error_kind": result.as_ref().err().map(|error| format!("{:?}", error.kind())),
            }),
        );
        result
    })
}

fn invoke(params: &Value) -> io::Result<String> {
    match params["name"].as_str() {
        Some("get_theme_context") | Some("propose_theme") => {
            let (sender, _) = participants()?;
            let args = &params["arguments"];
            let result = if params["name"] == "get_theme_context" {
                crate::theme_ai::context(&sender.id, args)?
            } else {
                crate::theme_ai::propose(&sender.id, args)?
            };
            Ok(result.to_string())
        }
        Some("get_usage") => get_usage(params),
        Some("list_worktrees") => {
            participants()?;
            let id = optional_uuid(params, "project_id")?.ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "Missing project_id.")
            })?;
            let project = crate::projects::list()?
                .into_iter()
                .find(|project| project.id == id)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Project not found."))?;
            let data = crate::platform::data_dir()?;
            let state = crate::project_sessions::ProjectSessions::load(&data)?;
            let mut rows = Vec::new();
            for checkout in project.managed_checkouts(&data)? {
                let worktree = checkout.id;
                let chat_ids: Vec<_> = state
                    .projects
                    .get(&id)
                    .into_iter()
                    .flat_map(|session| session.chats())
                    .filter(|(_, chat)| chat.enabled && chat.worktree == Some(worktree))
                    .map(|(chat_id, _)| chat_id)
                    .collect();
                rows.push(json!({
                    "project_id": id,
                    "worktree_id": worktree,
                    "name": checkout.name,
                    "branch": checkout.branch,
                    "phase": checkout.phase,
                    "path_present": checkout.path.try_exists()?,
                    "shared": chat_ids.len() > 1,
                    "chat_ids": chat_ids,
                }));
            }
            Ok(json!(rows).to_string())
        }
        Some("list_projects") => {
            participants()?;
            let query = params["arguments"]
                .get("query")
                .map(|_| argument(params, "query"))
                .transpose()?
                .map(|value| value.to_lowercase());
            let state =
                crate::project_sessions::ProjectSessions::load(&crate::platform::data_dir()?)?;
            let projects: Vec<_> = crate::projects::list()?
                .into_iter()
                .filter(|project| query.as_ref().is_none_or(|query| project.name.to_lowercase().contains(query)))
                .map(|project| {
                    let chat_count = state.projects.get(&project.id).map_or(0, |session| {
                        session.chats().values().filter(|chat| chat.enabled).count()
                    });
                    json!({"project_id": project.id, "name": project.name, "chat_count": chat_count})
                })
                .collect();
            Ok(json!(projects).to_string())
        }
        Some("list_agents") => {
            if params["arguments"].get("project_id").is_some()
                || params["arguments"].get("scope").is_some()
            {
                let project = optional_uuid(params, "project_id")?;
                let scope = params["arguments"].get("scope");
                if scope.is_some_and(|value| value.as_str() != Some("all"))
                    || scope.is_some() == project.is_some()
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Specify project_id or scope=all.",
                    ));
                }
                return Ok(json!(project_agents(project)?).to_string());
            }
            let (caller, agents) = participants()?;
            let state =
                crate::project_sessions::ProjectSessions::load(&crate::platform::data_dir()?)?;
            if let Some((project, _)) = caller_chat(&state, &caller)? {
                return Ok(json!(project_agents(Some(project))?).to_string());
            }
            let rows = agents
                .into_iter()
                .map(|agent| {
                    let registry = crate::provider::registry();
                    let context = capture_target(&agent).and_then(|target| target.context());
                    let mut row = json!({
                        "agent": agent.name,
                        "provider": agent.provider,
                        "available": context.is_ok(),
                        "can_use_angelos_mcp": registry.supports(&agent.provider, Capability::McpTools),
                    });
                    // A structured reason tells the caller the agent cannot take delegations.
                    if let Err(error) = &context {
                        let reason = crate::provider::unavailable_in(error)
                            .map(ToString::to_string)
                            .unwrap_or_else(|| "O agente não tem uma conversa disponível para receber delegações.".into());
                        row["unavailable_reason"] = json!(reason);
                        if let Some(id) = registry.resolve(&agent.provider).ok()
                            .and_then(|adapter| adapter.usage())
                            .and_then(|source| source.usage_conversation(&agent.home))
                        {
                            row["thread_id"] = json!(id);
                        }
                    }
                    if let Ok(Value::Object(context)) = context {
                        row.as_object_mut().unwrap().extend(context);
                    }
                    row
                })
                .collect::<Vec<_>>();
            Ok(serde_json::to_string(&rows)?)
        }
        Some("get_agent") => {
            let id = optional_uuid(params, "chat_id")?
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing chat_id."))?;
            project_agents(None)?
                .into_iter()
                .find(|row| row["chat_id"].as_str() == Some(&id.to_string()))
                .map(|row| row.to_string())
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Project chat not found."))
        }
        Some("send_to_agent") => {
            let request = DelegationRequest::parse(params, true)?;
            let ResolvedDestination {
                sender,
                agent,
                target: destination,
                route,
            } = resolve_destination(&request)?;
            let thread = destination.conversation().to_owned();
            let control = DelegationControl::new(route);
            let messages = destination.send(&sender.name, request.message, Some(&control))?;
            if messages.is_empty() {
                return Err(io::Error::other("O agente terminou sem resposta."));
            }
            Ok(json!({"agent":agent, "thread_id":thread, "messages":messages}).to_string())
        }
        _ => Err(io::Error::other("Unknown tool")),
    }
}

fn optional_uuid(params: &Value, field: &str) -> io::Result<Option<uuid::Uuid>> {
    params["arguments"]
        .get(field)
        .map(|_| {
            uuid::Uuid::parse_str(argument(params, field)?)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
        })
        .transpose()
}

fn project_agents(project_id: Option<uuid::Uuid>) -> io::Result<Vec<Value>> {
    let (caller, mut accounts) = participants()?;
    accounts.push(caller.clone());
    let accounts: HashMap<_, _> = accounts
        .iter()
        .map(|account| (&account.id, account))
        .collect();
    let data = crate::platform::data_dir()?;
    let state = crate::project_sessions::ProjectSessions::load(&data)?;
    let projects = crate::projects::list()?;
    let own_chat = caller_chat(&state, &caller)?;
    if project_id.is_some_and(|id| !projects.iter().any(|project| project.id == id)) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Project not found.",
        ));
    }
    let mut rows = Vec::new();
    for project in projects
        .iter()
        .filter(|project| project_id.is_none_or(|id| id == project.id))
    {
        let Some(session) = state.projects.get(&project.id) else {
            continue;
        };
        for (chat_id, chat) in session.chats() {
            let Some(account) = accounts.get(&chat.account).filter(|_| chat.enabled) else {
                continue;
            };
            let checkout = chat
                .worktree
                .and_then(|id| project.managed_checkout(&data, id).ok());
            let target = (|| {
                let worktree = chat
                    .worktree
                    .ok_or_else(|| io::Error::other("Open the project chat first."))?;
                let path = project_checkout(project, &data, worktree)?;
                let target = capture_project_target(account, *chat_id)?;
                target.check_workspace(*chat_id, &path)?;
                let context = target.context()?;
                Ok::<_, io::Error>(context)
            })();
            rows.push(json!({
                "project_id": project.id,
                "project": project.name,
                "chat_id": chat_id,
                "agent": account.name,
                "provider": account.provider,
                "worktree_id": chat.worktree,
                "branch": checkout.as_ref().map(|record| record.branch.strip_prefix("refs/heads/").unwrap_or(&record.branch)),
                "worktree_state": checkout.as_ref().map(|record| record.phase),
                "thread_id": target.as_ref().ok().and_then(|context| context["thread_id"].as_str()).or(chat.thread.as_deref()),
                "is_self": own_chat == Some((project.id, *chat_id)),
                "can_use_angelos_mcp": crate::provider::registry()
                    .supports(&account.provider, Capability::McpTools),
                "available": target.is_ok(),
                "can_open_for_delegation": crate::provider::registry()
                    .supports(&account.provider, Capability::Delegation),
                "unavailable_reason": target.err().map(|error| error.to_string()),
            }));
        }
    }
    Ok(rows)
}

const CHAT_OPEN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct ChatOpenRequest {
    pub project: uuid::Uuid,
    pub chat: uuid::Uuid,
    pub account: crate::accounts::AccountId,
}

fn wait_for_project_chat<T>(
    data: &std::path::Path,
    project: uuid::Uuid,
    chat: uuid::Uuid,
    account: &crate::accounts::AccountId,
    capture: impl Fn() -> io::Result<Option<T>>,
) -> io::Result<T> {
    let directory = data.join("chat-open-requests");
    std::fs::create_dir_all(&directory)?;
    let request = tempfile::tempdir_in(directory)?;
    let mut payload = tempfile::NamedTempFile::new_in(request.path())?;
    serde_json::to_writer(
        &mut payload,
        &ChatOpenRequest {
            project,
            chat,
            account: account.clone(),
        },
    )?;
    payload.persist(request.path().join("request.json"))?;
    diagnostics::event(
        "mcp.chat.open_requested",
        json!({"project":project, "chat":chat}),
    );
    let deadline = std::time::Instant::now() + CHAT_OPEN_TIMEOUT;
    while std::time::Instant::now() < deadline {
        if let Some(destination) = capture()? {
            return Ok(destination);
        }
        match std::fs::read_to_string(request.path().join("failure")) {
            Ok(error) => return Err(io::Error::other(error)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "The destination chat did not become ready. Check that the Angelos desktop is running and the provider is signed in.",
    ))
}

pub(crate) fn pending_chat_opens(
    data: &std::path::Path,
) -> Vec<(std::path::PathBuf, ChatOpenRequest)> {
    let Ok(entries) = std::fs::read_dir(data.join("chat-open-requests")) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            let directory = entry.ok()?.path();
            let request = directory.join("request.json");
            let age = request.metadata().ok()?.modified().ok()?.elapsed().ok()?;
            if age >= CHAT_OPEN_TIMEOUT {
                // A terminated MCP process may leave its temporary request behind.
                let _ = std::fs::remove_file(request);
                let _ = std::fs::remove_file(directory.join("failure"));
                let _ = std::fs::remove_dir(directory);
                return None;
            }
            let bytes = std::fs::read(request).ok()?;
            Some((directory, serde_json::from_slice(&bytes).ok()?))
        })
        .collect()
}

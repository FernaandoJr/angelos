use std::io;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{caller_chat, participants};
use crate::provider::Capability;

#[derive(Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum UsageScope {
    #[default]
    All,
    #[serde(rename = "self")]
    SelfOnly,
}

#[derive(Deserialize)]
#[serde(default)]
struct UsageArguments {
    scope: UsageScope,
    refresh: bool,
}

impl Default for UsageArguments {
    fn default() -> Self {
        Self {
            scope: UsageScope::All,
            refresh: true,
        }
    }
}

pub(super) fn get_usage(params: &Value) -> io::Result<String> {
    use crate::usage;

    let arguments = match params.get("arguments") {
        Some(value) if !value.is_null() => UsageArguments::deserialize(value)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?,
        _ => UsageArguments::default(),
    };
    let own_only = arguments.scope == UsageScope::SelfOnly;
    let refresh = arguments.refresh;
    let (sender, others) = participants()?;
    let sender_id = sender.id.clone();
    let data = crate::platform::data_dir()?;
    let project_sessions = crate::project_sessions::ProjectSessions::load(&data)?;
    let sender_chat = caller_chat(&project_sessions, &sender)?.map(|(_, chat)| chat);
    let policy = if refresh {
        crate::accounts::saved_rotation(&crate::provider::ProviderId::CODEX)?
    } else {
        None
    };
    let mut evaluations = Vec::new();
    let agents = std::iter::once(sender).chain(others.into_iter().filter(|_| !own_only));
    let rows: Vec<_> = agents
        .map(|agent| {
            let adapter = crate::provider::registry().resolve(&agent.provider);
            let source = adapter.as_ref().ok().and_then(|adapter| adapter.usage());
            let Some(source) = source else {
                // Report why instead of an empty row that looks like missing data.
                let unavailable = match adapter {
                    Ok(adapter) => adapter.unsupported(Capability::Usage),
                    Err(error) => error,
                };
                return json!({
                    "agent": agent.name,
                    "provider": agent.provider,
                    "is_self": agent.id == sender_id,
                    "usage_supported": false,
                    "unavailable_reason": unavailable.to_string(),
                });
            };
            let conversation = || {
                if agent.id == sender_id
                    && agent.provider == crate::provider::ProviderId::CODEX
                    && let Some(chat) = sender_chat
                {
                    return crate::live::project_usage_thread(&agent.home, chat);
                }
                source.usage_conversation(&agent.home)
            };
            let mut thread = conversation();
            let mut session_open = thread.is_some() || source.session_open(&agent.home);
            let mut snapshot = usage::read(&agent.home, thread.as_deref());
            let mut refresh_failed = false;
            let check_rotation = refresh
                && agent.provider == crate::provider::ProviderId::CODEX
                && policy
                    .as_ref()
                    .is_some_and(|policy| policy.includes(&agent.id));
            if refresh
                && (check_rotation
                    || snapshot
                        .limits
                        .as_ref()
                        .is_none_or(|limits| limits.stale(usage::now())))
            {
                let refresh_profile = || {
                    if session_open {
                        source.refresh_open_session(&agent.home, true)
                    } else {
                        source.refresh_closed_profile(&agent.home, true)
                    }
                };
                let result = if check_rotation {
                    usage::refresh_for_rotation(&agent.home, refresh_profile)
                } else {
                    refresh_profile()
                };
                refresh_failed = result.is_err();
                thread = conversation();
                session_open = thread.is_some() || source.session_open(&agent.home);
                snapshot = usage::read(&agent.home, thread.as_deref());
            }
            if check_rotation && session_open {
                let result = if refresh_failed {
                    json!({"status": "quota_unavailable"})
                } else {
                    crate::account_rotation::desktop::evaluate(&data, &agent.id)
                        .unwrap_or_else(|_| json!({"status": "desktop_unavailable"}))
                };
                evaluations.push(json!({"agent": agent.name, "evaluation": result}));
            }
            json!({
                "agent": agent.name,
                "provider": agent.provider,
                "usage_supported": true,
                "is_self": agent.id == sender_id,
                "session_open": session_open,
                "thread_id": thread,
                "limits": snapshot.limits.as_ref().map(|limits| limits.report(usage::now())),
                "refresh_failed": refresh_failed,
                "snapshot_error": snapshot.error,
                "conversation_tokens": snapshot.tokens,
            })
        })
        .collect();
    let mut response = json!({"profiles": rows});
    if !evaluations.is_empty() {
        response["rotation"] = json!(evaluations);
    }
    Ok(response.to_string())
}

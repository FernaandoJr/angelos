use std::{
    collections::HashSet,
    fs,
    io::{self, BufRead, BufReader},
    path::Path,
};

use serde::Deserialize;
use uuid::Uuid;

use crate::{
    provider::UsageSource,
    usage::{self, AccountIdentity, TokenCounts, TokenUsage},
};

pub(super) const ACTIVE_SESSION: &str = "angelos-copilot-active-session";

pub(super) struct CopilotUsage;

impl UsageSource for CopilotUsage {
    fn refresh_open_session(&self, home: &Path, _manual: bool) -> io::Result<()> {
        let Some(id) = self.usage_conversation(home) else {
            return Ok(());
        };
        let path = home.join("session-state").join(&id).join("events.jsonl");
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        if let Some(tokens) = read_tokens(BufReader::new(file))?
            && usage::read(home, Some(&id)).tokens.as_ref() != Some(&tokens)
        {
            usage::save_tokens(home, &id, tokens)?;
        }
        Ok(())
    }

    fn refresh_closed_profile(&self, _home: &Path, _manual: bool) -> io::Result<()> {
        Ok(())
    }

    fn identity(&self, _home: &Path) -> io::Result<Option<AccountIdentity>> {
        Ok(None)
    }

    fn usage_conversation(&self, home: &Path) -> Option<String> {
        let lock = fs::OpenOptions::new()
            .write(true)
            .open(home.join("angelos-session.lock"))
            .ok()?;
        match lock.try_lock() {
            Ok(()) => {
                // Release the probe even if a fork inherited its file descriptor.
                let _ = lock.unlock();
                return None;
            }
            Err(fs::TryLockError::WouldBlock) => {}
            Err(_) => return None,
        }
        let id = fs::read_to_string(home.join(ACTIVE_SESSION)).ok()?;
        Uuid::parse_str(&id).ok().map(|id| id.to_string())
    }
}

#[derive(Deserialize)]
struct UsageEvent {
    #[serde(rename = "type")]
    kind: String,
    data: Option<UsagePayload>,
}

#[derive(Deserialize)]
struct UsagePayload {
    usage: Option<ModelUsage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelUsage {
    input_tokens: u64,
    output_tokens: u64,
    #[serde(default)]
    cache_read_tokens: u64,
    #[serde(default)]
    reasoning_tokens: u64,
    accounting: Option<Sequence>,
}

#[derive(Deserialize, Hash, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Sequence {
    source_session_id: String,
    sequence: u64,
}

fn read_tokens(input: impl BufRead) -> io::Result<Option<TokenUsage>> {
    let mut total = TokenCounts::default();
    let mut last = None;
    let mut seen = HashSet::new();
    for line in input.lines() {
        let line = line?;
        let Ok(event) = serde_json::from_str::<UsageEvent>(&line) else {
            continue;
        };
        if event.kind != "session.usage_record" {
            continue;
        }
        let Some(usage) = event.data.and_then(|data| data.usage) else {
            continue;
        };
        if let Some(sequence) = usage.accounting
            && !seen.insert(sequence)
        {
            continue;
        }
        let current = TokenCounts {
            input_tokens: usage.input_tokens,
            cached_input_tokens: usage.cache_read_tokens,
            output_tokens: usage.output_tokens,
            reasoning_output_tokens: usage.reasoning_tokens,
            total_tokens: usage.input_tokens.saturating_add(usage.output_tokens),
        };
        total.input_tokens = total.input_tokens.saturating_add(current.input_tokens);
        total.cached_input_tokens = total
            .cached_input_tokens
            .saturating_add(current.cached_input_tokens);
        total.output_tokens = total.output_tokens.saturating_add(current.output_tokens);
        total.reasoning_output_tokens = total
            .reasoning_output_tokens
            .saturating_add(current.reasoning_output_tokens);
        total.total_tokens = total.total_tokens.saturating_add(current.total_tokens);
        last = Some(current);
    }
    Ok(last.map(|last| TokenUsage {
        total,
        last,
        model_context_window: None,
    }))
}

#[cfg(test)]
#[test]
fn copilot_token_accounting_skips_duplicates_and_incomplete_events() -> io::Result<()> {
    let log = br#"{"type":"session.usage_record","data":{"usage":{"inputTokens":12,"outputTokens":4,"cacheReadTokens":6,"accounting":{"sourceSessionId":"fixture","sequence":1}}}}
{"type":"session.usage_record","data":{"usage":{"inputTokens":12,"outputTokens":4,"cacheReadTokens":6,"accounting":{"sourceSessionId":"fixture","sequence":1}}}}
{"type":"session.usage_record","data":{"usage":{"inputTokens":19,"outputTokens":7,"reasoningTokens":2}}}
{"type":"session.usage_record""#;
    let usage = read_tokens(log.as_slice())?.unwrap();
    assert_eq!(usage.total.total_tokens, 42);
    assert_eq!(usage.total.cached_input_tokens, 6);
    assert_eq!(usage.last.reasoning_output_tokens, 2);
    assert_eq!(usage.last.total_tokens, 26);
    Ok(())
}

#[cfg(test)]
#[test]
fn copilot_usage_reads_only_the_open_conversation() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let id = Uuid::new_v4().to_string();
    let other = Uuid::new_v4().to_string();
    fs::write(home.path().join(ACTIVE_SESSION), &id)?;
    for (session, input) in [(&id, 15), (&other, 90)] {
        let folder = home.path().join("session-state").join(session);
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("events.jsonl"), serde_json::json!({
            "type": "session.usage_record", "data": {"usage": {"inputTokens": input, "outputTokens": 5}}
        }).to_string())?;
    }
    let lock = fs::File::create(home.path().join("angelos-session.lock"))?;
    assert_eq!(CopilotUsage.usage_conversation(home.path()), None);
    lock.try_lock()?;
    assert_eq!(
        CopilotUsage.usage_conversation(home.path()),
        Some(id.clone())
    );
    CopilotUsage.refresh_open_session(home.path(), true)?;
    assert_eq!(
        usage::read(home.path(), Some(&id))
            .tokens
            .unwrap()
            .total
            .total_tokens,
        20
    );
    assert!(usage::read(home.path(), Some(&other)).tokens.is_none());
    assert!(usage::read(home.path(), Some(&id)).limits.is_none());
    Ok(())
}

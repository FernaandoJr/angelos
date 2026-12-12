use std::{
    collections::HashMap,
    fs,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

use gpui_terminal::PtyCommand;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Gemini, UsageSource, find_transcript};
use crate::usage::{self, AccountIdentity, TokenCounts, TokenUsage};

const ACTIVE: &str = "angelos-gemini-terminal.json";
const RUNTIME_ENV: &str = "ANGELOS_GEMINI_RUNTIME";
const EXECUTABLE_ENV: &str = "ANGELOS_GEMINI_EXECUTABLE";
const HOOK_NAME: &str = "angelos-session-observer";

pub(super) struct SessionUsage {
    registration: PathBuf,
    _runtime: tempfile::TempDir,
}

impl SessionUsage {
    pub(super) fn attach(
        home: &Path,
        cwd: &Path,
        executable: &Path,
        terminal: PtyCommand,
    ) -> io::Result<(PtyCommand, Self)> {
        configure_hook(&home.join(".gemini/settings.json"))?;
        let runtime = tempfile::Builder::new()
            .prefix("angelos-gemini-")
            .tempdir_in(home)?;
        fs::write(
            runtime.path().join("checkout.json"),
            serde_json::to_vec(cwd)?,
        )?;
        let registration = home.join(ACTIVE);
        crate::accounts::write_atomic(&registration, &serde_json::to_vec(runtime.path())?)?;
        let terminal = terminal
            .env(RUNTIME_ENV, runtime.path())
            .env(EXECUTABLE_ENV, executable);
        // Gemini prefers a pwsh.exe PATH alias even when Windows cannot spawn it.
        // Keep an explicitly selected PowerShell and otherwise use the system executable.
        #[cfg(windows)]
        let terminal = if let Some(shell) = system_powershell() {
            terminal.env("ComSpec", shell)
        } else {
            terminal
        };
        Ok((
            terminal,
            Self {
                registration,
                _runtime: runtime,
            },
        ))
    }
}

#[cfg(windows)]
fn system_powershell() -> Option<PathBuf> {
    let configured = std::env::var_os("ComSpec").map(PathBuf::from);
    if configured
        .as_deref()
        .and_then(Path::file_name)
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("pwsh.exe") || name.eq_ignore_ascii_case("powershell.exe")
        })
    {
        return None;
    }
    let shell = PathBuf::from(std::env::var_os("SystemRoot")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    shell.is_file().then_some(shell)
}

impl Drop for SessionUsage {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.registration);
    }
}

fn configure_hook(path: &Path) -> io::Result<()> {
    let mut settings: Value = serde_json::from_slice(&fs::read(path)?)?;
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Configuração de hooks do Gemini inválida.",
        )
    };
    let hooks = settings
        .as_object_mut()
        .ok_or_else(invalid)?
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(invalid)?;
    let command = if cfg!(windows) {
        "if ($env:ANGELOS_GEMINI_RUNTIME) { & $env:ANGELOS_GEMINI_EXECUTABLE agent hook gemini-cli }"
    } else {
        "if [ -n \"${ANGELOS_GEMINI_RUNTIME:-}\" ]; then \"$ANGELOS_GEMINI_EXECUTABLE\" agent hook gemini-cli; fi"
    };
    let hook = json!({"name": HOOK_NAME, "type": "command", "command": command, "timeout": 5000});
    let mut changed = false;
    for event in ["SessionStart", "BeforeAgent"] {
        let entries = hooks
            .entry(event)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(invalid)?;
        if !entries.iter().any(|group| {
            group["hooks"]
                .as_array()
                .is_some_and(|entries| entries.contains(&hook))
        }) {
            entries.push(json!({"hooks": [hook]}));
            changed = true;
        }
    }
    if !changed {
        return Ok(());
    }
    crate::accounts::write_atomic(path, &serde_json::to_vec_pretty(&settings)?)
}

pub(super) fn handle_hook(input: &mut dyn Read) -> io::Result<()> {
    let Some(runtime) = std::env::var_os(RUNTIME_ENV).map(PathBuf::from) else {
        return Ok(());
    };
    record_conversation(&runtime, input)?;
    println!("{{}}");
    Ok(())
}

fn record_conversation(runtime: &Path, input: &mut dyn Read) -> io::Result<()> {
    #[derive(Deserialize)]
    struct Hook {
        session_id: Uuid,
        cwd: PathBuf,
        hook_event_name: String,
    }
    let hook: Hook = serde_json::from_reader(input.take(64 * 1024))?;
    if !matches!(
        hook.hook_event_name.as_str(),
        "SessionStart" | "BeforeAgent"
    ) {
        return Ok(());
    }
    let checkout: PathBuf = serde_json::from_slice(&fs::read(runtime.join("checkout.json"))?)?;
    if hook.cwd.canonicalize()? != checkout.canonicalize()? {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Workspace do hook Gemini inválido.",
        ));
    }
    let marker = runtime.join("conversation");
    let id = hook.session_id.to_string();
    if fs::read_to_string(&marker).ok().as_deref() != Some(id.as_str()) {
        crate::accounts::write_atomic(&marker, id.as_bytes())?;
    }
    Ok(())
}

impl UsageSource for Gemini {
    fn refresh_open_session(&self, home: &Path, _manual: bool) -> io::Result<()> {
        let Some(conversation) = active_conversation(home) else {
            return Ok(());
        };
        let Some(transcript) = find_transcript(&home.join(".gemini/tmp"), conversation)? else {
            return Ok(());
        };
        let Some(tokens) = read_usage(BufReader::new(fs::File::open(transcript)?), conversation)?
        else {
            return Ok(());
        };
        if active_conversation(home) != Some(conversation) {
            return Ok(());
        }
        let id = conversation.to_string();
        if usage::read(home, Some(&id)).tokens.as_ref() != Some(&tokens) {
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
        active_conversation(home).map(|id| id.to_string())
    }
}

fn active_conversation(home: &Path) -> Option<Uuid> {
    let lock = fs::OpenOptions::new()
        .write(true)
        .open(home.join("angelos-session.lock"))
        .ok()?;
    if !matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)) {
        return None;
    }
    let runtime: PathBuf = serde_json::from_slice(&fs::read(home.join(ACTIVE)).ok()?).ok()?;
    if runtime.parent() != Some(home) {
        return None;
    }
    Uuid::parse_str(&fs::read_to_string(runtime.join("conversation")).ok()?).ok()
}

#[derive(Deserialize)]
struct Record {
    #[serde(rename = "sessionId")]
    session_id: Option<Uuid>,
    id: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    tokens: Option<NativeTokens>,
    #[serde(rename = "$rewindTo")]
    rewind: Option<String>,
    #[serde(rename = "$patch")]
    patch: Option<Patch>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Patch {
    #[serde(default)]
    remove_ids: Vec<String>,
    order_ids: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct NativeTokens {
    input: u64,
    output: u64,
    cached: u64,
    thoughts: u64,
    total: u64,
}

fn read_usage(mut input: impl BufRead, session: Uuid) -> io::Result<Option<TokenUsage>> {
    const MAX_LINE: u64 = 16 * 1024 * 1024;
    let mut line = Vec::new();
    input.by_ref().take(MAX_LINE).read_until(b'\n', &mut line)?;
    if serde_json::from_slice::<Record>(&line)?.session_id != Some(session) {
        return Ok(None);
    }
    let mut order = Vec::new();
    let mut entries = HashMap::new();
    loop {
        line.clear();
        if input.by_ref().take(MAX_LINE).read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if !line.ends_with(b"\n") {
            if line.len() == MAX_LINE as usize {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Registro Gemini excede o tamanho suportado.",
                ));
            }
            break; // The CLI may still be appending the final record.
        }
        let record: Record = serde_json::from_slice(&line)?;
        if let Some(rewind) = record.rewind
            && let Some(index) = order.iter().position(|id| id == &rewind)
        {
            for id in order.drain(index..) {
                entries.remove(&id);
            }
        }
        if let Some(patch) = record.patch {
            for id in &patch.remove_ids {
                entries.remove(id);
            }
            order = patch.order_ids.unwrap_or_else(|| {
                order.retain(|id| entries.contains_key(id));
                order
            });
        }
        if let Some(id) = record.id {
            if !entries.contains_key(&id) {
                order.push(id.clone());
            }
            entries.insert(
                id,
                record
                    .tokens
                    .filter(|_| record.kind.as_deref() == Some("gemini")),
            );
        }
    }
    let mut total = TokenCounts::default();
    let mut last = None;
    for native in order
        .iter()
        .filter_map(|id| entries.get(id).and_then(Option::as_ref))
    {
        let current = TokenCounts {
            input_tokens: native.input,
            cached_input_tokens: native.cached,
            output_tokens: native.output,
            reasoning_output_tokens: native.thoughts,
            total_tokens: native.total,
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
mod tests {
    use super::*;

    #[test]
    fn gemini_usage_reconstructs_the_current_transcript() -> io::Result<()> {
        let id = Uuid::new_v4();
        let input = [
            json!({"sessionId": id}),
            json!({"id": "a", "type": "gemini", "tokens": {"input": 8, "output": 3, "cached": 2, "thoughts": 1, "total": 12}}),
            json!({"id": "b", "type": "user"}),
            json!({"id": "c", "type": "gemini", "tokens": {"input": 99, "output": 1, "cached": 0, "thoughts": 0, "total": 100}}),
            json!({"$rewindTo": "b"}),
            json!({"id": "d", "type": "gemini", "tokens": {"input": 1, "output": 1, "cached": 0, "thoughts": 0, "total": 2}}),
            json!({"id": "d", "type": "gemini", "tokens": {"input": 2, "output": 3, "cached": 0, "thoughts": 0, "total": 5}}),
            json!({"$patch": {"orderIds": ["d", "a"]}}),
        ].iter().map(|value| format!("{value}\n")).collect::<String>();
        let input = input + r#"{"id":"#;
        let usage = read_usage(input.as_bytes(), id)?.expect("Gemini tokens");
        assert_eq!(usage.total.total_tokens, 17);
        assert_eq!(usage.last.cached_input_tokens, 2);
        assert!(read_usage(input.as_bytes(), Uuid::new_v4())?.is_none());
        Ok(())
    }

    #[test]
    fn gemini_hook_tracks_the_new_session_only_in_the_launch_checkout() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let checkout = fixture.path().join("checkout");
        let other = fixture.path().join("other");
        fs::create_dir(&checkout)?;
        fs::create_dir(&other)?;
        fs::write(
            fixture.path().join("checkout.json"),
            serde_json::to_vec(&checkout)?,
        )?;
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        for (id, event) in [(first, "SessionStart"), (second, "BeforeAgent")] {
            let input = json!({"session_id": id, "cwd": checkout, "hook_event_name": event});
            record_conversation(fixture.path(), &mut input.to_string().as_bytes())?;
        }
        let input = json!({"session_id": first, "cwd": other, "hook_event_name": "SessionStart"});
        assert!(record_conversation(fixture.path(), &mut input.to_string().as_bytes()).is_err());
        assert_eq!(
            fs::read_to_string(fixture.path().join("conversation"))?,
            second.to_string()
        );
        Ok(())
    }
}

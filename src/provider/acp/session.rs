use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use gpui_terminal::PtyCommand;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Client, Initialization};
use crate::{
    accounts,
    live::ConversationTitleSource,
    platform,
    projects::ActivityGuard,
    provider::{AgentRuntime, AgentSession, SessionRequest},
};

const TIMEOUT: Duration = Duration::from_secs(20);

pub(in crate::provider) fn open(
    request: SessionRequest<'_>,
    mut command: Command,
    terminal: PtyCommand,
    resume_arg: &str,
    title_source: Option<fn(&Path, &str) -> Option<ConversationTitleSource>>,
    compatible: impl FnOnce(&Initialization) -> io::Result<()>,
) -> io::Result<Box<dyn AgentSession>> {
    let home = &request.account.home;
    open_bound_with_title(request, |cwd, saved| {
        let mut client = Client::spawn(command.current_dir(cwd))?;
        let initialization = client.initialize(TIMEOUT)?;
        compatible(&initialization)?;
        let id = match saved {
            Some(id) => {
                client.request::<Value>(
                    "session/load",
                    json!({"sessionId": id, "cwd": cwd, "mcpServers": []}),
                    TIMEOUT,
                )?;
                Ok(id.to_owned())
            }
            None => create_session(&mut client, cwd),
        }?;
        let source = title_source.and_then(|source| source(home, &id));
        Ok((
            id.clone(),
            terminal.cwd(cwd).arg(resume_arg).arg(id),
            (),
            source,
        ))
    })
}

pub(in crate::provider) fn open_terminal<'a>(
    request: SessionRequest<'_>,
    terminal: PtyCommand,
    session_id: impl FnOnce(&Path, Option<&str>) -> io::Result<(&'a str, String)>,
) -> io::Result<Box<dyn AgentSession>> {
    open_bound(request, |cwd, saved| {
        let (resume_arg, id) = session_id(cwd, saved)?;
        let terminal = terminal.cwd(cwd).arg(resume_arg).arg(&id);
        Ok((id, terminal, ()))
    })
}

pub(in crate::provider) fn open_bound<Resource: Send + 'static>(
    request: SessionRequest<'_>,
    launch: impl FnOnce(&Path, Option<&str>) -> io::Result<(String, PtyCommand, Resource)>,
) -> io::Result<Box<dyn AgentSession>> {
    open_bound_with_title(request, |cwd, saved| {
        let (id, terminal, resource) = launch(cwd, saved)?;
        Ok((id, terminal, resource, None))
    })
}

fn open_bound_with_title<Resource: Send + 'static>(
    request: SessionRequest<'_>,
    launch: impl FnOnce(
        &Path,
        Option<&str>,
    ) -> io::Result<(
        String,
        PtyCommand,
        Resource,
        Option<ConversationTitleSource>,
    )>,
) -> io::Result<Box<dyn AgentSession>> {
    let home = &request.account.home;
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(home.join("angelos-session.lock"))?;
    lock.try_lock().map_err(|error| {
        io::Error::other(crate::i18n::UiError::with_arg(
            "profileSessionLocked",
            "detail",
            error.to_string(),
        ))
    })?;
    let lock = ProfileLock(lock);
    let checkout = request.checkout.as_ref();
    let canonical = checkout
        .map(|target| target.path.to_owned())
        .or_else(std::env::home_dir)
        .unwrap_or_else(|| home.clone())
        .canonicalize()?;
    let cwd = platform::terminal_directory(&canonical);
    let scope = checkout.map_or_else(|| "unscoped".into(), |target| target.id.to_string());
    let binding = home.join(format!("angelos-{}-{scope}.json", request.account.provider));
    let saved = match fs::read(&binding) {
        Ok(contents) => Some(serde_json::from_slice::<Binding>(&contents)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    if let Some(requested) = request.conversation
        && !saved.as_ref().is_some_and(|saved| requested == saved.id)
    {
        return Err(crate::i18n::io_message(
            io::ErrorKind::InvalidInput,
            "conversationOutsideProfile",
        ));
    }
    if let Some(saved) = &saved
        && saved.cwd.canonicalize()? != canonical
    {
        return Err(crate::i18n::io_message(
            io::ErrorKind::InvalidInput,
            "conversationFolderChanged",
        ));
    }
    let (id, terminal, resource, title_source) =
        launch(cwd, saved.as_ref().map(|saved| saved.id.as_str()))?;
    if id.is_empty() || id.starts_with('-') {
        return Err(crate::i18n::io_message(
            io::ErrorKind::InvalidData,
            "invalidCliSession",
        ));
    }
    if saved.is_none() {
        let saved = Binding {
            id: id.clone(),
            cwd: cwd.to_owned(),
        };
        accounts::write_json_atomic(&binding, &saved)?;
    }
    Ok(Box::new(TerminalSession {
        id,
        terminal,
        _resource: resource,
        title_source,
        _profile: lock,
        checkout: None,
    }))
}

fn create_session(client: &mut Client, cwd: &Path) -> io::Result<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct NewSession {
        session_id: String,
    }
    let session: NewSession = client.request(
        "session/new",
        json!({"cwd": cwd, "mcpServers": []}),
        TIMEOUT,
    )?;
    Ok(session.session_id)
}

#[derive(Deserialize, Serialize)]
pub(in crate::provider) struct Binding {
    pub(in crate::provider) id: String,
    cwd: PathBuf,
}

struct TerminalSession<Resource> {
    id: String,
    terminal: PtyCommand,
    _resource: Resource,
    title_source: Option<ConversationTitleSource>,
    _profile: ProfileLock,
    checkout: Option<ActivityGuard>,
}

struct ProfileLock(fs::File);

impl Drop for ProfileLock {
    fn drop(&mut self) {
        // On Unix a child between fork and exec can still hold the shared
        // file description. Release the lock before dropping our descriptor.
        let _ = self.0.unlock();
    }
}

impl<Resource: Send> AgentRuntime for TerminalSession<Resource> {
    fn conversation_identity(&self) -> Option<crate::live::ConversationIdentity> {
        Some(crate::live::ConversationIdentity::Known(self.id.clone()))
    }

    fn conversation_title_source(&self) -> Option<ConversationTitleSource> {
        self.title_source.clone()
    }
}

impl<Resource: Send> AgentSession for TerminalSession<Resource> {
    fn terminal(&self) -> PtyCommand {
        self.terminal.clone()
    }

    fn hold_checkout(&mut self, guard: ActivityGuard) {
        self.checkout = Some(guard);
    }
}

#[cfg(all(test, unix))]
#[test]
fn dropping_profile_guard_unlocks_while_a_shared_descriptor_is_open() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("profile.lock");
    let file = fs::File::create(&path)?;
    file.try_lock()?;
    let shared_descriptor = file.try_clone()?;
    let guard = ProfileLock(file);
    let next_session = fs::OpenOptions::new().write(true).open(path)?;
    assert!(matches!(
        next_session.try_lock(),
        Err(fs::TryLockError::WouldBlock)
    ));

    drop(guard);

    next_session.try_lock()?;
    drop(shared_descriptor);
    Ok(())
}

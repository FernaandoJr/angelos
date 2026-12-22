use std::{io, path::Path};

use crate::{
    accounts::Account,
    provider::{Capability, DelegationTarget},
};

pub(crate) fn capture_project_target(
    account: &Account,
    chat: uuid::Uuid,
) -> io::Result<Box<dyn DelegationTarget>> {
    crate::provider::registry()
        .require(&account.provider, Capability::Delegation)?
        .delegation()
        .ok_or_else(|| io::Error::other("Delegação indisponível."))?
        .capture_project(&account.home, chat)
}

#[derive(Clone)]
pub(crate) struct ProjectRoute {
    pub(crate) data: std::path::PathBuf,
    pub(crate) project: uuid::Uuid,
    pub(crate) chat: uuid::Uuid,
    pub(crate) account: crate::accounts::AccountId,
    pub(crate) worktree: Option<uuid::Uuid>,
    pub(crate) checkout: crate::live::CheckoutIdentity,
    pub(crate) thread: String,
    pub(crate) branch: Option<String>,
}

impl ProjectRoute {
    pub(crate) fn checked(
        data: &Path,
        destination: (uuid::Uuid, uuid::Uuid, Option<uuid::Uuid>),
        account: &Account,
        path: &Path,
        target: &dyn DelegationTarget,
        expected: Option<&str>,
    ) -> io::Result<Self> {
        let (project, chat, worktree) = destination;
        target.check_workspace(chat, path)?;
        target.check_conversation(expected)?;
        Ok(Self {
            data: data.to_owned(),
            project,
            chat,
            account: account.id.clone(),
            worktree,
            checkout: crate::live::CheckoutIdentity::capture(path)?,
            thread: target.conversation().to_owned(),
            branch: None,
        })
    }

    pub(crate) fn verify(&self) -> io::Result<()> {
        let state = crate::project_sessions::ProjectSessions::load(&self.data)?;
        let binding = state
            .projects
            .get(&self.project)
            .and_then(|session| session.chats().get(&self.chat))
            .filter(|chat| {
                chat.enabled && chat.worktree == self.worktree && chat.account == self.account
            })
            .ok_or_else(|| {
                io::Error::other("The destination chat or its worktree changed. List agents again.")
            })?;
        if binding
            .thread
            .as_ref()
            .is_some_and(|thread| thread != &self.thread)
        {
            return Err(io::Error::other(
                "The destination conversation changed. List agents again.",
            ));
        }
        let project = crate::projects::list_in(&self.data)?
            .into_iter()
            .find(|project| project.id == self.project)
            .ok_or_else(|| io::Error::other("The destination project is unavailable."))?;
        let path = project_directory(&project, &self.data, self.worktree)?;
        if self.checkout != crate::live::CheckoutIdentity::capture(&path)? {
            return Err(io::Error::other(
                "The destination checkout changed. List agents again.",
            ));
        }
        if let Some(expected) = &self.branch
            && checked_head(&path)? != *expected
        {
            return Err(io::Error::other("The destination branch changed."));
        }
        Ok(())
    }
}

pub(crate) fn checked_head(path: &Path) -> io::Result<String> {
    let repo = crate::git::Repository::discover(path)?;
    let head = std::fs::read_to_string(repo.git_dir.join("HEAD"))?;
    let head = head.trim_end_matches(['\r', '\n']);
    if head.starts_with("ref: refs/heads/")
        || (matches!(head.len(), 40 | 64) && head.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        Ok(head.to_owned())
    } else {
        Err(io::Error::other("The destination HEAD is unavailable."))
    }
}

pub(crate) fn project_directory(
    project: &crate::projects::Project,
    data: &Path,
    worktree: Option<uuid::Uuid>,
) -> io::Result<std::path::PathBuf> {
    match worktree {
        Some(id) => project_checkout(project, data, id),
        None if project.folder_backed => project.folder_directory(),
        None => Err(io::Error::other("Open the destination project chat first.")),
    }
}

pub(crate) fn project_checkout(
    project: &crate::projects::Project,
    data: &std::path::Path,
    worktree: uuid::Uuid,
) -> io::Result<std::path::PathBuf> {
    let entry = project.managed_checkout(data, worktree)?;
    if entry.phase != crate::projects::CheckoutPhase::Ready {
        return Err(io::Error::other("The destination worktree is unavailable."));
    }
    project.resolve_checkout(&entry.path)
}

#[cfg(all(test, feature = "whatsapp"))]
#[test]
fn branch_identity_tracks_reference_changes_in_the_same_checkout() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    crate::git::run(repo.path(), &["init", "-q", "-b", "original"])?;
    let before = checked_head(repo.path())?;
    crate::git::run(
        repo.path(),
        &["symbolic-ref", "HEAD", "refs/heads/different"],
    )?;
    let after = checked_head(repo.path())?;
    assert_eq!(before, "ref: refs/heads/original");
    assert_eq!(after, "ref: refs/heads/different");
    Ok(())
}

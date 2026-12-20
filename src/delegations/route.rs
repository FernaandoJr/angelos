use std::io;

#[derive(Clone)]
pub(crate) struct ProjectRoute {
    pub(crate) data: std::path::PathBuf,
    pub(crate) project: uuid::Uuid,
    pub(crate) chat: uuid::Uuid,
    pub(crate) account: crate::accounts::AccountId,
    pub(crate) worktree: uuid::Uuid,
    pub(crate) checkout: crate::live::CheckoutIdentity,
    pub(crate) thread: String,
}

impl ProjectRoute {
    pub(super) fn verify(&self) -> io::Result<()> {
        let state = crate::project_sessions::ProjectSessions::load(&self.data)?;
        let binding = state
            .projects
            .get(&self.project)
            .and_then(|session| session.chats().get(&self.chat))
            .filter(|chat| {
                chat.enabled && chat.worktree == Some(self.worktree) && chat.account == self.account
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
        let project = crate::projects::list()?
            .into_iter()
            .find(|project| project.id == self.project)
            .ok_or_else(|| io::Error::other("The destination project is unavailable."))?;
        let path = project_checkout(&project, &self.data, self.worktree)?;
        if self.checkout != crate::live::CheckoutIdentity::capture(&path)? {
            return Err(io::Error::other(
                "The destination checkout changed. List agents again.",
            ));
        }
        Ok(())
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

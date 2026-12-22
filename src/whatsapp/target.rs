use std::{
    io,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    accounts::AccountId,
    delegations::{
        DelegationControl, ProjectRoute, capture_project_target, checked_head, project_checkout,
    },
    provider::{DelegationTarget, ProviderId},
};

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct Selection {
    pub(crate) project: Uuid,
    pub(crate) chat: Uuid,
    pub(crate) account: AccountId,
    pub(crate) worktree: Uuid,
    pub(crate) thread: String,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Binding {
    pub(super) selection: Selection,
    branch: String,
}

impl Binding {
    pub(super) fn branch_label(&self) -> &str {
        self.branch
            .strip_prefix("ref: refs/heads/")
            .unwrap_or(&self.branch)
    }

    pub(super) fn new(data: &Path, selection: Selection) -> io::Result<Self> {
        let (_, route) = capture(data, &selection, None)?;
        let branch = route
            .branch
            .ok_or_else(|| io::Error::other("missing checked branch"))?;
        Ok(Self { selection, branch })
    }

    pub(super) fn send(
        &self,
        data: &Path,
        prompt: &str,
        revoked: Arc<AtomicBool>,
    ) -> io::Result<Vec<String>> {
        let (target, route) = capture(data, &self.selection, Some(&self.branch))?;
        let control = DelegationControl::revocable(route, revoked);
        target.send("WhatsApp", prompt, Some(&control))
    }

    pub(super) fn verify(&self, data: &Path) -> io::Result<()> {
        let (_, route) = capture(data, &self.selection, Some(&self.branch))?;
        route.verify()
    }
}

fn capture(
    data: &Path,
    selection: &Selection,
    expected_branch: Option<&str>,
) -> io::Result<(Box<dyn DelegationTarget>, ProjectRoute)> {
    let state = crate::project_sessions::ProjectSessions::load(data)?;
    let Selection {
        project,
        chat,
        account,
        worktree,
        thread,
    } = selection;
    state
        .projects
        .get(project)
        .and_then(|session| session.chats().get(chat))
        .filter(|binding| {
            binding.enabled
                && &binding.account == account
                && binding.worktree == Some(*worktree)
                && binding.thread.as_ref() == Some(thread)
        })
        .ok_or_else(|| io::Error::other("the bound conversation changed"))?;
    let account = crate::accounts::read_accounts(&data.join("accounts"))?
        .into_iter()
        .find(|candidate| &candidate.id == account && candidate.provider == ProviderId::CODEX)
        .ok_or_else(|| io::Error::other("the bound Codex profile is unavailable"))?;
    let entry = crate::projects::list_in(data)?
        .into_iter()
        .find(|entry| &entry.id == project)
        .ok_or_else(|| io::Error::other("the bound project is unavailable"))?;
    let path = project_checkout(&entry, data, *worktree)?;
    let branch = checked_head(&path)?;
    if expected_branch.is_some_and(|expected| expected != branch) {
        return Err(io::Error::other("the bound branch changed"));
    }
    let destination = capture_project_target(&account, *chat)?;
    let mut route = ProjectRoute::checked(
        data,
        (*project, *chat, Some(*worktree)),
        &account,
        &path,
        destination.as_ref(),
        Some(thread),
    )?;
    route.branch = Some(branch);
    Ok((destination, route))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn binding_refuses_another_live_thread_branch_or_profile_on_the_same_chat() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let data = fixture.path();
        let home = data.join("accounts/codex-fixture");
        let root = data.join("repo");
        std::fs::create_dir_all(&home)?;
        std::fs::create_dir(&root)?;
        crate::git::run(&root, &["init", "-q", "-b", "topic"])?;
        let repo = crate::git::Repository::discover(&root)?;
        let selection = Selection {
            project: Uuid::new_v4(),
            chat: Uuid::new_v4(),
            worktree: Uuid::new_v4(),
            account: "codex-fixture".into(),
            thread: "expected-thread".into(),
        };
        let project_state = data.join("worktrees").join(selection.project.to_string());
        std::fs::create_dir_all(&project_state)?;
        crate::accounts::write_json_atomic(
            &home.join("account.json"),
            &json!({"name":"Fixture", "home":home, "provider":"codex"}),
        )?;
        crate::accounts::write_json_atomic(
            &data.join("projects.json"),
            &json!({"version":1,"projects":[{
                "id":selection.project, "name":"Fixture", "primary_checkout":repo.root, "common_dir":repo.common_dir
            }]}),
        )?;
        crate::accounts::write_json_atomic(
            &project_state.join(format!("{}.json", selection.worktree)),
            &json!({
                "id":selection.worktree, "path":repo.root, "branch":"refs/heads/topic", "phase":"ready"
            }),
        )?;
        let save_chat = |account: &str| {
            crate::accounts::write_json_atomic(
                &data.join("project-sessions.json"),
                &json!({"projects":{
                    (selection.project.to_string()): {"chats":{ (selection.chat.to_string()):{
                        "account":account, "enabled":true, "thread":selection.thread,"worktree":selection.worktree
                    }},"tabs":[]}
                }}),
            )
        };
        save_chat(&selection.account)?;
        let registration = home.join(format!("angelos-live-{}.json", selection.chat));
        crate::accounts::write_json_atomic(
            &registration,
            &json!({
                "address":"ws://127.0.0.1:1", "token_file":home.join("token"), "workspace_session":selection.chat,
                "checkout":{"root":repo.root,"git_dir":repo.git_dir}
            }),
        )?;
        let active = home.join("active-thread");
        std::fs::write(&active, &selection.thread)?;
        let binding = Binding::new(data, selection.clone())?;
        binding.verify(data)?;

        std::fs::write(&active, "other-thread")?;
        assert!(binding.verify(data).is_err());
        std::fs::write(&active, &selection.thread)?;
        crate::git::run(&root, &["symbolic-ref", "HEAD", "refs/heads/other"])?;
        assert!(binding.verify(data).is_err());
        crate::git::run(&root, &["symbolic-ref", "HEAD", "refs/heads/topic"])?;
        save_chat("another-account")?;
        assert!(binding.verify(data).is_err());
        save_chat(&selection.account)?;
        std::fs::remove_file(registration)?;
        assert!(binding.verify(data).is_err());
        Ok(())
    }
}

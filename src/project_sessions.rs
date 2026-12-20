//! Persistent project navigation and chat bindings.
//!
//! Provider credentials and live processes belong to their existing stores.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::accounts::AccountId;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct ProjectSessions {
    pub selected_project: Option<Uuid>,
    pub projects: BTreeMap<Uuid, ProjectSession>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct ProjectSession {
    pub chats: BTreeMap<Uuid, ProjectChat>,
    pub tabs: Vec<ProjectTab>,
    pub active_tab: Option<Uuid>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ProjectChat {
    pub account: AccountId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_account: Option<AccountId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rotation_disabled: bool,
    pub enabled: bool,
    pub worktree: Option<Uuid>,
    pub thread: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ProjectTab {
    pub id: Uuid,
    pub content: ProjectTabContent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ProjectTabContent {
    Chat {
        chat: Uuid,
    },
    Terminal {
        worktree: Option<Uuid>,
        #[serde(default)]
        checkout: Option<PathBuf>,
    },
}

impl ProjectSessions {
    pub fn load(data: &Path) -> io::Result<Self> {
        match fs::read(data.join("project-sessions.json")) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, data: &Path) -> io::Result<()> {
        crate::accounts::write_atomic(
            &data.join("project-sessions.json"),
            &serde_json::to_vec(self)?,
        )
    }
}

impl ProjectSession {
    pub fn account_fully_enabled(&self, account: &AccountId) -> bool {
        let mut chats = self.chats.values().filter(|chat| &chat.account == account);
        chats.next().is_some_and(|chat| chat.enabled) && chats.all(|chat| chat.enabled)
    }

    pub fn enable_account(&mut self, account: AccountId) -> Uuid {
        let mut first = None;
        for (&id, chat) in &mut self.chats {
            if chat.account == account {
                chat.enabled = true;
                first.get_or_insert(id);
            }
        }
        if let Some(id) = first {
            return id;
        }
        self.new_chat(account, None)
    }

    pub fn new_chat(&mut self, account: AccountId, worktree: Option<Uuid>) -> Uuid {
        let id = Uuid::new_v4();
        self.chats.insert(
            id,
            ProjectChat {
                account,
                fallback_account: None,
                rotation_disabled: false,
                enabled: true,
                worktree,
                thread: None,
            },
        );
        id
    }

    pub fn disable_chat(&mut self, id: Uuid) {
        if let Some(chat) = self.chats.get_mut(&id) {
            chat.enabled = false;
            self.tabs
                .retain(|tab| tab.content != ProjectTabContent::Chat { chat: id });
            self.reconcile_active_tab();
        }
    }

    pub fn remove_chat(&mut self, id: Uuid) {
        self.disable_chat(id);
        self.chats.remove(&id);
    }

    pub fn open_chat(&mut self, id: Uuid) -> Option<Uuid> {
        if !self.chats.get(&id)?.enabled {
            return None;
        }
        let content = ProjectTabContent::Chat { chat: id };
        if let Some(tab) = self.tabs.iter().find(|tab| tab.content == content) {
            self.active_tab = Some(tab.id);
            return Some(tab.id);
        }
        Some(self.open_tab(content))
    }

    pub fn record_terminal(&mut self, id: Uuid, worktree: Option<Uuid>, checkout: Option<PathBuf>) {
        self.tabs.push(ProjectTab {
            id,
            content: ProjectTabContent::Terminal { worktree, checkout },
        });
    }

    fn open_tab(&mut self, content: ProjectTabContent) -> Uuid {
        let id = Uuid::new_v4();
        self.tabs.push(ProjectTab { id, content });
        self.active_tab = Some(id);
        id
    }

    pub fn close_tab(&mut self, id: Uuid) {
        self.tabs.retain(|tab| tab.id != id);
        self.reconcile_active_tab();
    }

    fn reconcile_active_tab(&mut self) {
        if !self.tabs.iter().any(|tab| Some(tab.id) == self.active_tab) {
            self.active_tab = self.tabs.last().map(|tab| tab.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiding_and_removing_a_chat_preserves_its_sibling() {
        let mut session = ProjectSession::default();
        let account: AccountId = "codex".into();
        let first = session.new_chat(account.clone(), None);
        let sibling = session.new_chat(account.clone(), Some(first));
        let sibling_tab = session.open_chat(sibling);
        session.open_chat(first);

        session.disable_chat(first);
        assert!(!session.account_fully_enabled(&account));
        assert_eq!(session.active_tab, sibling_tab);
        session.enable_account(account.clone());
        assert!(session.account_fully_enabled(&account));

        session.remove_chat(first);
        assert!(!session.chats.contains_key(&first));
        assert_eq!(session.chats[&sibling].worktree, Some(first));
        assert_eq!(session.active_tab, sibling_tab);
    }

    #[test]
    fn the_same_account_keeps_independent_conversations_and_tabs_in_each_project() -> io::Result<()>
    {
        let data = tempfile::tempdir()?;
        let backend = Uuid::new_v4();
        let frontend = Uuid::new_v4();
        let mut state = ProjectSessions::load(data.path())?;
        let mut chat_ids = Vec::new();
        for (project, thread, terminal_count) in
            [(backend, "backend", 9), (frontend, "frontend", 1)]
        {
            let project = state.projects.entry(project).or_default();
            let chat = project.enable_account("codex".into());
            chat_ids.push(chat);
            let worktree = Uuid::new_v4();
            let binding = project.chats.get_mut(&chat).unwrap();
            binding.thread = Some(thread.into());
            binding.worktree = Some(worktree);
            for _ in 0..terminal_count {
                project.record_terminal(Uuid::new_v4(), Some(worktree), None);
            }
            assert_eq!(project.open_chat(chat), project.open_chat(chat));
        }
        state.selected_project = Some(frontend);
        state.save(data.path())?;
        let restored = ProjectSessions::load(data.path())?;
        assert_eq!(restored.selected_project, Some(frontend));
        assert_ne!(chat_ids[0], chat_ids[1]);
        for (index, (id, count, thread)) in [(backend, 10, "backend"), (frontend, 2, "frontend")]
            .into_iter()
            .enumerate()
        {
            let project = &restored.projects[&id];
            let chat = chat_ids[index];
            assert_eq!(project.tabs.len(), count);
            assert_eq!(project.chats[&chat].thread.as_deref(), Some(thread));
            assert_eq!(project.active_tab, project.tabs.last().map(|tab| tab.id));
        }
        Ok(())
    }

    #[test]
    fn terminal_descriptors_keep_their_order_and_checkout_after_restart() -> io::Result<()> {
        let data = tempfile::tempdir()?;
        let mut state = ProjectSessions::default();
        let project = Uuid::new_v4();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let checkout = data.path().join("feature checkout");
        let session = state.projects.entry(project).or_default();
        session.record_terminal(first, None, Some(checkout.clone()));
        session.record_terminal(second, None, None);
        session.active_tab = Some(first);
        state.save(data.path())?;

        let restored = ProjectSessions::load(data.path())?;
        let session = &restored.projects[&project];
        assert_eq!(session.active_tab, Some(first));
        assert_eq!(
            session.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>(),
            [first, second]
        );
        assert_eq!(
            session.tabs[0].content,
            ProjectTabContent::Terminal {
                worktree: None,
                checkout: Some(checkout),
            }
        );
        Ok(())
    }

    #[test]
    fn new_chat_can_share_a_worktree_without_replacing_an_existing_conversation() {
        let worktree = Uuid::new_v4();
        let mut session = ProjectSession::default();
        let first = session.new_chat("account".into(), Some(worktree));
        session.chats.get_mut(&first).unwrap().thread = Some("original".into());
        let second = session.new_chat("account".into(), Some(worktree));
        assert_ne!(first, second);
        assert_eq!(session.chats[&second].worktree, Some(worktree));
        assert_eq!(session.chats[&second].thread, None);
        session.disable_chat(first);
        session.disable_chat(second);
        session.enable_account("account".into());
        assert!(session.chats[&first].enabled && session.chats[&second].enabled);
        assert_eq!(session.chats[&first].thread.as_deref(), Some("original"));
    }

    #[test]
    fn disabling_and_reenabling_an_account_preserves_the_chat_and_checkout() {
        let mut project = ProjectSession::default();
        let chat = project.enable_account("codex".into());
        project.chats.get_mut(&chat).unwrap().thread = Some("saved".into());
        let terminal = Uuid::new_v4();
        project.record_terminal(terminal, None, Some("checkout".into()));
        project.open_chat(chat).unwrap();
        project.disable_chat(chat);
        assert!(project.open_chat(chat).is_none());
        assert_eq!(project.active_tab, Some(terminal));
        assert_eq!(project.enable_account("codex".into()), chat);
        assert_eq!(project.chats[&chat].thread.as_deref(), Some("saved"));
        project.close_tab(terminal);
        assert_eq!(project.active_tab, None);
    }
}

//! Persistent project navigation and chat bindings.
//!
//! Provider credentials and live processes belong to their existing stores.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::accounts::AccountId;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct ProjectSessions {
    pub selected_project: Option<Uuid>,
    pub projects: BTreeMap<Uuid, ProjectSession>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub standalone: Vec<StandaloneTerminal>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct ProjectSession {
    chats: Arc<BTreeMap<Uuid, ProjectChat>>,
    pub tabs: Vec<ProjectTab>,
    pub active_tab: Option<Uuid>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ProjectChat {
    pub account: AccountId,
    pub enabled: bool,
    pub worktree: Option<Uuid>,
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_instance: Option<Uuid>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ProjectTab {
    pub id: Uuid,
    pub content: ProjectTabContent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split: Option<ProjectSplit>,
    #[serde(default)]
    pub terminal_hosted: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct StandaloneTerminal {
    pub id: Uuid,
    pub directory: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split: Option<ProjectSplit>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SplitDirection {
    Right,
    Down,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ProjectSplit {
    pub id: Uuid,
    pub directory: PathBuf,
    pub direction: SplitDirection,
    pub ratio: f32,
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
        crate::accounts::write_json_atomic(&data.join("project-sessions.json"), self)
    }
}

impl ProjectSession {
    pub(crate) fn chats(&self) -> &BTreeMap<Uuid, ProjectChat> {
        &self.chats
    }

    pub(crate) fn chats_mut(&mut self) -> &mut BTreeMap<Uuid, ProjectChat> {
        Arc::make_mut(&mut self.chats)
    }

    pub(crate) fn chat_mut(&mut self, id: &Uuid) -> Option<&mut ProjectChat> {
        self.chats_mut().get_mut(id)
    }

    pub fn account_fully_enabled(&self, account: &AccountId) -> bool {
        let mut chats = self.chats.values().filter(|chat| &chat.account == account);
        chats.next().is_some_and(|chat| chat.enabled) && chats.all(|chat| chat.enabled)
    }

    pub fn enable_account(&mut self, account: AccountId) -> Uuid {
        let mut first = None;
        for (&id, chat) in self.chats_mut() {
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
        self.chats_mut().insert(
            id,
            ProjectChat {
                account,
                enabled: true,
                worktree,
                thread: None,
                host_instance: None,
            },
        );
        id
    }

    pub fn disable_chat(&mut self, id: Uuid) {
        if let Some(chat) = self.chat_mut(&id) {
            chat.enabled = false;
            self.close_chat_tab(id);
        }
    }

    pub(crate) fn close_chat_tab(&mut self, id: Uuid) {
        self.tabs
            .retain(|tab| tab.content != ProjectTabContent::Chat { chat: id });
        self.reconcile_active_tab();
    }

    pub fn remove_chat(&mut self, id: Uuid) {
        self.disable_chat(id);
        self.chats_mut().remove(&id);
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
            split: None,
            terminal_hosted: true,
        });
    }

    fn open_tab(&mut self, content: ProjectTabContent) -> Uuid {
        let id = Uuid::new_v4();
        self.tabs.push(ProjectTab {
            id,
            content,
            split: None,
            terminal_hosted: false,
        });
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
    fn staged_navigation_retains_chat_bindings_after_live_edits() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let project = Uuid::new_v4();
        let mut live = ProjectSessions::default();
        let state = live.projects.entry(project).or_default();
        let chat = state.new_chat("codex".into(), None);
        let tab = state.open_chat(chat);
        state.chat_mut(&chat).unwrap().thread = Some("original".into());
        let staged = live.clone();

        live.projects
            .get_mut(&project)
            .unwrap()
            .chat_mut(&chat)
            .unwrap()
            .thread = Some("new".into());
        staged.save(fixture.path())?;
        let restored = ProjectSessions::load(fixture.path())?;
        let row = &restored.projects[&project];
        assert_eq!(row.active_tab, tab);
        assert_eq!(row.chats()[&chat].thread.as_deref(), Some("original"));
        Ok(())
    }

    #[test]
    #[ignore = "timing comparison of staging navigation with saved chat bindings"]
    fn benchmark_navigation_snapshot_clone() {
        use std::{hint::black_box, time::Instant};

        for count in [250, 2_000] {
            let mut sessions = ProjectSessions::default();
            let project = sessions.projects.entry(Uuid::new_v4()).or_default();
            for _ in 0..count {
                let chat = project.new_chat("codex".into(), Some(Uuid::new_v4()));
                project.chat_mut(&chat).unwrap().thread = Some(Uuid::new_v4().to_string());
            }
            for _ in 0..3 {
                let start = Instant::now();
                for _ in 0..1_000 {
                    let mut snapshot = sessions.clone();
                    for project in snapshot.projects.values_mut() {
                        // Copy each chat map as the old snapshot implementation did.
                        black_box(project.chats_mut());
                    }
                    black_box(snapshot);
                }
                let deep = start.elapsed();
                let start = Instant::now();
                for _ in 0..1_000 {
                    black_box(sessions.clone());
                }
                println!(
                    "{count} chat bindings, 1,000 snapshots: {deep:?} -> {:?}",
                    start.elapsed()
                );
            }
        }
    }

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
            let binding = project.chat_mut(&chat).unwrap();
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
        let split_id = Uuid::new_v4();
        session.tabs[0].split = Some(ProjectSplit {
            id: split_id,
            directory: checkout.clone(),
            direction: SplitDirection::Down,
            ratio: 0.65,
        });
        session.active_tab = Some(first);
        let standalone = Uuid::new_v4();
        state.standalone.push(StandaloneTerminal {
            id: standalone,
            directory: checkout.clone(),
            split: None,
        });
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
        let split = session.tabs[0].split.as_ref().expect("persisted split");
        assert_eq!(split.id, split_id);
        assert_eq!(split.direction, SplitDirection::Down);
        assert_eq!(split.ratio, 0.65);
        assert_eq!(split.directory, data.path().join("feature checkout"));
        assert!(session.tabs[1].split.is_none());
        assert!(session.tabs[0].terminal_hosted);
        assert_eq!(restored.standalone[0].id, standalone);
        assert_eq!(restored.standalone[0].directory, split.directory);
        Ok(())
    }

    #[test]
    fn project_terminal_records_without_a_host_flag_decode_as_legacy() -> io::Result<()> {
        let id = Uuid::new_v4();
        let legacy = serde_json::json!({
            "id": id,
            "content": { "kind": "terminal", "worktree": null, "checkout": "workspace" },
        });
        let mut record: ProjectTab = serde_json::from_value(legacy)?;
        assert!(!record.terminal_hosted);
        assert_eq!(record.id, id);
        record.terminal_hosted = true;
        let persisted = serde_json::to_vec(&record)?;
        let restored: ProjectTab = serde_json::from_slice(&persisted)?;
        assert!(restored.terminal_hosted);
        assert_eq!(restored.id, id);
        assert_eq!(restored.content, record.content);
        Ok(())
    }

    #[test]
    fn new_chat_can_share_a_worktree_without_replacing_an_existing_conversation() {
        let worktree = Uuid::new_v4();
        let mut session = ProjectSession::default();
        let first = session.new_chat("account".into(), Some(worktree));
        session.chat_mut(&first).unwrap().thread = Some("original".into());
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
        project.chat_mut(&chat).unwrap().thread = Some("saved".into());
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

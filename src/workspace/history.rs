use std::{
    collections::{HashMap, HashSet},
    mem,
    path::PathBuf,
};

use super::Workspace;
use crate::{
    accounts::{Account, AccountId},
    i18n::{UiError, fold_search},
    live::ConversationHistory,
    provider::{self, Capability, ProviderId},
};
use gpui_kit::{AppContext, Context, Window};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct HistoryState {
    loading: bool,
    rows: Vec<(HistoryProfile, HistoryResult)>,
    readers: HashMap<AccountId, ProfileReader>,
}

#[derive(Clone, PartialEq, Eq)]
struct HistoryProfile {
    id: AccountId,
    home: PathBuf,
    provider: ProviderId,
}

impl From<&Account> for HistoryProfile {
    fn from(account: &Account) -> Self {
        Self {
            id: account.id.clone(),
            home: account.home.clone(),
            provider: account.provider.clone(),
        }
    }
}

impl HistoryProfile {
    fn matches(&self, account: &Account) -> bool {
        self.home == account.home && self.provider == account.provider
    }
}

struct ProfileReader {
    profile: HistoryProfile,
    reader: Box<dyn ConversationHistory>,
}

pub(crate) struct HistoryEntry {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) search: String,
}

type HistoryResult = Result<Vec<HistoryEntry>, UiError>;
pub(crate) type HistoryBindings<'a> = HashMap<(&'a str, &'a str), Option<(Uuid, Uuid)>>;

impl HistoryState {
    pub(super) fn remove(&mut self, id: &AccountId) {
        self.rows.retain(|(profile, _)| &profile.id != id);
        self.readers.remove(id);
    }
}

impl Workspace {
    pub(crate) fn history_loading(&self) -> bool {
        self.history.loading
    }

    pub(crate) fn history_rows(&self) -> impl Iterator<Item = (&Account, &HistoryResult)> {
        self.history.rows.iter().filter_map(|(profile, rows)| {
            self.agent(&profile.id)
                .filter(|account| profile.matches(account))
                .map(|account| (account, rows))
        })
    }

    pub(crate) fn load_history(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.history.loading {
            return;
        }
        self.history.loading = true;
        let profiles: Vec<_> = self.accounts.iter().map(HistoryProfile::from).collect();
        let readers = mem::take(&mut self.history.readers);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let mut history = cx
                .background_spawn(async move {
                    let mut old_readers = readers;
                    let mut loaded = HistoryState::default();
                    for profile in profiles {
                        let reader = old_readers
                            .remove(&profile.id)
                            .filter(|cached| cached.profile == profile)
                            .map(|cached| Ok(cached.reader))
                            .unwrap_or_else(|| {
                                provider::registry()
                                    .require(&profile.provider, Capability::ListConversations)?
                                    .open_history(&profile.home)
                            });
                        let rows = reader.and_then(|mut reader| {
                            let rows = reader.read(None);
                            loaded.readers.insert(
                                profile.id.clone(),
                                ProfileReader {
                                    profile: profile.clone(),
                                    reader,
                                },
                            );
                            rows
                        });
                        let rows = rows
                            .map(|rows| {
                                rows.into_iter()
                                    .map(|entry| HistoryEntry {
                                        search: fold_search(&format!(
                                            "{} {}",
                                            entry.title, entry.id
                                        )),
                                        id: entry.id,
                                        title: entry.title,
                                    })
                                    .collect()
                            })
                            .map_err(UiError::from);
                        loaded.rows.push((profile, rows));
                    }
                    loaded
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                let is_current = |profile: &HistoryProfile| {
                    this.agent(&profile.id)
                        .is_some_and(|account| profile.matches(account))
                };
                history.rows.retain(|(profile, _)| is_current(profile));
                history
                    .readers
                    .retain(|_, cached| is_current(&cached.profile));
                this.history = history;
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn history_bindings(&self) -> HistoryBindings<'_> {
        let mut index = HistoryBindings::new();
        let Some(sessions) = self.project_sessions.as_ref() else {
            return index;
        };
        let visible: HashSet<_> = self.projects.iter().map(|project| project.id).collect();
        for (project, session) in sessions
            .projects
            .iter()
            .filter(|(id, _)| visible.contains(*id))
        {
            for (chat, binding) in session.chats() {
                if let Some(thread) = binding.thread.as_deref().filter(|_| binding.enabled) {
                    index
                        .entry((binding.account.as_str(), thread))
                        .and_modify(|match_| *match_ = None)
                        .or_insert(Some((*project, *chat)));
                }
            }
        }
        index
    }

    pub(crate) fn open_history(
        &mut self,
        id: AccountId,
        thread: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self
            .history_bindings()
            .get(&(id.as_str(), thread.as_str()))
            .copied()
            .flatten();
        if let Some((project, chat)) = target {
            self.open_project_chat(project, chat, window, cx);
        }
    }
}

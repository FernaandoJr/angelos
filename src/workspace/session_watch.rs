use super::*;

impl Workspace {
    pub(super) fn watch_turn_status(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                if this
                    .update_in(cx, |this, window, cx| {
                        let mut changed = false;
                        let mut quota_failures = std::collections::HashMap::new();
                        for (chat, state) in &mut this.project_agents {
                            if let AgentState::Ready {
                                live, turn_status, ..
                            } = state
                            {
                                let latest = live.turn_status();
                                changed |= *turn_status != latest;
                                *turn_status = latest;
                                if !this.archive_busy
                                    && latest != live::TurnStatus::Working
                                    && let Some(failure) = live.take_quota_failure()
                                {
                                    quota_failures.insert(*chat, failure);
                                }
                            }
                        }
                        if !quota_failures.is_empty() {
                            for (project, chat, _) in this.rotation_chats(None) {
                                if let Some(failure) = quota_failures.remove(&chat) {
                                    this.switch_project_chat_account(
                                        project, chat, failure, window, cx,
                                    );
                                }
                            }
                        }
                        if changed {
                            this.evaluate_cached_rotation(window, cx);
                        }
                        if changed {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
    }

    pub(super) fn watch_conversation_titles(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let mut cached = std::collections::HashMap::new();
            loop {
                let Ok(sources) = this.update_in(cx, |this, _, _| {
                    let agents = &this.project_agents;
                    this.project_sessions
                        .iter()
                        .flat_map(|state| &state.projects)
                        .flat_map(|(project, session)| {
                            session.chats().keys().filter_map(move |chat| {
                                let AgentState::Ready { terminal, live, .. } = agents.get(chat)?
                                else {
                                    return None;
                                };
                                Some((
                                    *project,
                                    *chat,
                                    terminal.entity_id(),
                                    live.conversation_title_source(),
                                    live.conversation_identity(),
                                ))
                            })
                        })
                        .collect::<Vec<_>>()
                }) else {
                    break;
                };
                let (next, observations) = cx
                    .background_spawn(async move {
                        let mut next = std::collections::HashMap::new();
                        let mut observations = Vec::with_capacity(sources.len());
                        let mut indexes = live::ConversationTitleIndexes::default();
                        for (project, chat, entity, title_source, identity) in sources {
                            let mut title: live::ConversationTitle =
                                cached.remove(&entity).unwrap_or_default();
                            if let Some(source) = title_source {
                                let _ = source.refresh(&mut title, &mut indexes);
                            }
                            let thread = identity.and_then(|source| source.read().ok().flatten());
                            observations.push((project, chat, entity, title.title.clone(), thread));
                            next.insert(entity, title);
                        }
                        (next, observations)
                    })
                    .await;
                cached = next;
                let _ = this.update_in(cx, |this, _, cx| {
                    let mut changes = Vec::new();
                    for (project, chat, entity, title, thread) in observations {
                        if let Some(AgentState::Ready {
                            terminal,
                            conversation_title,
                            ..
                        }) = this.project_agents.get_mut(&chat)
                            && terminal.entity_id() == entity
                        {
                            if *conversation_title != title {
                                *conversation_title = title;
                                cx.notify();
                            }
                            if let Some(thread) = thread
                                && this
                                    .project_sessions
                                    .as_ref()
                                    .and_then(|state| state.projects.get(&project))
                                    .and_then(|session| session.chats().get(&chat))
                                    .is_some_and(|binding| binding.thread.as_ref() != Some(&thread))
                            {
                                changes.push((project, chat, thread));
                            }
                        }
                    }
                    if !changes.is_empty() {
                        this.edit_project_sessions(|state| {
                            for (project, chat, thread) in changes {
                                if let Some(binding) = state
                                    .projects
                                    .get_mut(&project)
                                    .and_then(|session| session.chat_mut(&chat))
                                {
                                    binding.thread = Some(thread);
                                }
                            }
                        });
                        cx.notify();
                    }
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(3))
                    .await;
            }
        })
    }
}

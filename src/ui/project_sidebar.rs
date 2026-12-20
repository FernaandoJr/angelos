use super::*;

impl Workspace {
    pub(super) fn sidebar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let query = self.search.read(cx).value().trim().to_lowercase();
        let workspace = cx.weak_entity();
        let matching_accounts: std::collections::HashSet<_> = if query.is_empty() {
            Default::default()
        } else {
            self.accounts
                .iter()
                .filter(|account| account.name.to_lowercase().contains(&query))
                .map(|account| &account.id)
                .collect()
        };
        let add_project = icon_control(
            "add-project",
            LucideIcon::Plus,
            crate::i18n::message!(language, "addProject"),
        )
        .tooltip(crate::i18n::message!(language, "addProject"))
        .dropdown_menu_with_anchor(Anchor::TopLeft, move |popup, _, cx| {
            let add_target = workspace.clone();
            let clone_target = workspace.clone();
            let popup = popup
                .item(
                    PopupMenuItem::new(crate::i18n::message!(language, "addLocalRepository"))
                        .on_click(move |_, window, cx| {
                            let _ =
                                add_target.update(cx, |this, cx| this.register_project(window, cx));
                        }),
                )
                .item(
                    PopupMenuItem::new(crate::i18n::message!(language, "cloneByUrl")).on_click(
                        move |_, _, cx| {
                            let _ = clone_target.update(cx, |this, cx| {
                                this.clone_open = true;
                                this.error = None;
                                cx.notify();
                            });
                        },
                    ),
                );
            let Some(owner) = workspace.upgrade() else {
                return popup;
            };
            owner
                .read(cx)
                .projects
                .iter()
                .fold(popup, |popup, project| {
                    let workspace = workspace.clone();
                    let project = project.clone();
                    popup.item(
                        PopupMenuItem::new(crate::i18n::message!(
                            language,
                            "newWorkspaceForProject",
                            project = project.name.as_str(),
                        ))
                        .on_click(move |_, window, cx| {
                            let _ = workspace.update(cx, |this, cx| {
                                this.begin_project_worktree(project.clone(), window, cx)
                            });
                        }),
                    )
                })
        });
        div()
            .w(crate::theme::ui_rem(
                self.layout.sidebar_width.unwrap_or(248.),
            ))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(colors(cx).chrome))
            .border_r_1()
            .border_color(rgb(colors(cx).border))
            .child(
                div().p(spacing::SIDEBAR_INSET).child(
                    Input::new(&self.search)
                        .aria_label(crate::i18n::message!(language, "searchAgents")),
                ),
            )
            .child(
                div()
                    .id("agent-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(spacing::SIDEBAR_INSET)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .p(spacing::SIDEBAR_INSET)
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(colors(cx).muted))
                                    .child(crate::i18n::message!(language, "projects")),
                            )
                            .child(add_project),
                    )
                    .children(
                        self.projects
                            .iter()
                            .filter(|project| {
                                query.is_empty()
                                    || project.name.to_lowercase().contains(&query)
                                    || self
                                        .project_sessions
                                        .as_ref()
                                        .and_then(|state| state.projects.get(&project.id))
                                        .is_some_and(|session| {
                                            session.chats().keys().any(|chat| {
                                                self.project_chat_account(project.id, *chat)
                                                    .is_some_and(|account| {
                                                        matching_accounts.contains(&account.id)
                                                    })
                                            })
                                        })
                            })
                            .map(|project| self.project_sidebar_row(project, window, cx)),
                    ),
            )
    }

    fn project_sidebar_row(
        &self,
        project: &crate::projects::Project,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let id = project.id;
        let row_project = project.clone();
        let disclosure_project = project.clone();
        let menu_project = project.clone();
        let target = cx.weak_entity();
        let name = SharedString::from(project.name.clone());
        let expanded = self.expanded_projects.contains(&id);
        let palette = colors(cx);
        let mut font = window.text_style().font();
        font.weight = FontWeight::SEMIBOLD;
        let title_run = TextRun {
            len: name.len(),
            font,
            color: rgb(colors(cx).text).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let card_inset = spacing::SIDEBAR_INSET * 0.5;
        let row_inset = card_inset * 0.5;
        let icon_size = rems(1.5);
        let title_width = (crate::theme::ui_rem(self.layout.sidebar_width.unwrap_or(248.) - 99.)
            - card_inset * 2.
            - row_inset * 2.)
            .to_pixels(window.rem_size())
            - (icon_size - rems(1.)).to_pixels(window.rem_size());
        let truncated = window
            .text_system()
            .shape_line(
                name.clone(),
                rems(0.875).to_pixels(window.rem_size()),
                &[title_run],
                None,
            )
            .width
            > title_width;
        let no_accounts = self.accounts.is_empty();

        div()
            .id(SharedString::from(format!("project-card-{id}")))
            .mb_2()
            .w_full()
            .flex()
            .flex_col()
            .p(card_inset)
            .rounded(rems(0.625))
            .hover(move |style| style.bg(rgb(palette.hover)))
            .when(expanded || self.selected_project == Some(id), |card| {
                card.bg(rgb(palette.hover))
            })
            .child(
                div()
                    .id(SharedString::from(format!("project-{id}")))
                    .flex()
                    .items_center()
                    .gap_1()
                    .aria_label(name.clone())
                    .when(truncated, |row| {
                        row.tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
                    })
                    .cursor_pointer()
                    .p(row_inset)
                    .text_sm()
                    .rounded(rems(0.625))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .items_center()
                            .min_w_0()
                            .gap_1p5()
                            .child(crate::project_identity::badge(project, icon_size, cx))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(project.name.clone()),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let was_expanded = this.expanded_projects.contains(&id);
                        this.select_project(row_project.clone(), window, cx);
                        if was_expanded {
                            this.expanded_projects.remove(&id);
                            cx.notify();
                        }
                    }))
                    .child({
                        let controls = target;
                        let disclosure = disclosure_project;
                        let settings = menu_project.clone();
                        let menu_target = controls.clone();
                        let membership_target = controls.clone();
                        let project_name = menu_project.name;
                        div()
                            .id(SharedString::from(format!("project-actions-{id}")))
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_0p5()
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(
                                icon_control(
                                    format!("project-disclosure-{id}"),
                                    if expanded {
                                        LucideIcon::ChevronDown
                                    } else {
                                        LucideIcon::ChevronRight
                                    },
                                    crate::i18n::translate(
                                        language,
                                        if expanded {
                                            "projectCollapse"
                                        } else {
                                            "projectExpand"
                                        },
                                        None,
                                    ),
                                )
                                .custom(ButtonCustomVariant::new(cx))
                                .xsmall()
                                .on_click(move |_, window, cx| {
                                    let _ = controls.update(cx, |this, cx| {
                                        if !this.expanded_projects.remove(&id) {
                                            this.expanded_projects.insert(id);
                                            this.refresh_project(disclosure.clone(), window, cx);
                                        }
                                        cx.notify();
                                    });
                                }),
                            )
                            .child(
                                icon_control(
                                    format!("project-menu-{id}"),
                                    LucideIcon::Ellipsis,
                                    message!(language, "projectActions"),
                                )
                                .custom(ButtonCustomVariant::new(cx))
                                .xsmall()
                                .dropdown_menu_with_anchor(
                                    Anchor::TopRight,
                                    move |menu, window, cx| {
                                        let preferences = settings.clone();
                                        let identity = settings.clone();
                                        let tools_project = settings.clone();
                                        let open_settings = menu_target.clone();
                                        let open_icon = menu_target.clone();
                                        let tools = menu_target.clone();
                                        let hide = menu_target.clone();
                                        let remove = menu_target.clone();
                                        menu.item(
                                            PopupMenuItem::new(message!(
                                                language,
                                                "projectSettings"
                                            ))
                                            .icon(
                                                Icon::default().path(
                                                    LucideIcon::SlidersHorizontal.asset_path(),
                                                ),
                                            )
                                            .on_click(move |_, window, cx| {
                                                let _ = open_settings.update(cx, |this, cx| {
                                                    this.open_project_settings(
                                                        &preferences,
                                                        false,
                                                        window,
                                                        cx,
                                                    )
                                                });
                                            }),
                                        )
                                        .item(
                                            PopupMenuItem::new(message!(
                                                language,
                                                "projectChangeIcon"
                                            ))
                                            .icon(
                                                Icon::default()
                                                    .path(LucideIcon::Palette.asset_path()),
                                            )
                                            .on_click(move |_, window, cx| {
                                                let _ = open_icon.update(cx, |this, cx| {
                                                    this.open_project_settings(
                                                        &identity, true, window, cx,
                                                    )
                                                });
                                            }),
                                        )
                                        .submenu(
                                            message!(language, "projectWorkspaceTools"),
                                            window,
                                            cx,
                                            move |menu, _, _| {
                                                let create = tools.clone();
                                                let edit = tools.clone();
                                                let import = tools.clone();
                                                let archived = tools.clone();
                                                let batch = tools.clone();
                                                let create_project = tools_project.clone();
                                                let edit_project = tools_project.clone();
                                                let archive_project = tools_project.clone();
                                                let batch_project = tools_project.clone();
                                                menu.item(
                                                    PopupMenuItem::new(message!(
                                                        language,
                                                        "newWorkspaceMenu"
                                                    ))
                                                    .on_click(move |_, window, cx| {
                                                        let _ = create.update(cx, |this, cx| {
                                                            this.begin_project_worktree(
                                                                create_project.clone(),
                                                                window,
                                                                cx,
                                                            )
                                                        });
                                                    }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(message!(
                                                        language,
                                                        "preferencesMenu"
                                                    ))
                                                    .on_click(move |_, window, cx| {
                                                        let _ = edit.update(cx, |this, cx| {
                                                            this.select_project(
                                                                edit_project.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                            this.edit_project_preferences(
                                                                &edit_project,
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                    }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(message!(
                                                        language,
                                                        "importWorktreeMenu"
                                                    ))
                                                    .on_click(move |_, window, cx| {
                                                        let _ = import.update(cx, |this, cx| {
                                                            this.import_project_checkout(
                                                                id, window, cx,
                                                            )
                                                        });
                                                    }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(message!(
                                                        language,
                                                        "archivedAndMissingMenu"
                                                    ))
                                                    .on_click(move |_, window, cx| {
                                                        let _ = archived.update(cx, |this, cx| {
                                                            this.select_project(
                                                                archive_project.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                            this.show_archived = true;
                                                            cx.notify();
                                                        });
                                                    }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(message!(
                                                        language,
                                                        "reviewArchiveSuggestions"
                                                    ))
                                                    .on_click(move |_, window, cx| {
                                                        let _ = batch.update(cx, |this, cx| {
                                                            this.review_archive_batch(
                                                                batch_project.clone(),
                                                                window,
                                                                cx,
                                                            )
                                                        });
                                                    }),
                                                )
                                            },
                                        )
                                        .separator()
                                        .item(
                                            PopupMenuItem::new(message!(
                                                language,
                                                "hideFromSidebar"
                                            ))
                                            .icon(
                                                Icon::default()
                                                    .path(LucideIcon::EyeOff.asset_path()),
                                            )
                                            .on_click(move |_, window, cx| {
                                                let _ = hide.update(cx, |this, cx| {
                                                    this.hide_project_from_sidebar(id, window, cx)
                                                });
                                            }),
                                        )
                                        .item(
                                            PopupMenuItem::new(message!(language, "projectRemove"))
                                                .danger()
                                                .icon(
                                                    Icon::default()
                                                        .path(LucideIcon::Trash2.asset_path()),
                                                )
                                                .on_click(move |_, window, cx| {
                                                    let _ = remove.update(cx, |this, cx| {
                                                        this.confirm_remove_project(id, window, cx)
                                                    });
                                                }),
                                        )
                                    },
                                ),
                            )
                            .child(
                                icon_control(
                                    format!("project-add-agent-{id}"),
                                    LucideIcon::Plus,
                                    message!(language, "projectAddAgent"),
                                )
                                .custom(ButtonCustomVariant::new(cx))
                                .xsmall()
                                .disabled(no_accounts)
                                .on_click(move |_, window, cx| {
                                    let _ = membership_target.update(cx, |this, cx| {
                                        this.open_project_accounts_dialog(
                                            id,
                                            project_name.clone(),
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                            )
                    }),
            )
            .when(expanded, |row| {
                let chats: Vec<_> = self
                    .project_sessions
                    .as_ref()
                    .and_then(|state| state.projects.get(&id))
                    .into_iter()
                    .flat_map(|session| session.chats().keys().copied())
                    .filter_map(|chat| Some((chat, self.project_chat_account(id, chat)?)))
                    .collect();
                let guide = rgb(palette.border);
                row.child(
                    div()
                        .ml(spacing::SIDEBAR_INDENT)
                        .mt_1()
                        .flex()
                        .flex_col()
                        .children(chats.iter().enumerate().map(|(index, (chat, account))| {
                            let last = index + 1 == chats.len();
                            div()
                                .relative()
                                .pl_3()
                                .py_0p5()
                                .child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .w(px(1.))
                                        .bg(guide)
                                        .h(relative(if last { 0.5 } else { 1. })),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .top(relative(0.5))
                                        .w_3()
                                        .h(px(1.))
                                        .bg(guide),
                                )
                                .child(self.project_chat_row(id, *chat, account, cx))
                        })),
                )
            })
    }

    fn project_chat_row(
        &self,
        project: uuid::Uuid,
        chat: uuid::Uuid,
        account: &Account,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let binding = self
            .project_sessions
            .as_ref()
            .and_then(|state| state.projects.get(&project))
            .and_then(|session| session.chats().get(&chat));
        let bound = binding.and_then(|binding| binding.worktree);
        let reserve = binding.and_then(|binding| binding.fallback_account.clone());
        let rotation_disabled = binding.is_some_and(|binding| binding.rotation_disabled);
        let codex = account.provider == ProviderId::CODEX;
        let backups: Vec<_> = self
            .accounts
            .iter()
            .filter(|candidate| {
                account.provider == crate::provider::ProviderId::CODEX
                    && candidate.provider == account.provider
                    && candidate.id != account.id
            })
            .map(|candidate| (candidate.id.clone(), candidate.name.clone()))
            .collect();
        let mut worktrees: Vec<_> = self
            .project_worktrees
            .get(&project)
            .into_iter()
            .flatten()
            .filter(|worktree| worktree.phase == crate::projects::CheckoutPhase::Ready)
            .map(|worktree| {
                let branch = worktree.branch.trim_start_matches("refs/heads/");
                (
                    worktree.id,
                    worktree.name.clone().unwrap_or_else(|| branch.to_owned()),
                )
            })
            .collect();
        worktrees.sort_by(|(_, left), (_, right)| left.cmp(right));
        let selected = self.active == Some(Tab::ProjectChat { project, chat });
        let target = cx.weak_entity();
        ListItem::new(SharedString::from(format!("project-chat-{chat}")))
            .cursor_pointer()
            .px(spacing::SIDEBAR_INSET)
            .py_1()
            .rounded(rems(0.625))
            .selected(selected)
            .child(provider_title(
                cx,
                &account.provider,
                self.project_chat_turn_status(chat),
                div().min_w_0().truncate().child(account.name.clone()),
            ))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_project_chat(project, chat, window, cx)
            }))
            .suffix(move |_, cx| {
                let worktrees = worktrees.clone();
                let backups = backups.clone();
                let reserve = reserve.clone();
                let target = target.clone();
                div()
                    .id(SharedString::from(format!(
                        "project-chat-worktree-menu-{chat}"
                    )))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        icon_control(
                            SharedString::from(format!("project-chat-worktrees-{chat}")),
                            LucideIcon::Ellipsis,
                            crate::i18n::message!(language, "workspaceActions"),
                        )
                        .custom(ButtonCustomVariant::new(cx))
                        .xsmall()
                        .dropdown_menu_with_anchor(
                            Anchor::TopRight,
                            move |menu, window, cx| {
                                let private = target.clone();
                                let move_to = target.clone();
                                let new_chat = target.clone();
                                let destinations = worktrees.clone();
                                let menu = menu.item(
                                    PopupMenuItem::new(crate::i18n::message!(
                                        language,
                                        "projectChatPrivateWorktree"
                                    ))
                                    .checked(bound.is_none() || bound == Some(chat))
                                    .on_click(
                                        move |_, window, cx| {
                                            let _ = private.update(cx, |this, cx| {
                                                this.move_project_chat(
                                                    project, chat, chat, window, cx,
                                                )
                                            });
                                        },
                                    ),
                                );
                                let menu = if worktrees.is_empty() {
                                    menu
                                } else {
                                    menu.submenu(
                                        crate::i18n::message!(language, "projectChatMoveWorktree"),
                                        window,
                                        cx,
                                        move |menu, _, _| {
                                            destinations.iter().fold(menu, |menu, (id, label)| {
                                                let id = *id;
                                                let target = move_to.clone();
                                                menu.item(
                                                    PopupMenuItem::new(label.clone())
                                                        .checked(bound == Some(id))
                                                        .on_click(move |_, window, cx| {
                                                            let _ =
                                                                target.update(cx, |this, cx| {
                                                                    this.move_project_chat(
                                                                        project, chat, id, window,
                                                                        cx,
                                                                    )
                                                                });
                                                        }),
                                                )
                                            })
                                        },
                                    )
                                    .submenu(
                                        crate::i18n::message!(language, "projectChatNewInWorktree"),
                                        window,
                                        cx,
                                        {
                                            let worktrees = worktrees.clone();
                                            move |menu, _, _| {
                                                worktrees.iter().fold(menu, |menu, (id, label)| {
                                                    let id = *id;
                                                    let target = new_chat.clone();
                                                    menu.item(
                                                        PopupMenuItem::new(label.clone()).on_click(
                                                            move |_, window, cx| {
                                                                let _ = target.update(
                                                                    cx,
                                                                    |this, cx| {
                                                                        this.new_chat_in_worktree(
                                                                            project, chat, id,
                                                                            window, cx,
                                                                        )
                                                                    },
                                                                );
                                                            },
                                                        ),
                                                    )
                                                })
                                            }
                                        },
                                    )
                                };
                                let menu = if !codex {
                                    menu
                                } else {
                                    let backups = backups.clone();
                                    let reserve = reserve.clone();
                                    let fallback = target.clone();
                                    menu.submenu(
                                        message!(language, "projectChatFallbackMenu"),
                                        window,
                                        cx,
                                        move |menu, _, _| {
                                            let disable = fallback.clone();
                                            let inherit = fallback.clone();
                                            let menu = menu
                                                .item(
                                                    PopupMenuItem::new(message!(
                                                        language,
                                                        "rotationInherit"
                                                    ))
                                                    .checked(
                                                        reserve.is_none() && !rotation_disabled,
                                                    )
                                                    .on_click(move |_, _, cx| {
                                                        let _ = inherit.update(cx, |this, cx| {
                                                            this.set_project_chat_fallback(
                                                                project, chat, None, false, cx,
                                                            )
                                                        });
                                                    }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(message!(
                                                        language,
                                                        "projectChatFallbackOff"
                                                    ))
                                                    .checked(rotation_disabled)
                                                    .on_click(move |_, _, cx| {
                                                        let _ = disable.update(cx, |this, cx| {
                                                            this.set_project_chat_fallback(
                                                                project, chat, None, true, cx,
                                                            )
                                                        });
                                                    }),
                                                );
                                            backups.iter().fold(menu, |menu, (id, name)| {
                                                let fallback = fallback.clone();
                                                let checked = reserve.as_ref() == Some(id);
                                                let id = id.clone();
                                                menu.item(
                                                    PopupMenuItem::new(name.clone())
                                                        .checked(checked)
                                                        .on_click(move |_, _, cx| {
                                                            let id = id.clone();
                                                            let _ =
                                                                fallback.update(cx, |this, cx| {
                                                                    this.set_project_chat_fallback(
                                                                        project,
                                                                        chat,
                                                                        Some(id),
                                                                        false,
                                                                        cx,
                                                                    )
                                                                });
                                                        }),
                                                )
                                            })
                                        },
                                    )
                                };
                                let hide = target.clone();
                                let remove = target.clone();
                                menu.separator()
                                    .item(
                                        PopupMenuItem::new(message!(language, "hideFromSidebar"))
                                            .icon(
                                                Icon::default()
                                                    .path(LucideIcon::EyeOff.asset_path()),
                                            )
                                            .on_click(move |_, window, cx| {
                                                let _ = hide.update(cx, |this, cx| {
                                                    this.hide_project_chat(
                                                        project, chat, window, cx,
                                                    )
                                                });
                                            }),
                                    )
                                    .item(
                                        PopupMenuItem::new(message!(language, "delete"))
                                            .danger()
                                            .icon(
                                                Icon::default()
                                                    .path(LucideIcon::Trash2.asset_path()),
                                            )
                                            .on_click(move |_, window, cx| {
                                                let _ = remove.update(cx, |this, cx| {
                                                    this.confirm_remove_project_chat(
                                                        project, chat, window, cx,
                                                    )
                                                });
                                            }),
                                    )
                            },
                        ),
                    )
            })
    }

    pub(super) fn project_chat_turn_status(&self, chat: uuid::Uuid) -> TurnStatus {
        match self.project_agents.get(&chat) {
            Some(AgentState::Ready { turn_status, .. }) => *turn_status,
            _ => TurnStatus::Idle,
        }
    }
}

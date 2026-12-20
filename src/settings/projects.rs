use super::*;

impl Workspace {
    pub(crate) fn projects_view(
        &self,
        selected_id: Option<uuid::Uuid>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
        let worktree_folder = self
            .layout
            .project_defaults
            .worktree_root
            .as_deref()
            .and_then(|path| path.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| crate::i18n::message!(language, "angelosFolder"));
        let branch_prefix = self
            .layout
            .project_defaults
            .branch_prefix
            .clone()
            .unwrap_or_else(|| crate::i18n::message!(language, "noPrefix"));
        div().children(
            self.projects
                .iter()
                .filter(|project| selected_id.is_none_or(|id| project.id == id))
                .map(|project| {
                    let project_id = project.id;
                    div()
                        .py_2()
                        .when(self.editing_project == Some(project_id), |row| {
                            row.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .children(
                                        [
                                            (
                                                crate::i18n::message!(language, "projectName"),
                                                String::new(),
                                            ),
                                            (
                                                crate::i18n::message!(language, "baseRef"),
                                                crate::i18n::message!(
                                                    language,
                                                    "defaultValue",
                                                    value = self
                                                        .layout
                                                        .project_defaults
                                                        .base
                                                        .as_deref()
                                                        .unwrap_or("HEAD")
                                                ),
                                            ),
                                            (
                                                crate::i18n::message!(language, "worktreeFolder"),
                                                crate::i18n::message!(
                                                    language,
                                                    "defaultValue",
                                                    value = worktree_folder.as_str()
                                                ),
                                            ),
                                            (
                                                crate::i18n::message!(language, "branchPrefix"),
                                                crate::i18n::message!(
                                                    language,
                                                    "defaultValue",
                                                    value = branch_prefix.as_str()
                                                ),
                                            ),
                                        ]
                                        .into_iter()
                                        .zip(self.project_preferences_inputs.iter())
                                        .map(
                                            |((label, help), input)| {
                                                setting_row(cx, label.clone(), help).child(
                                                    div()
                                                        .w(crate::theme::ui_rem(240.))
                                                        .child(Input::new(input).aria_label(label)),
                                                )
                                            },
                                        ),
                                    )
                                    .child(
                                        div()
                                            .px_3()
                                            .text_xs()
                                            .text_color(rgb(colors(cx).muted))
                                            .child(crate::i18n::message!(
                                                language,
                                                "optionalProjectFields"
                                            )),
                                    )
                                    .child(self.project_agent_setting(cx))
                                    .child(
                                        setting_row(
                                            cx,
                                            crate::i18n::message!(language, "scanWorkspaces"),
                                            crate::i18n::message!(language, "scanWorkspacesHelp"),
                                        )
                                        .child(
                                            div().flex().gap_1().children(
                                                [
                                                    (
                                                        None,
                                                        if self.layout.scan_workspaces {
                                                            crate::i18n::message!(
                                                                language,
                                                                "inheritYes"
                                                            )
                                                        } else {
                                                            crate::i18n::message!(
                                                                language,
                                                                "inheritNo"
                                                            )
                                                        },
                                                    ),
                                                    (
                                                        Some(true),
                                                        crate::i18n::message!(language, "yes"),
                                                    ),
                                                    (
                                                        Some(false),
                                                        crate::i18n::message!(language, "no"),
                                                    ),
                                                ]
                                                .into_iter()
                                                .enumerate()
                                                .map(|(index, (value, label))| {
                                                    crate::ui::action_button((
                                                        "project-scan",
                                                        index,
                                                    ))
                                                    .small()
                                                    .ghost()
                                                    .selected(self.project_scan == value)
                                                    .label(label)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.project_scan = value;
                                                        cx.notify();
                                                    }))
                                                }),
                                            ),
                                        ),
                                    )
                                    .child(
                                        setting_row(
                                            cx,
                                            crate::i18n::message!(language, "externalWorktrees"),
                                            crate::i18n::message!(
                                                language,
                                                "externalWorktreesHelp"
                                            ),
                                        )
                                        .child(
                                            div().flex().gap_1().children(
                                                [
                                                    (
                                                        None,
                                                        if self
                                                            .layout
                                                            .project_defaults
                                                            .hide_external
                                                            .unwrap_or(false)
                                                        {
                                                            crate::i18n::message!(
                                                                language,
                                                                "inheritHidden"
                                                            )
                                                        } else {
                                                            crate::i18n::message!(
                                                                language,
                                                                "inheritVisible"
                                                            )
                                                        },
                                                    ),
                                                    (
                                                        Some(true),
                                                        crate::i18n::message!(language, "hidden"),
                                                    ),
                                                    (
                                                        Some(false),
                                                        crate::i18n::message!(language, "visible"),
                                                    ),
                                                ]
                                                .into_iter()
                                                .enumerate()
                                                .map(|(index, (value, label))| {
                                                    crate::ui::action_button((
                                                        "project-hide-external",
                                                        index,
                                                    ))
                                                    .small()
                                                    .ghost()
                                                    .selected(self.hide_external_worktrees == value)
                                                    .label(label)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.hide_external_worktrees = value;
                                                        cx.notify();
                                                    }))
                                                }),
                                            ),
                                        ),
                                    )
                                    .child(
                                        crate::ui::action_button("save-project-preferences")
                                            .label(crate::i18n::message!(
                                                language,
                                                "savePreferences"
                                            ))
                                            .disabled(self.saving_project)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.save_project_preferences(window, cx)
                                            })),
                                    ),
                            )
                        })
                        .when(selected_id.is_some(), |row| {
                            row.child(self.archive_batch_view(project, cx)).child(
                                div()
                                    .children(
                                        self.archived_checkouts
                                            .iter()
                                            .filter(|_| self.show_archived)
                                            .map(|record| {
                                                let removal = project.clone();
                                                let project = project.clone();
                                                let id = record.id;
                                                let branch =
                                                    record.branch.trim_start_matches("refs/heads/");
                                                let confirming =
                                                    self.branch_removal == Some((project_id, id));
                                                let preview = record.clone();
                                                let missing = record.phase
                                                    == crate::projects::CheckoutPhase::Ready;
                                                let description = if missing {
                                                    let tip = record
                                                        .head
                                                        .as_deref()
                                                        .and_then(|head| head.get(..8))
                                                        .map(str::to_owned)
                                                        .unwrap_or_else(|| {
                                                            crate::i18n::message!(
                                                                language,
                                                                "branchUnavailable"
                                                            )
                                                        });
                                                    crate::i18n::message!(
                                                        language,
                                                        "missingWorkspaceInfo",
                                                        branch = branch,
                                                        commit = tip,
                                                        path = record
                                                            .path
                                                            .to_string_lossy()
                                                            .into_owned()
                                                    )
                                                } else if confirming {
                                                    let base = project
                                                        .preferences
                                                        .base
                                                        .as_deref()
                                                        .or(self
                                                            .layout
                                                            .project_defaults
                                                            .base
                                                            .as_deref())
                                                        .unwrap_or("HEAD");
                                                    crate::i18n::message!(
                                                        language,
                                                        "confirmMergedBranchRemoval",
                                                        branch = branch,
                                                        base = base
                                                    )
                                                } else {
                                                    branch.to_owned()
                                                };
                                                setting_row(
                                                    cx,
                                                    record
                                                        .name
                                                        .as_deref()
                                                        .unwrap_or(branch)
                                                        .to_owned(),
                                                    description,
                                                )
                                                .when(!missing, |row| {
                                                    row.child(
                                                        crate::ui::action_button(
                                                            SharedString::from(format!(
                                                                "remove-branch-{id}"
                                                            )),
                                                        )
                                                        .label(if confirming {
                                                            crate::i18n::message!(
                                                                language,
                                                                "confirmDeletion"
                                                            )
                                                        } else {
                                                            crate::i18n::message!(
                                                                language,
                                                                "deleteMergedBranch"
                                                            )
                                                        })
                                                        .small()
                                                        .disabled(self.archive_busy)
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.remove_archived_branch(
                                                                    removal.clone(),
                                                                    id,
                                                                    window,
                                                                    cx,
                                                                )
                                                            },
                                                        )),
                                                    )
                                                })
                                                .child(
                                                    crate::ui::action_button(SharedString::from(
                                                        format!("restore-{id}"),
                                                    ))
                                                    .label(if missing {
                                                        crate::i18n::message!(
                                                            language,
                                                            "recreateFolder"
                                                        )
                                                    } else {
                                                        crate::i18n::message!(
                                                            language,
                                                            "restoreWorkspace"
                                                        )
                                                    })
                                                    .disabled(
                                                        self.archive_busy || record.head.is_none(),
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.restore_checkout(
                                                                project.clone(),
                                                                preview.clone(),
                                                                window,
                                                                cx,
                                                            )
                                                        },
                                                    )),
                                                )
                                            }),
                                    )
                                    .when(
                                        self.show_archived && self.archived_checkouts.is_empty(),
                                        |panel| {
                                            panel.child(
                                                div()
                                                    .text_sm()
                                                    .text_color(rgb(colors(cx).muted))
                                                    .child(crate::i18n::message!(
                                                        language,
                                                        "noArchivedWorkspaces"
                                                    )),
                                            )
                                        },
                                    ),
                            )
                        })
                }),
        )
    }

    fn archive_batch_view(
        &self,
        project: &crate::projects::Project,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
        use crate::projects::ArchiveStatus;
        let project_id = project.id;
        let review = project.clone();
        let confirm = project.clone();
        div().children(
            self.archive_batch
                .as_ref()
                .filter(|(id, _)| *id == project_id)
                .map(|(_, rows)| {
                    let eligible = rows
                        .iter()
                        .filter(|row| matches!(row.status, ArchiveStatus::Ready(_)))
                        .count();
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .p(spacing::PANEL_INSET)
                                .text_sm()
                                .text_color(rgb(colors(cx).muted))
                                .child(crate::i18n::message!(language, "archivePreservation")),
                        )
                        .when(self.archive_busy, |panel| {
                            panel.child(
                                div()
                                    .p(spacing::PANEL_INSET)
                                    .child(crate::i18n::message!(language, "pleaseWait")),
                            )
                        })
                        .children(rows.iter().map(|row| {
                            let status = match &row.status {
                                ArchiveStatus::Ready(_) => {
                                    crate::i18n::message!(language, "readyToArchive")
                                }
                                ArchiveStatus::Blocked(reason) => reason.localized(language),
                                ArchiveStatus::Archived => {
                                    crate::i18n::message!(language, "archived")
                                }
                            };
                            setting_row(cx, row.title.clone(), row.path.display().to_string())
                                .child(
                                    div()
                                        .text_xs()
                                        .max_w(crate::theme::ui_rem(200.))
                                        .text_color(rgb(colors(cx).muted))
                                        .child(status),
                                )
                        }))
                        .child(
                            div()
                                .p(spacing::PANEL_INSET)
                                .flex()
                                .gap_2()
                                .child(
                                    crate::ui::action_button("rescan-archive-batch")
                                        .label(crate::i18n::message!(language, "reviewAgain"))
                                        .small()
                                        .disabled(self.archive_busy)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.review_archive_batch(review.clone(), window, cx)
                                        })),
                                )
                                .child(
                                    crate::ui::action_button("confirm-archive-batch")
                                        .label(crate::i18n::message!(
                                            language,
                                            "archiveSelection",
                                            count = eligible as f64
                                        ))
                                        .small()
                                        .disabled(self.archive_busy || eligible == 0)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.confirm_archive_batch(confirm.clone(), window, cx)
                                        })),
                                ),
                        )
                }),
        )
    }

    pub(super) fn project_agent_setting(&self, cx: &Context<Self>) -> Div {
        let language = Language::resolve(self.layout.language);
        let target = cx.weak_entity();
        let label = match self.project_agent.as_ref() {
            Some(id) => self
                .agent(id)
                .map(|agent| agent.name.clone())
                .unwrap_or_else(|| crate::i18n::message!(language, "accountUnavailable")),
            None => crate::i18n::message!(language, "noDefaultAgent"),
        };
        let options = std::iter::once((None, crate::i18n::message!(language, "noDefaultAgent")))
            .chain(
                self.accounts
                    .iter()
                    .map(|agent| (Some(agent.id.clone()), agent.name.clone())),
            )
            .collect::<Vec<_>>();
        setting_row(
            cx,
            crate::i18n::message!(language, "defaultAgent"),
            crate::i18n::message!(language, "defaultAgentHelp"),
        )
        .child(
            crate::ui::action_button("project-default-agent")
                .small()
                .label(label)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                    options.iter().fold(menu, |menu, (id, name)| {
                        let id = id.clone();
                        let target = target.clone();
                        menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, _, cx| {
                            let _ = target.update(cx, |this, cx| {
                                this.project_agent.clone_from(&id);
                                cx.notify();
                            });
                        }))
                    })
                }),
        )
    }
}

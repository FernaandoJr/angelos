use super::*;
use crate::i18n::message;

fn inherited_choices(
    cx: &Context<Workspace>,
    id: &'static str,
    selected: Option<bool>,
    labels: [String; 3],
    select: fn(&mut Workspace, Option<bool>),
) -> Div {
    div().flex().gap_1().children(
        [None, Some(true), Some(false)]
            .into_iter()
            .zip(labels)
            .enumerate()
            .map(|(index, (value, label))| {
                crate::ui::action_button((id, index))
                    .small()
                    .ghost()
                    .selected(selected == value)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        select(this, value);
                        cx.notify();
                    }))
            }),
    )
}

impl Workspace {
    pub(crate) fn projects_view(&self, selected: Option<uuid::Uuid>, cx: &Context<Self>) -> Div {
        let Some(project) = self
            .projects
            .iter()
            .find(|project| Some(project.id) == selected)
        else {
            return div();
        };
        div()
            .py_2()
            .when(self.editing_project == Some(project.id), |row| {
                row.child(self.project_preferences_form(cx))
            })
            .child(self.archive_batch_view(project, cx))
            .when(self.show_archived, |row| {
                row.child(self.archived_worktree_rows(project, cx))
            })
    }

    fn project_preferences_form(&self, cx: &Context<Self>) -> Div {
        let language = Language::resolve(self.layout.language);
        let defaults = &self.layout.project_defaults;
        let worktree_folder = defaults
            .worktree_root
            .as_deref()
            .and_then(std::path::Path::to_str)
            .map_or_else(|| message!(language, "angelosFolder"), str::to_owned);
        let branch_prefix = defaults
            .branch_prefix
            .as_deref()
            .map_or_else(|| message!(language, "noPrefix"), str::to_owned);
        let value_help = |value: &str| message!(language, "defaultValue", value = value);
        let fields = [
            ("projectName", String::new()),
            (
                "baseRef",
                value_help(defaults.base.as_deref().unwrap_or("HEAD")),
            ),
            ("worktreeFolder", value_help(&worktree_folder)),
            ("branchPrefix", value_help(&branch_prefix)),
        ];
        let label = |key| translate(language, key, None);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .children(
                fields
                    .into_iter()
                    .zip(&self.project_preferences_inputs)
                    .map(|((key, help), input)| {
                        let title = label(key);
                        setting_row(cx, title.clone(), help).child(
                            div()
                                .w(crate::theme::ui_rem(240.))
                                .child(Input::new(input).aria_label(title)),
                        )
                    }),
            )
            .child(
                div()
                    .px_3()
                    .text_xs()
                    .text_color(rgb(colors(cx).muted))
                    .child(message!(language, "optionalProjectFields")),
            )
            .child(self.project_agent_setting(cx))
            .child(
                setting_row(cx, label("scanWorkspaces"), label("scanWorkspacesHelp")).child(
                    inherited_choices(
                        cx,
                        "project-scan",
                        self.project_scan,
                        [
                            label(if self.layout.scan_workspaces {
                                "inheritYes"
                            } else {
                                "inheritNo"
                            }),
                            label("yes"),
                            label("no"),
                        ],
                        |this, value| this.project_scan = value,
                    ),
                ),
            )
            .child(
                setting_row(
                    cx,
                    label("externalWorktrees"),
                    label("externalWorktreesHelp"),
                )
                .child(inherited_choices(
                    cx,
                    "project-hide-external",
                    self.hide_external_worktrees,
                    [
                        label(if defaults.hide_external.unwrap_or(false) {
                            "inheritHidden"
                        } else {
                            "inheritVisible"
                        }),
                        label("hidden"),
                        label("visible"),
                    ],
                    |this, value| this.hide_external_worktrees = value,
                )),
            )
            .child(
                crate::ui::action_button("save-project-preferences")
                    .label(message!(language, "savePreferences"))
                    .disabled(self.saving_project)
                    .on_click(
                        cx.listener(|this, _, window, cx| {
                            this.save_project_preferences(window, cx)
                        }),
                    ),
            )
    }

    fn archived_worktree_rows(
        &self,
        project: &crate::projects::Project,
        cx: &Context<Self>,
    ) -> Div {
        let language = Language::resolve(self.layout.language);
        if self.archived_checkouts.is_empty() {
            return div()
                .text_sm()
                .text_color(rgb(colors(cx).muted))
                .child(message!(language, "noArchivedWorkspaces"));
        }
        div().children(self.archived_checkouts.iter().map(|record| {
            let id = record.id;
            let branch = record.branch.trim_start_matches("refs/heads/");
            let confirming = self.branch_removal == Some((project.id, id));
            let missing = record.phase == crate::projects::CheckoutPhase::Ready;
            let description = if missing {
                let tip = record
                    .head
                    .as_deref()
                    .and_then(|head| head.get(..8))
                    .map_or_else(|| message!(language, "branchUnavailable"), str::to_owned);
                message!(
                    language,
                    "missingWorkspaceInfo",
                    branch = branch,
                    commit = tip,
                    path = record.path.to_string_lossy().into_owned()
                )
            } else if confirming {
                let base = project
                    .preferences
                    .base
                    .as_deref()
                    .or(self.layout.project_defaults.base.as_deref())
                    .unwrap_or("HEAD");
                message!(
                    language,
                    "confirmMergedBranchRemoval",
                    branch = branch,
                    base = base
                )
            } else {
                branch.to_owned()
            };
            let removal = project.clone();
            let project = project.clone();
            let preview = record.clone();
            setting_row(
                cx,
                record.name.as_deref().unwrap_or(branch).to_owned(),
                description,
            )
            .when(!missing, |row| {
                row.child(
                    crate::ui::action_button(SharedString::from(format!("remove-branch-{id}")))
                        .label(translate(
                            language,
                            if confirming {
                                "confirmDeletion"
                            } else {
                                "deleteMergedBranch"
                            },
                            None,
                        ))
                        .small()
                        .disabled(self.archive_busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.remove_archived_branch(removal.clone(), id, window, cx)
                        })),
                )
            })
            .child(
                crate::ui::action_button(SharedString::from(format!("restore-{id}")))
                    .label(translate(
                        language,
                        if missing {
                            "recreateFolder"
                        } else {
                            "restoreWorkspace"
                        },
                        None,
                    ))
                    .disabled(self.archive_busy || record.head.is_none())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.restore_checkout(project.clone(), preview.clone(), window, cx)
                    })),
            )
        }))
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

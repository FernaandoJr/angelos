use crate::i18n::{Language, message, translate};
use crate::{projects::Project, theme::colors, ui::action_button, workspace::Workspace};
use gpui_kit::component::{
    Disableable, Selectable, Sizable, WindowExt, button::ButtonVariants, input::Input,
};
use gpui_kit::{prelude::FluentBuilder, *};

enum ProjectDialog<'a> {
    Clone,
    Worktree(uuid::Uuid),
    Projects(
        &'static str,
        Option<&'a Entity<gpui_kit::component::input::InputState>>,
    ),
}

impl Workspace {
    fn project_dialog(&self) -> Option<ProjectDialog<'_>> {
        if self.clone_open {
            return Some(ProjectDialog::Clone);
        }
        self.selected_project?;
        if let Some(project) = self.worktree_form {
            Some(ProjectDialog::Worktree(project))
        } else if self.editing_project.is_some() {
            Some(ProjectDialog::Projects(
                "projectPreferences",
                Some(&self.project_preferences_inputs[0]),
            ))
        } else if self.archive_batch.is_some() {
            Some(ProjectDialog::Projects("batchArchive", None))
        } else if self.show_archived {
            Some(ProjectDialog::Projects("archivedWorkspaces", None))
        } else {
            None
        }
    }

    pub(crate) fn reset_project_dialog(&mut self) {
        self.clone_open = false;
        self.worktree_form = None;
        self.worktree_review = None;
        self.editing_project = None;
        self.archive_batch = None;
        self.branch_removal = None;
        self.show_archived = false;
    }

    fn clear_dialog(&mut self, cx: &mut Context<Self>) {
        self.reset_project_dialog();
        self.error = None;
        cx.notify();
    }

    pub(crate) fn sync_project_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.project_dialog().is_some();
        if self.project_dialog_open == open {
            return;
        }
        self.project_dialog_open = open;
        let target = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            if !open {
                window.close_dialog(cx);
                return;
            }
            let owner = target.clone();
            window.open_dialog(cx, move |dialog, window, cx| {
                let height = window.viewport_size().height * 0.68;
                let Ok(Some((title, busy, body, wide, close_label))) =
                    owner.update(cx, |this, cx| {
                        let language = Language::resolve(this.layout.language);
                        let mode = this.project_dialog()?;
                        let (title, wide) = match &mode {
                            ProjectDialog::Clone => ("cloneRepository", false),
                            ProjectDialog::Worktree(_) => ("createWorkspace", false),
                            ProjectDialog::Projects(title, _) => (*title, true),
                        };
                        let busy = this.worktree_creating
                            || this.saving_project
                            || this.archive_busy
                            || this.clone_in_progress.is_some();
                        let content = div()
                            .id("project-dialog-content")
                            .max_h(height)
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(this.dialog_content(mode, cx))
                            .children(this.error.iter().map(|e| {
                                div()
                                    .text_sm()
                                    .text_color(rgb(colors(cx).error))
                                    .child(e.localized(language))
                            }));
                        Some((
                            translate(language, title, None),
                            busy,
                            content,
                            wide,
                            message!(language, "closeProjectDialog"),
                        ))
                    })
                else {
                    return dialog;
                };
                let close = owner.clone();
                let footer_owner = owner.clone();
                dialog
                    .centered()
                    .bg(rgb(colors(cx).surface))
                    .w(px(if wide { 640. } else { 480. }))
                    .overlay(true)
                    .keyboard(!busy)
                    .overlay_closable(!busy)
                    .close_button(false)
                    .when(wide, |dialog| {
                        dialog.footer(
                            footer().child(
                                action_button("close-project-dialog")
                                    .ghost()
                                    .disabled(busy)
                                    .label(close_label)
                                    .on_click(move |_, _, cx| {
                                        let _ = footer_owner
                                            .update(cx, |this, cx| this.clear_dialog(cx));
                                    }),
                            ),
                        )
                    })
                    .title(title)
                    .on_ok(|_, _, _| false)
                    .on_close(move |_, _, cx| {
                        let _ = close.update(cx, |this, cx| {
                            this.project_dialog_open = false;
                            this.clear_dialog(cx)
                        });
                    })
                    .child(body)
            });
            window.on_next_frame(move |window, cx| {
                let _ = target.update(cx, |this, cx| {
                    let input = match this.project_dialog() {
                        Some(ProjectDialog::Clone) => &this.clone_inputs[0],
                        Some(ProjectDialog::Worktree(_)) => &this.worktree_name,
                        Some(ProjectDialog::Projects(_, Some(input))) => input,
                        Some(ProjectDialog::Projects(_, None)) | None => return,
                    };
                    input.read(cx).focus_handle(cx).focus(window, cx);
                });
            });
        });
    }

    fn dialog_content(&self, mode: ProjectDialog<'_>, cx: &Context<Self>) -> AnyElement {
        let language = Language::resolve(self.layout.language);
        if matches!(mode, ProjectDialog::Clone) {
            let running = self.clone_in_progress.is_some();
            return div()
                .flex()
                .flex_col()
                .gap_3()
                .children(
                    self.clone_inputs
                        .iter()
                        .zip([
                            message!(language, "repositoryUrl"),
                            message!(language, "folderName"),
                        ])
                        .map(|(input, label)| {
                            field(
                                label.clone(),
                                Input::new(input).aria_label(label).disabled(running),
                            )
                        }),
                )
                .child(
                    footer()
                        .child(
                            action_button("cancel-clone")
                                .ghost()
                                .label(message!(language, "cancel"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(cancel) = &this.clone_in_progress {
                                        cancel.store(true, std::sync::atomic::Ordering::Release)
                                    } else {
                                        this.clear_dialog(cx)
                                    }
                                })),
                        )
                        .child(
                            action_button("clone-project")
                                .primary()
                                .disabled(running)
                                .label(if running {
                                    message!(language, "cloningRepository")
                                } else {
                                    message!(language, "chooseDestinationAndClone")
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.clone_repository(window, cx)
                                })),
                        ),
                )
                .into_any_element();
        }
        if let ProjectDialog::Worktree(id) = mode
            && let Some(project) = self.projects.iter().find(|p| p.id == id)
        {
            return self.workspace_form(project, cx).into_any_element();
        }
        self.projects_view(self.selected_project, cx)
            .into_any_element()
    }

    fn workspace_form(&self, project: &Project, cx: &Context<Self>) -> Div {
        let language = Language::resolve(self.layout.language);
        let target = project.clone();
        let review = self.worktree_review.as_ref();
        let busy = self.worktree_creating;
        let locked = busy || review.is_some();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(colors(cx).muted))
                    .child(message!(
                        language,
                        "projectNameCaption",
                        name = project.name.as_str()
                    )),
            )
            .child(field(
                message!(language, "workspaceName"),
                Input::new(&self.worktree_name)
                    .aria_label(crate::i18n::message!(language, "workspaceName"))
                    .disabled(locked),
            ))
            .child(
                div().flex().gap_1().children(
                    [
                        (false, message!(language, "newBranch")),
                        (true, message!(language, "existingBranch")),
                    ]
                    .into_iter()
                    .map(|(existing, label)| {
                        let prefix = project
                            .preferences
                            .branch_prefix
                            .clone()
                            .or_else(|| self.layout.project_defaults.branch_prefix.clone())
                            .unwrap_or_default();
                        action_button(("worktree-branch-mode", usize::from(existing)))
                            .small()
                            .selected(self.use_existing_branch == existing)
                            .disabled(locked)
                            .label(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.use_existing_branch == existing {
                                    return;
                                }
                                this.use_existing_branch = existing;
                                this.error = None;
                                this.worktree_branch.update(cx, |input, cx| {
                                    input.set_value(
                                        if existing {
                                            String::new()
                                        } else {
                                            prefix.clone()
                                        },
                                        window,
                                        cx,
                                    )
                                });
                                cx.notify();
                            }))
                    }),
                ),
            )
            .child(field(
                message!(language, "gitBranch"),
                Input::new(&self.worktree_branch)
                    .aria_label(crate::i18n::message!(language, "newBranch"))
                    .disabled(locked),
            ))
            .when(!self.use_existing_branch, |form| {
                form.child(field(
                    message!(language, "baseRef"),
                    Input::new(&self.worktree_base)
                        .aria_label(crate::i18n::message!(language, "baseBranchOrCommit"))
                        .disabled(locked),
                ))
            })
            .when_some(review, |form, r| {
                form.child(
                    div()
                        .text_xs()
                        .text_color(rgb(colors(cx).muted))
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(colors(cx).border))
                        .p_2()
                        .child(div().child(r.workspace.path.display().to_string()))
                        .children(r.workspace.head.iter().map(|head| {
                            div().child(format!(
                                "{} · {}",
                                r.base.as_deref().unwrap_or(&r.branch),
                                head
                            ))
                        })),
                )
            })
            .child(
                footer()
                    .child(
                        action_button("cancel-workspace")
                            .ghost()
                            .label(message!(language, "cancel"))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.clear_dialog(cx))),
                    )
                    .when(review.is_some(), |row| {
                        row.child(
                            action_button("edit-workspace")
                                .label(message!(language, "edit"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.worktree_review = None;
                                    cx.notify()
                                })),
                        )
                    })
                    .child(
                        action_button("create-worktree")
                            .primary()
                            .disabled(busy)
                            .label(if busy {
                                message!(language, "pleaseWait")
                            } else if review.is_some() {
                                message!(language, "createWorkspace")
                            } else {
                                message!(language, "review")
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.create_worktree(target.clone(), window, cx)
                            })),
                    ),
            )
    }
}

fn field(label: impl Into<SharedString>, input: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .text_sm()
        .child(label.into())
        .child(input)
}
fn footer() -> Div {
    div().flex().justify_end().gap_2().pt_2()
}

use gpui_icons::LucideIcon;
use gpui_kit::{
    component::{Disableable, Icon, Sizable, input::Input},
    prelude::FluentBuilder,
    *,
};

use crate::{
    theme::{colors, spacing},
    workspace::Workspace,
};

impl Workspace {
    pub(crate) fn git_panel_content(&self, cx: &Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        div().children(self.git_panel.preview.as_ref().map(|preview| {
            let path = &preview.path;
            let result = &preview.result;
            div()
                .p(spacing::PANEL_INSET)
                .child(
                    div()
                        .text_xs()
                        .truncate()
                        .text_color(rgb(colors(cx).muted))
                        .child(path.display().to_string()),
                )
                .child(match result {
                    None => div().child(crate::i18n::message!(language, "loadingCheckout")),
                    Some(Err(error)) => div()
                        .text_color(rgb(colors(cx).error))
                        .child(error.localized(language))
                        .child(
                            crate::ui::action_button("retry-git")
                                .label(crate::i18n::message!(language, "refresh"))
                                .small()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.reload_git_preview(window, cx)
                                })),
                        ),
                    Some(Ok(changes)) => div()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .flex_wrap()
                                .text_sm()
                                .child(if changes.branch.detached {
                                    crate::i18n::message!(
                                        language,
                                        "detachedHead",
                                        branch = changes.branch.name.as_str()
                                    )
                                } else if changes.branch.unborn {
                                    crate::i18n::message!(
                                        language,
                                        "unbornBranch",
                                        branch = changes.branch.name.as_str()
                                    )
                                } else {
                                    changes.branch.name.clone()
                                })
                                .children(changes.branch.upstream.iter().map(|upstream| {
                                    div()
                                        .text_color(rgb(colors(cx).muted))
                                        .child(upstream.clone())
                                }))
                                .children(changes.branch.divergence.map(|(ahead, behind)| {
                                    div().text_color(rgb(colors(cx).muted)).child(
                                        crate::i18n::message!(
                                            language,
                                            "gitDivergence",
                                            ahead = ahead,
                                            behind = behind
                                        ),
                                    )
                                }))
                                .child(
                                    crate::ui::action_button("refresh-worktree")
                                        .label(crate::i18n::message!(language, "refresh"))
                                        .small()
                                        .disabled(self.git_panel.mutating)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.reload_git_preview(window, cx);
                                        })),
                                ),
                        )
                        .children(changes.operation.map(|operation| {
                            let operation = match operation {
                                "rebase-apply" => crate::i18n::message!(language, "gitRebaseApply"),
                                "sequencer" => crate::i18n::message!(language, "gitSequencer"),
                                name => name.to_owned(),
                            };
                            div().pt_2().text_sm().child(crate::i18n::message!(
                                language,
                                "gitOperationInProgress",
                                operation = operation.as_str()
                            ))
                        }))
                        .when(
                            changes
                                .branch
                                .divergence
                                .is_some_and(|(ahead, behind)| ahead > 0 && behind > 0),
                            |row| {
                                row.child(
                                    div()
                                        .pt_2()
                                        .text_sm()
                                        .child(crate::i18n::message!(language, "divergedHistory")),
                                )
                            },
                        )
                        .child(
                            div().pt_2().child(
                                Input::new(&self.git_panel.commit_message).aria_label(
                                    crate::i18n::message!(language, "gitCommitMessage"),
                                ),
                            ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .py_2()
                                .flex_wrap()
                                .child(
                                    crate::ui::action_button("stage-all")
                                        .label(crate::i18n::message!(language, "stageAll"))
                                        .small()
                                        .disabled(
                                            self.git_panel.mutating
                                                || !changes.files.iter().any(|file| file.unstaged),
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.change_git_index(
                                                crate::git::ChangeAction::StageAll,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    crate::ui::action_button("commit-index")
                                        .label(crate::i18n::message!(language, "commitChanges"))
                                        .small()
                                        .disabled(
                                            self.git_panel.mutating
                                                || !changes.files.iter().any(|file| file.staged)
                                                || changes.files.iter().any(|file| file.conflicted),
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            let message = this
                                                .git_panel
                                                .commit_message
                                                .read(cx)
                                                .value()
                                                .to_string();
                                            this.change_git_index(
                                                crate::git::ChangeAction::Commit(message),
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    crate::ui::action_button("fetch-worktree")
                                        .label(crate::i18n::message!(language, "gitFetch"))
                                        .small()
                                        .disabled(self.git_panel.mutating)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.change_git_index(
                                                crate::git::ChangeAction::Fetch,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    crate::ui::action_button("push-worktree")
                                        .label(crate::i18n::message!(language, "gitPush"))
                                        .small()
                                        .disabled(
                                            self.git_panel.mutating
                                                || changes.branch.upstream.is_none(),
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.change_git_index(
                                                crate::git::ChangeAction::Push,
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .p(spacing::CONTROL_INSET)
                                .border_t_1()
                                .border_color(rgb(colors(cx).border))
                                .text_xs()
                                .text_color(rgb(colors(cx).muted))
                                .child(crate::i18n::message!(
                                    language,
                                    "changedFiles",
                                    count = changes.files.len() as f64
                                )),
                        )
                        .children(changes.files.iter().enumerate().map(|(index, file)| {
                            let stage = file.path.clone();
                            let unstage = stage.clone();
                            let diff = stage.clone();
                            div()
                                .flex()
                                .gap_1()
                                .p(spacing::CONTROL_INSET)
                                .items_center()
                                .child(
                                    Icon::default()
                                        .path(LucideIcon::FileText.asset_path())
                                        .size(px(13.)),
                                )
                                .child(
                                    div()
                                        .id(("diff-file", index))
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .text_xs()
                                        .cursor_pointer()
                                        .rounded_md()
                                        .p(spacing::CONTROL_INSET)
                                        .when(
                                            self.git_panel.diff_file.as_ref() == Some(&file.path),
                                            |row| row.bg(rgb(colors(cx).surface)),
                                        )
                                        .hover(|row| row.bg(rgb(colors(cx).surface)))
                                        .child(
                                            div().truncate().child(
                                                file.path
                                                    .file_name()
                                                    .unwrap_or_default()
                                                    .to_string_lossy()
                                                    .into_owned(),
                                            ),
                                        )
                                        .when_some(
                                            file.previous
                                                .as_deref()
                                                .or_else(|| file.path.parent())
                                                .filter(|path| !path.as_os_str().is_empty()),
                                            |row, path| {
                                                let location = if file.previous.is_some() {
                                                    format!("← {}", path.display())
                                                } else {
                                                    path.display().to_string()
                                                };
                                                row.child(
                                                    div()
                                                        .truncate()
                                                        .text_color(rgb(colors(cx).muted))
                                                        .child(location),
                                                )
                                            },
                                        )
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.filter_git_diff(Some(diff.clone()), window, cx);
                                        })),
                                )
                                .when_some(file.stats, |row, stats| match stats {
                                    crate::git::LineStats::Binary => row.child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(colors(cx).muted))
                                            .child(crate::i18n::message!(language, "binaryFile")),
                                    ),
                                    crate::git::LineStats::Text(added, removed) => row
                                        .when(added > 0, |row| {
                                            row.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(colors(cx).success))
                                                    .child(crate::i18n::message!(
                                                        language,
                                                        "gitLinesAdded",
                                                        count = added
                                                    )),
                                            )
                                        })
                                        .when(removed > 0, |row| {
                                            row.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(colors(cx).error))
                                                    .child(crate::i18n::message!(
                                                        language,
                                                        "gitLinesRemoved",
                                                        count = removed
                                                    )),
                                            )
                                        }),
                                })
                                .when(file.untracked, |row| {
                                    row.child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(colors(cx).muted))
                                            .child(crate::i18n::message!(language, "newFile")),
                                    )
                                })
                                .when(file.conflicted, |row| {
                                    row.child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(colors(cx).error))
                                            .child(crate::i18n::message!(language, "gitConflict")),
                                    )
                                })
                                .when(file.unstaged, |row| {
                                    row.child(
                                        crate::ui::icon_control(
                                            ("stage-file", index),
                                            LucideIcon::Plus,
                                            crate::i18n::message!(language, "stageFile"),
                                        )
                                        .tooltip(crate::i18n::message!(language, "stageFile"))
                                        .small()
                                        .disabled(self.git_panel.mutating)
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.change_git_index(
                                                    crate::git::ChangeAction::Stage(stage.clone()),
                                                    window,
                                                    cx,
                                                );
                                            }),
                                        ),
                                    )
                                })
                                .when(file.staged, |row| {
                                    row.child(
                                        crate::ui::icon_control(
                                            ("unstage-file", index),
                                            LucideIcon::Minus,
                                            crate::i18n::message!(language, "unstageFile"),
                                        )
                                        .tooltip(crate::i18n::message!(language, "unstageFile"))
                                        .small()
                                        .disabled(self.git_panel.mutating)
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.change_git_index(
                                                    crate::git::ChangeAction::Unstage(
                                                        unstage.clone(),
                                                    ),
                                                    window,
                                                    cx,
                                                );
                                            }),
                                        ),
                                    )
                                })
                        }))
                        .children(self.git_panel.diff_file.iter().map(|path| {
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .py_2()
                                .child(div().flex_1().min_w_0().truncate().child(
                                    crate::i18n::message!(
                                        language,
                                        "fileDiff",
                                        path = path.to_string_lossy().into_owned()
                                    ),
                                ))
                                .child(
                                    crate::ui::action_button("show-all-git-diffs")
                                        .label(crate::i18n::message!(language, "allFiles"))
                                        .small()
                                        .disabled(self.git_panel.mutating)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.filter_git_diff(None, window, cx)
                                        })),
                                )
                        }))
                        .children(
                            [
                                (
                                    crate::i18n::message!(language, "stagedFiles"),
                                    changes.staged.as_str(),
                                    changes.staged_truncated,
                                ),
                                (
                                    crate::i18n::message!(language, "unstagedFiles"),
                                    changes.unstaged.as_str(),
                                    changes.unstaged_truncated,
                                ),
                            ]
                            .into_iter()
                            .map(|(label, text, truncated)| {
                                div()
                                    .py_2()
                                    .child(div().child(label))
                                    .child(div().text_sm().font_family("monospace").child(
                                        if text.is_empty() {
                                            crate::i18n::message!(language, "noChanges")
                                        } else {
                                            text.to_owned()
                                        },
                                    ))
                                    .when(truncated, |preview| {
                                        preview.child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(colors(cx).muted))
                                                .child(crate::i18n::message!(
                                                    language,
                                                    "gitPreviewTruncated"
                                                )),
                                        )
                                    })
                            }),
                        ),
                })
        }))
    }
}

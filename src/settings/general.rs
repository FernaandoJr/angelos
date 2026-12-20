use super::{Input, Language, Workspace, choice, section, setting_row};
use crate::{
    accounts::AgentPermissionMode,
    i18n::{UiError, translate},
    theme::colors,
};
use gpui_kit::component::{
    Sizable,
    button::ButtonVariants,
    menu::{DropdownMenu, PopupMenuItem},
    tab::{Tab, TabBar},
};
use gpui_kit::{prelude::FluentBuilder, *};

impl Workspace {
    pub(super) fn permissions_settings(&self, cx: &Context<Self>) -> AnyElement {
        let language = Language::resolve(self.layout.language);
        section(translate(language, "permissions", None))
            .child(
                setting_row(
                    cx,
                    translate(language, "agentPermissionMode", None),
                    translate(language, "agentPermissionModeHelp", None),
                )
                .child(
                    TabBar::new("agent-permission-mode")
                        .segmented()
                        .last_empty_space(div())
                        .children(["agentPermissionAsk", "agentPermissionYolo"].map(|label| {
                            Tab::new()
                                .label(translate(language, label, None))
                                .cursor_pointer()
                        }))
                        .selected_index(usize::from(
                            self.layout.agent_permission_mode == AgentPermissionMode::Yolo,
                        ))
                        .on_click(cx.listener(|this, index: &usize, _, cx| {
                            let modes = [AgentPermissionMode::Ask, AgentPermissionMode::Yolo];
                            if let Some(&mode) = modes.get(*index)
                                && this.layout.agent_permission_mode != mode
                            {
                                this.layout.agent_permission_mode = mode;
                                this.persist(cx);
                                crate::diagnostics::event(
                                    "workspace.permissions.changed",
                                    serde_json::json!({"mode": mode}),
                                );
                            }
                        })),
                ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(colors(cx).muted))
                    .child(translate(language, "agentPermissionYoloHelp", None)),
            )
            .into_any_element()
    }

    pub(super) fn notification_settings(&self, cx: &Context<Self>) -> AnyElement {
        let language = Language::resolve(self.layout.language);
        section(crate::i18n::message!(language, "delegations"))
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "notifyDelegationDone"),
                    crate::i18n::message!(language, "notifyDelegationDoneHelp"),
                )
                .child(
                    choice(
                        language,
                        "notify-delegation-success",
                        self.layout.notify_delegation_success,
                    )
                    .accessibility_label(crate::i18n::message!(language, "notifyDelegationDone"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.layout.notify_delegation_success =
                            !this.layout.notify_delegation_success;
                        this.persist(cx);
                    })),
                ),
            )
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "notifyDelegationFailed"),
                    crate::i18n::message!(language, "notifyDelegationFailedHelp"),
                )
                .child(
                    choice(
                        language,
                        "notify-delegation-failure",
                        self.layout.notify_delegation_failure,
                    )
                    .accessibility_label(crate::i18n::message!(language, "notifyDelegationFailed"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.layout.notify_delegation_failure =
                            !this.layout.notify_delegation_failure;
                        this.persist(cx);
                    })),
                ),
            )
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "notifyApprovalPending"),
                    crate::i18n::message!(language, "notifyApprovalHelp"),
                )
                .child(
                    choice(
                        language,
                        "notify-approval",
                        self.layout.notify_approval_pending,
                    )
                    .accessibility_label(crate::i18n::message!(language, "notifyApprovalPending"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.layout.notify_approval_pending = !this.layout.notify_approval_pending;
                        this.persist(cx);
                    })),
                ),
            )
            .into_any_element()
    }

    pub(super) fn general_settings(&self, cx: &Context<Self>) -> AnyElement {
        let language = Language::resolve(self.layout.language);
        section(crate::i18n::message!(language, "startupAndProjects"))
            .when(cfg!(windows), |page| {
                page.child(
                    setting_row(
                        cx,
                        translate(language, "trayKeepRunning", None),
                        translate(language, "trayKeepRunningHelp", None),
                    )
                    .child(
                        gpui_kit::component::switch::Switch::new("keep-running-in-tray")
                            .small()
                            .accessibility_label(translate(language, "trayKeepRunning", None))
                            .checked(!self.layout.quit_on_close)
                            .on_change(cx.listener(|this, enabled: &bool, _, cx| {
                                this.layout.quit_on_close = !enabled;
                                this.persist(cx);
                            })),
                    ),
                )
            })
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "restoreTabs"),
                    crate::i18n::message!(language, "restoreTabsHelp"),
                )
                .child(
                    choice(
                        language,
                        "resume-tabs",
                        !self.layout.start_without_unpinned_tabs,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.layout.start_without_unpinned_tabs =
                            !this.layout.start_without_unpinned_tabs;
                        this.persist(cx);
                    })),
                ),
            )
            .children(
                [
                    crate::i18n::message!(language, "baseRef"),
                    crate::i18n::message!(language, "worktreeFolder"),
                    crate::i18n::message!(language, "branchPrefix"),
                ]
                .into_iter()
                .zip(&self.default_inputs)
                .map(|(label, input)| {
                    setting_row(
                        cx,
                        label.clone(),
                        crate::i18n::message!(language, "newWorkspaceDefault"),
                    )
                    .child(
                        div()
                            .w(crate::theme::ui_rem(245.))
                            .child(Input::new(input).aria_label(label)),
                    )
                }),
            )
            .child(
                div().flex().justify_end().child(
                    crate::ui::action_button("save-project-defaults")
                        .label(crate::i18n::message!(language, "saveDefaults"))
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_project_defaults(window, cx);
                        })),
                ),
            )
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "hideExternalWorktrees"),
                    crate::i18n::message!(language, "projectOverrideHelp"),
                )
                .child(
                    choice(
                        language,
                        "global-hide-external",
                        self.layout.project_defaults.hide_external.unwrap_or(false),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.layout.project_defaults.hide_external =
                            Some(!this.layout.project_defaults.hide_external.unwrap_or(false));
                        this.persist(cx);
                        for project in this.projects.clone() {
                            if this.expanded_projects.contains(&project.id) {
                                this.refresh_project(project, window, cx);
                            }
                        }
                    })),
                ),
            )
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "scanWorkspaces"),
                    crate::i18n::message!(language, "scanWorkspacesDefaultHelp"),
                )
                .child(
                    choice(language, "scan-workspaces", self.layout.scan_workspaces).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.layout.scan_workspaces = !this.layout.scan_workspaces;
                            this.schedule_workspace_scans(cx);
                            this.persist(cx);
                        }),
                    ),
                ),
            )
            .child(self.open_in_settings(cx))
            .into_any_element()
    }

    pub(super) fn shortcuts_settings(&self, cx: &Context<Self>) -> AnyElement {
        let language = Language::resolve(self.layout.language);
        section(translate(language, "keyboard", None))
            .children(
                [
                    ("toggleSettings", "Ctrl + ,"),
                    ("searchAgents", "Ctrl + K"),
                    ("toggleSidebar", "Ctrl + B"),
                    ("closeTab", "Ctrl + Shift + W"),
                    ("searchTerminal", "Ctrl + F"),
                    ("splitTerminalRight", "Ctrl + Shift + D"),
                    ("splitTerminalBelow", "Alt + Shift + D"),
                    ("switchTerminalFocus", "Ctrl + Shift + J"),
                    ("toggleTerminalExpansion", "Ctrl + Shift + M"),
                    ("createWorkspace", "Ctrl + N"),
                    ("previousWorkspace", "Ctrl + Shift + ↑"),
                    ("nextWorkspace", "Ctrl + Shift + ↓"),
                ]
                .into_iter()
                .map(|(label, binding)| {
                    let binding = binding
                        .split(" + ")
                        .map(|key| match key {
                            "Shift" => translate(language, "keyboardShift", None),
                            _ => key.to_owned(),
                        })
                        .collect::<Vec<_>>()
                        .join(" + ");
                    setting_row(cx, translate(language, label, None), "").child(
                        div()
                            .text_sm()
                            .text_color(rgb(colors(cx).muted))
                            .child(binding),
                    )
                }),
            )
            .into_any_element()
    }

    fn open_in_settings(&self, cx: &Context<Self>) -> Div {
        let language = Language::resolve(self.layout.language);
        let owner = cx.weak_entity();
        let installed = self.layout.open_in_apps.clone();
        let presets = [
            ("VS Code", if cfg!(windows) { "code.cmd" } else { "code" }),
            (
                "Cursor",
                if cfg!(windows) {
                    "cursor.cmd"
                } else {
                    "cursor"
                },
            ),
            ("Zed", "zed"),
        ];
        section(crate::i18n::message!(language, "openIn"))
            .mt_4()
            .child(
                div()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(colors(cx).border))
                    .bg(rgb(colors(cx).surface))
                    .p_3()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(crate::i18n::message!(language, "apps")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(colors(cx).muted))
                                            .child(crate::i18n::message!(language, "openInHelp")),
                                    ),
                            )
                            .child(
                                crate::ui::action_button("add-editor-app")
                                    .small()
                                    .label(crate::i18n::message!(language, "addApp"))
                                    .dropdown_menu_with_anchor(
                                        Anchor::TopRight,
                                        move |menu, _, _| {
                                            let menu = presets.into_iter().fold(
                                                menu,
                                                |menu, (name, command)| {
                                                    let owner = owner.clone();
                                                    let added = installed.iter().any(|app| {
                                                        app.command == std::path::Path::new(command)
                                                    });
                                                    menu.item(
                                                        PopupMenuItem::new(name)
                                                            .disabled(added)
                                                            .on_click(move |_, _, cx| {
                                                                let _ =
                                                                    owner.update(cx, |this, cx| {
                                                                        this.add_editor_app(
                                                                            name.into(),
                                                                            command.into(),
                                                                            cx,
                                                                        )
                                                                    });
                                                            }),
                                                    )
                                                },
                                            );
                                            let owner = owner.clone();
                                            menu.item(
                                                PopupMenuItem::new(crate::i18n::message!(
                                                    language,
                                                    "customApp"
                                                ))
                                                .on_click(move |_, window, cx| {
                                                    let _ = owner.update(cx, |this, cx| {
                                                        this.pick_editor_app(window, cx)
                                                    });
                                                }),
                                            )
                                        },
                                    ),
                            ),
                    )
                    .children(
                        self.layout
                            .open_in_apps
                            .iter()
                            .enumerate()
                            .map(|(index, app)| {
                                let command = app.command.clone();
                                setting_row(cx, app.name.clone(), app.command.display().to_string())
                                    .child(
                                        crate::ui::action_button(("remove-editor-app", index))
                                            .small()
                                            .ghost()
                                            .label(crate::i18n::message!(language, "remove"))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.layout
                                                    .open_in_apps
                                                    .retain(|app| app.command != command);
                                                this.persist(cx);
                                            })),
                                    )
                            }),
                    ),
            )
    }

    fn add_editor_app(
        &mut self,
        name: String,
        command: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) {
        if !self
            .layout
            .open_in_apps
            .iter()
            .any(|app| app.command == command)
        {
            self.layout
                .open_in_apps
                .push(crate::accounts::EditorApp { name, command });
            self.persist(cx);
        }
    }

    fn pick_editor_app(&mut self, window: &Window, cx: &mut Context<Self>) {
        let language = Language::resolve(self.layout.language);
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::i18n::message!(language, "chooseAppExecutable").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match picker.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let _ = this.update_in(cx, |this, _, cx| {
                        this.error = Some(UiError::with_arg(
                            "editorPickerFailed",
                            "detail",
                            error.to_string(),
                        ));
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(command) = paths.into_iter().next() else {
                return;
            };
            let name = command
                .file_stem()
                .unwrap_or(command.as_os_str())
                .to_string_lossy()
                .into_owned();
            let _ = this.update_in(cx, |this, _, cx| {
                this.error = None;
                this.add_editor_app(name, command, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

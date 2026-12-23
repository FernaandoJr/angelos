use super::{Input, Language, Workspace, choice, section, setting_row};
use crate::{accounts::AgentPermissionMode, i18n::translate, theme::colors};
use gpui_kit::component::{
    Sizable,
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
        type NotificationToggle = fn(&mut crate::accounts::WorkspaceState) -> &mut bool;
        let toggles: [(_, _, _, _, NotificationToggle); 3] = [
            (
                "notify-delegation-success",
                "notifyDelegationDone",
                "notifyDelegationDoneHelp",
                self.layout.notify_delegation_success,
                |layout| &mut layout.notify_delegation_success,
            ),
            (
                "notify-delegation-failure",
                "notifyDelegationFailed",
                "notifyDelegationFailedHelp",
                self.layout.notify_delegation_failure,
                |layout| &mut layout.notify_delegation_failure,
            ),
            (
                "notify-approval",
                "notifyApprovalPending",
                "notifyApprovalHelp",
                self.layout.notify_approval_pending,
                |layout| &mut layout.notify_approval_pending,
            ),
        ];
        section(translate(language, "delegations", None))
            .children(toggles.map(|(id, title, help, enabled, toggle)| {
                let title = translate(language, title, None);
                setting_row(cx, title.clone(), translate(language, help, None)).child(
                    choice(language, id, enabled)
                        .accessibility_label(title)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let enabled = toggle(&mut this.layout);
                            *enabled = !*enabled;
                            this.persist(cx);
                        })),
                )
            }))
            .into_any_element()
    }

    pub(super) fn general_settings(&self, cx: &Context<Self>) -> AnyElement {
        let language = Language::resolve(self.layout.language);
        section(crate::i18n::message!(language, "startupAndProjects"))
            .child(
                setting_row(
                    cx,
                    translate(language, "onboardingReplay", None),
                    translate(language, "onboardingReplayDetail", None),
                )
                .child(
                    crate::ui::action_button("replay-welcome")
                        .outline()
                        .label(translate(language, "onboardingReplay", None))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.replay_onboarding(window, cx)),
                        ),
                ),
            )
            .child(
                setting_row(
                    cx,
                    translate(language, "onboardingReduceMotion", None),
                    translate(language, "onboardingReduceMotionDetail", None),
                )
                .child(
                    gpui_kit::component::switch::Switch::new("onboarding-reduce-motion")
                        .small()
                        .accessibility_label(translate(language, "onboardingReduceMotion", None))
                        .checked(self.layout.onboarding_motion == Some(false))
                        .on_change(cx.listener(|this, reduced: &bool, _, cx| {
                            this.set_onboarding_motion(!*reduced, cx)
                        })),
                ),
            )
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
}

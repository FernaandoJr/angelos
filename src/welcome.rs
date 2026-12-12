use gpui_icons::LucideIcon;
use gpui_kit::{component::Icon, prelude::FluentBuilder, *};

use crate::{diagnostics, workspace::Workspace};

const BACKGROUND: u32 = 0x0f1115;
const TILE: u32 = 0x14181f;
const BUTTON: u32 = 0x1f222b;
const OUTLINE: u32 = 0x313744;
const FOREGROUND: u32 = 0xf1f4fa;
const SECONDARY: u32 = 0xb4bfd2;

pub(crate) fn workspace_shortcut(key: &Keystroke) -> bool {
    let m = key.modifiers;
    m.control
        && !m.alt
        && !m.platform
        && matches!(
            (m.shift, key.key.as_str()),
            (false, "n") | (true, "up" | "down" | "w")
        )
}

fn shortcut(label: &'static str, direction: Option<LucideIcon>) -> Div {
    let cap = || {
        div()
            .h(px(20.))
            .min_w(px(21.))
            .px(px(5.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(OUTLINE))
            .bg(rgb(BUTTON))
            .text_size(px(11.))
            .text_color(rgb(SECONDARY))
    };
    let plus = || {
        div()
            .text_size(px(11.))
            .text_color(rgb(SECONDARY))
            .child("+")
    };
    div()
        .flex()
        .items_center()
        .justify_between()
        .w_full()
        .text_size(px(13.))
        .text_color(rgb(SECONDARY))
        .child(label)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(cap().child("Ctrl"))
                .child(plus())
                .when_some(direction, |row, arrow| {
                    row.child(
                        cap().child(
                            Icon::default()
                                .path(LucideIcon::ArrowBigUp.asset_path())
                                .size(px(13.)),
                        ),
                    )
                    .child(plus())
                    .child(cap().child(Icon::default().path(arrow.asset_path()).size(px(13.))))
                })
                .when(direction.is_none(), |row| row.child(cap().child("N"))),
        )
}

fn welcome_button(id: &'static str, icon: LucideIcon, text: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(36.))
        .px(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .cursor_pointer()
        .rounded(px(7.))
        .border_1()
        .border_color(rgb(OUTLINE))
        .bg(rgb(BUTTON))
        .hover(|button| button.bg(rgb(0x292e39)))
        .active(|button| button.bg(rgb(0x353b48)))
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(Icon::default().path(icon.asset_path()).size(px(14.)))
        .child(text)
}

impl Workspace {
    pub(crate) fn welcome(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .id("welcome")
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(FOREGROUND))
            .child(
                div()
                    .min_h_full()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .py(px(18.))
                    .px(px(10.))
                    .child(
                        div()
                            .size(px(73.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(16.))
                            .border_1()
                            .border_color(rgb(OUTLINE))
                            .bg(rgb(TILE))
                            .shadow_lg()
                            .child(
                                Icon::default()
                                    .path(LucideIcon::Feather.asset_path())
                                    .size(px(40.)),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(12.))
                            .text_size(px(34.))
                            .line_height(px(41.))
                            .font_weight(FontWeight::BOLD)
                            .child("ANGELOS"),
                    )
                    .child(
                        div()
                            .mt(px(12.))
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .text_color(rgb(SECONDARY))
                            .text_center()
                            .child("Selecione um workspace na barra lateral para começar."),
                    )
                    .child(
                        div()
                            .mt(px(13.))
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .gap(px(9.))
                            .child(
                                welcome_button(
                                    "welcome-add",
                                    LucideIcon::FolderPlus,
                                    "Adicionar projeto",
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        diagnostics::event(
                                            "welcome.add_project",
                                            serde_json::json!({}),
                                        );
                                        this.register_project(window, cx);
                                    },
                                )),
                            )
                            .child(
                                welcome_button(
                                    "welcome-create",
                                    LucideIcon::GitBranchPlus,
                                    "Criar workspace",
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| this.create_from_selection(window, cx),
                                )),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(36.))
                            .w(px(290.))
                            .max_w_full()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(shortcut("Criar workspace", None))
                            .child(shortcut("Workspace anterior", Some(LucideIcon::ArrowUp)))
                            .child(shortcut("Próximo workspace", Some(LucideIcon::ArrowDown))),
                    ),
            )
    }

    pub(crate) fn create_from_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self
            .projects
            .iter()
            .find(|project| Some(project.id) == self.selected_project)
            .or_else(|| self.projects.first())
            .cloned();
        diagnostics::event(
            "workspace.create_requested",
            serde_json::json!({"project":target.as_ref().map(|p| p.id)}),
        );
        if let Some(project) = target {
            self.begin_project_worktree(project, window, cx);
        } else {
            self.pick_repository(true, window, cx);
        }
    }

    pub(crate) fn move_workspace(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut choices = Vec::new();
        for project in &self.projects {
            match self.project_checkouts.get(&project.id) {
                Some(Ok(rows)) => choices.extend(
                    rows.iter()
                        .filter(|row| !row.bare && !row.prunable)
                        .map(|row| (project, row.path.clone())),
                ),
                None => choices.push((project, project.primary_checkout.clone())),
                Some(Err(_)) => {}
            }
        }
        let current = choices.iter().position(|(project, path)| {
            Some(project.id) == self.selected_project
                && self
                    .layout
                    .selected_checkout
                    .as_ref()
                    .is_some_and(|selected| {
                        path == selected
                            || path
                                .to_str()
                                .is_some_and(|path| crate::live::same_recorded_path(path, selected))
                    })
        });
        if let Some(index) = adjacent(choices.len(), current, forward) {
            let (project, path) = choices.swap_remove(index);
            diagnostics::event(
                "workspace.navigate",
                serde_json::json!({"project":project.id, "forward":forward}),
            );
            let project = project.clone();
            if !self.project_checkouts.contains_key(&project.id) {
                self.refresh_project(project.clone(), window, cx);
            }
            self.open_checkout_terminal(project, path, window, cx);
        }
    }
}

fn adjacent(len: usize, current: Option<usize>, forward: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match (current, forward) {
        (None, true) => 0,
        (None | Some(0), false) => len - 1,
        (Some(index), true) => (index + 1) % len,
        (Some(index), false) => index - 1,
    })
}

#[cfg(test)]
mod tests {
    use super::{Keystroke, adjacent, workspace_shortcut};

    #[test]
    fn workspace_navigation_wraps_in_sidebar_order() {
        assert_eq!(adjacent(0, None, true), None);
        assert_eq!(adjacent(3, None, true), Some(0));
        assert_eq!(adjacent(3, None, false), Some(2));
        assert_eq!(adjacent(3, Some(0), false), Some(2));
        assert_eq!(adjacent(3, Some(2), true), Some(0));
        assert_eq!(adjacent(3, Some(1), false), Some(0));
        assert_eq!(adjacent(3, Some(1), true), Some(2));
    }

    #[test]
    fn terminal_keeps_text_and_altgr_input() {
        for shortcut in ["ctrl-n", "ctrl-shift-up", "ctrl-shift-down"] {
            assert!(workspace_shortcut(&Keystroke::parse(shortcut).unwrap()));
        }
        for chord in ["n", "ctrl-alt-n", "ctrl-c", "shift-up", "ctrl-shift-v"] {
            assert!(!workspace_shortcut(&Keystroke::parse(chord).unwrap()));
        }
    }
}

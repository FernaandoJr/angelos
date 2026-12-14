use gpui_icons::LucideIcon;
use gpui_kit::{component::Icon, prelude::FluentBuilder, *};

use crate::{diagnostics, workspace::Workspace};
use crate::i18n::{Language, translate};

use crate::theme::colors;

pub(crate) fn zoom_step(key: &Keystroke) -> Option<i8> {
    let m = key.modifiers;
    if !m.control || m.alt || m.platform {
        return None;
    }
    match key.key.as_str() {
        "+" | "=" | "add" | "numpadadd" => Some(1),
        "-" | "subtract" | "numpadsubtract" if !m.shift => Some(-1),
        "0" | "numpad0" if !m.shift => Some(0),
        _ => None,
    }
}

pub(crate) fn workspace_shortcut(key: &Keystroke) -> bool {
    if zoom_step(key).is_some() {
        return true;
    }
    let m = key.modifiers;
    !m.platform
        && ((m.control
            && !m.alt
            && matches!(
                (m.shift, key.key.as_str()),
                (false, "n" | "f") | (true, "up" | "down" | "w" | "d" | "j" | "m")
            ))
            || (!m.control && m.alt && m.shift && key.key == "d"))
}

fn shortcut(cx: &App, label: String, direction: Option<LucideIcon>) -> Div {
    let cap = || {
        div()
            .h(crate::theme::ui_rem(20.))
            .min_w(crate::theme::ui_rem(21.))
            .px(crate::theme::ui_rem(5.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(crate::theme::ui_rem(4.))
            .border_1()
            .border_color(rgb(colors(cx).border))
            .bg(rgb(colors(cx).surface))
            .text_size(crate::theme::ui_rem(11.))
            .text_color(rgb(colors(cx).muted))
    };
    let plus = || {
        div()
            .text_size(crate::theme::ui_rem(11.))
            .text_color(rgb(colors(cx).muted))
            .child("+")
    };
    div()
        .flex()
        .items_center()
        .justify_between()
        .w_full()
        .text_size(crate::theme::ui_rem(13.))
        .text_color(rgb(colors(cx).muted))
        .child(label)
        .child(
            div()
                .flex()
                .items_center()
                .gap(crate::theme::ui_rem(6.))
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

fn welcome_button(cx: &App, id: &'static str, icon: LucideIcon, text: String) -> Stateful<Div> {
    div()
        .id(id)
        .h(crate::theme::ui_rem(36.))
        .px(crate::theme::ui_rem(14.))
        .flex()
        .items_center()
        .justify_center()
        .gap(crate::theme::ui_rem(6.))
        .cursor_pointer()
        .rounded(crate::theme::ui_rem(7.))
        .border_1()
        .border_color(rgb(colors(cx).border))
        .bg(rgb(colors(cx).surface))
        .hover(|button| button.bg(rgb(colors(cx).hover)))
        .active(|button| button.bg(rgb(colors(cx).selected)))
        .text_size(crate::theme::ui_rem(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(Icon::default().path(icon.asset_path()).size(px(14.)))
        .child(text)
}

impl Workspace {
    pub(crate) fn welcome(&self, cx: &Context<Self>) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
        div()
            .id("welcome")
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .bg(rgb(colors(cx).canvas))
            .text_color(rgb(colors(cx).text))
            .child(
                div()
                    .min_h_full()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .p(crate::theme::spacing::PAGE_INSET)
                    .child(
                        div()
                            .size(px(73.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(crate::theme::ui_rem(16.))
                            .border_1()
                            .border_color(rgb(colors(cx).border))
                            .bg(rgb(colors(cx).chrome))
                            .shadow(crate::theme::Shadow::Lg.layers(cx))
                            .child(
                                Icon::default()
                                    .path(LucideIcon::Feather.asset_path())
                                    .size(px(40.)),
                            ),
                    )
                    .child(
                        div()
                            .mt(crate::theme::ui_rem(12.))
                            .text_size(crate::theme::ui_rem(34.))
                            .line_height(px(41.))
                            .font_weight(FontWeight::BOLD)
                            .child("ANGELOS"),
                    )
                    .child(
                        div()
                            .mt(crate::theme::ui_rem(12.))
                            .text_size(crate::theme::ui_rem(13.))
                            .line_height(px(20.))
                            .text_color(rgb(colors(cx).muted))
                            .text_center()
                            .child(translate(language, "selectWorkspaceToStart", None)),
                    )
                    .child(
                        div()
                            .mt(crate::theme::ui_rem(13.))
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .gap(crate::theme::ui_rem(9.))
                            .child(
                                welcome_button(
                                    cx,
                                    "welcome-add",
                                    LucideIcon::FolderPlus,
                                    translate(language, "addProject", None),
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
                                    cx,
                                    "welcome-create",
                                    LucideIcon::GitBranchPlus,
                                    translate(language, "createWorkspace", None),
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| this.create_from_selection(window, cx),
                                )),
                            ),
                    )
                    .child(
                        div()
                            .mt(crate::theme::ui_rem(36.))
                            .w(crate::theme::ui_rem(290.))
                            .max_w_full()
                            .flex()
                            .flex_col()
                            .gap(crate::theme::ui_rem(8.))
                            .child(shortcut(cx, translate(language, "createWorkspace", None), None))
                            .child(shortcut(cx, translate(language, "previousWorkspace", None), Some(LucideIcon::ArrowUp)))
                            .child(shortcut(cx, translate(language, "nextWorkspace", None), Some(LucideIcon::ArrowDown))),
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
    use super::{Keystroke, adjacent, workspace_shortcut, zoom_step};

    #[test]
    fn zoom_chords_route_without_consuming_altgr_or_plain_text() {
        for (chord, step) in [
            ("ctrl-=", 1),
            ("ctrl-shift-=", 1),
            ("ctrl--", -1),
            ("ctrl-0", 0),
        ] {
            let key = Keystroke::parse(chord).unwrap();
            assert_eq!(zoom_step(&key), Some(step), "{chord}");
            assert!(workspace_shortcut(&key));
        }
        for chord in ["=", "ctrl-alt-=", "ctrl-shift-0"] {
            let key = Keystroke::parse(chord).unwrap();
            assert_eq!(zoom_step(&key), None, "{chord}");
        }
    }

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

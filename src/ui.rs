mod account_rotation;
mod chrome;
mod git_panel;
mod project_sidebar;
mod provider_settings;
mod tabs;
mod terminal;

use crate::i18n::{Language, message};
use gpui_icons::LucideIcon;
use gpui_kit::component::{
    Disableable, FocusableExt, Icon, Selectable, Sizable, TitleBar, WindowExt,
    accordion::Accordion,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    checkbox::Checkbox,
    form::{Form, field, v_form},
    input::{Input, InputState},
    list::ListItem,
    menu::{ContextMenuExt, DropdownMenu, PopupMenuItem},
    spinner::Spinner,
    tooltip::Tooltip,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::accounts::{Account, AccountId};
use crate::automatic_window;
use crate::live::TurnStatus;
use crate::provider::ProviderId;
use crate::settings::SettingsPage;
use crate::updates::{UpdateCheck, UpdateCheckSource};
use crate::workspace::{
    AgentState, CloseTab, CreateWorkspace, ExpandTerminal, FindTerminal, FocusOtherTerminal,
    NextWorkspace, PreviousWorkspace, SearchAgents, ShowAccounts, SplitDirection,
    SplitTerminalDown, SplitTerminalRight, Tab, ToggleSidebar, Workspace,
};

use crate::theme::{colors, spacing};

const RAIL_WIDTH: Rems = rems(2.5);
const PROFILE_MENU_INSET: Rems = rems(0.75);
const MENU_ICON_COLUMN: Rems = rems(1.);

fn navigation_rail(cx: &App, id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .w(RAIL_WIDTH)
        .flex_shrink_0()
        .flex()
        .flex_col()
        .items_center()
        .p(spacing::CONTROL_INSET)
        .bg(rgb(colors(cx).chrome))
        .border_color(rgb(colors(cx).border))
}

fn rail_button(id: &'static str, icon: LucideIcon, label: impl Into<SharedString>) -> Button {
    icon_control(id, icon, label)
        .w_full()
        .h(rems(2.))
        .p_0()
        .items_center()
        .justify_center()
}

#[derive(Clone)]
struct SidebarDrag;

impl Render for SidebarDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[derive(Clone)]
struct TerminalDivider;

impl Render for TerminalDivider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(px(16. * f32::from(self.ui_zoom()) / 100.));
        self.sync_project_dialog(window, cx);
        let compact = if window.viewport_size().width
            < crate::theme::ui_rem(720.).to_pixels(window.rem_size())
        {
            !self.narrow_sidebar_open
        } else {
            self.layout.sidebar_collapsed
        };
        if let Some(page) = self.settings_page {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(rgb(colors(cx).chrome))
                .text_color(rgb(colors(cx).text))
                .child(self.title_bar(window, compact, cx))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .child(self.app_rail(compact, cx))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .when(self.onboarding_open(), |settings| {
                                    settings.child(
                                        div().px_4().py_2().child(
                                            action_button("return-to-onboarding")
                                                .outline()
                                                .label(crate::i18n::message!(
                                                    Language::resolve(self.layout.language),
                                                    "onboardingReturn"
                                                ))
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.return_to_onboarding(window, cx)
                                                })),
                                        ),
                                    )
                                })
                                .child(self.settings_view(page, cx)),
                        ),
                )
                .child(self.status_bar(cx))
                .into_any_element();
        }
        if let Some(onboarding) = self.onboarding_surface(window, cx) {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(rgb(colors(cx).chrome))
                .text_color(rgb(colors(cx).text))
                .child(self.title_bar(window, compact, cx))
                .child(onboarding)
                .into_any_element();
        }
        let workspace = div()
            .key_context("Angelos")
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &gpui_terminal::OpenLinkSettings, window, cx| {
                    this.show_settings_page(crate::settings::SettingsPage::Terminal, window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &SplitTerminalRight, window, cx| {
                this.open_split_terminal(SplitDirection::Right, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SplitTerminalDown, window, cx| {
                this.open_split_terminal(SplitDirection::Down, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusOtherTerminal, window, cx| {
                this.change_split_focus(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ExpandTerminal, window, cx| {
                this.toggle_expanded_terminal(window, cx)
            }))
            .on_action(cx.listener(|this, _: &FindTerminal, window, cx| {
                this.open_terminal_search(window, cx)
            }))
            .on_action(cx.listener(|this, _: &CreateWorkspace, window, cx| {
                this.create_from_selection(window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousWorkspace, window, cx| {
                this.move_workspace(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextWorkspace, window, cx| {
                this.move_workspace(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                if let Some(tab) = this.active.clone() {
                    this.close(tab, window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &SearchAgents, window, cx| this.focus_search(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleSidebar, window, cx| this.toggle_sidebar(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ShowAccounts, window, cx| this.settings(window, cx)))
            .flex()
            .size_full()
            .bg(rgb(colors(cx).canvas))
            .text_color(rgb(colors(cx).text))
            .on_drag_move::<SidebarDrag>(cx.listener(
                |this, event: &DragMoveEvent<SidebarDrag>, window, cx| {
                    let scale = f32::from(this.ui_zoom()) / 100.;
                    let max =
                        (window.viewport_size().width.as_f32() / scale - 510.).clamp(200., 360.);
                    let rail_width = RAIL_WIDTH.to_pixels(window.rem_size()).as_f32();
                    this.layout.sidebar_width = Some(
                        ((event.event.position.x.as_f32() - rail_width) / scale).clamp(200., max),
                    );
                    cx.notify();
                },
            ))
            .on_drop(cx.listener(|this, _: &SidebarDrag, _, cx| this.persist(cx)))
            .child(self.app_rail(compact, cx))
            .when(!compact, |root| {
                root.child(self.sidebar(window, cx)).child(
                    div()
                        .id("sidebar-resize")
                        .w(crate::theme::ui_rem(4.))
                        .flex_shrink_0()
                        .cursor_col_resize()
                        .on_drag(SidebarDrag, |drag, _, _, cx| cx.new(|_| drag.clone())),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .children(self.error.iter().filter(|_| !self.project_dialog_open).map(
                        |error| {
                            div()
                                .p(spacing::SIDEBAR_INSET)
                                .text_sm()
                                .text_color(rgb(colors(cx).error))
                                .child(error.localized(Language::resolve(self.layout.language)))
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .child(self.active_content(cx)),
                    ),
            )
            .when(
                self.selected_project_has_git() && self.git_panel.preview.is_some(),
                |root| root.child(self.git_sidebar(compact, cx)),
            );
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(colors(cx).chrome))
            .text_color(rgb(colors(cx).text))
            .child(self.title_bar(window, compact, cx))
            .child(div().flex_1().min_h_0().child(workspace))
            .child(self.status_bar(cx))
            .children(self.onboarding_handoff(window))
            .into_any_element()
    }
}

impl Workspace {
    fn status_bar(&self, cx: &Context<Self>) -> Div {
        div()
            .h(crate::theme::ui_rem(24.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .p(spacing::CONTROL_INSET)
            .border_t_1()
            .border_color(rgb(colors(cx).border))
            .bg(rgb(colors(cx).chrome))
            .child(
                div()
                    .h_full()
                    .children((!self.layout.hide_usage_bar).then(|| self.usage_bar(cx))),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(rgb(colors(cx).muted))
                    .child(concat!("v", env!("CARGO_PKG_VERSION"))),
            )
    }

    fn selected_project_has_git(&self) -> bool {
        self.projects
            .iter()
            .any(|project| Some(project.id) == self.selected_project && project.has_git())
    }

    fn close_git_sidebar(&mut self, cx: &mut Context<Self>) {
        self.git_panel.preview = None;
        self.git_panel.diff_file = None;
        self.git_panel.open = false;
        self.persist(cx);
    }

    fn git_sidebar(&self, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        div()
            .w(crate::theme::ui_rem(if compact { 275. } else { 344. }))
            .flex_shrink_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(colors(cx).chrome))
            .border_l_1()
            .border_color(rgb(colors(cx).border))
            .child(
                div()
                    .min_h(crate::theme::ui_rem(36.))
                    .p(spacing::SIDEBAR_INSET)
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(colors(cx).border))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::default()
                                    .path(LucideIcon::GitBranch.asset_path())
                                    .size(px(14.)),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(crate::i18n::message!(language, "sourceControl")),
                            ),
                    )
                    .child(
                        icon_control(
                            "close-git-sidebar",
                            LucideIcon::PanelRightClose,
                            crate::i18n::message!(language, "collapseGitPanel"),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_git_sidebar(cx);
                        })),
                    ),
            )
            .child(
                div()
                    .id("git-sidebar-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.git_panel_content(cx)),
            )
    }
}

fn profile_menu_action(
    label: impl Into<SharedString>,
    icon: LucideIcon,
    enabled: bool,
    external: bool,
) -> PopupMenuItem {
    let label = label.into();
    let accessibility_label = label.clone();
    PopupMenuItem::element(move |_, cx| {
        div()
            .flex()
            .flex_1()
            .items_center()
            .gap_2()
            .when(enabled, |row| {
                row.child(div().absolute().inset_0().cursor_pointer())
            })
            .child(div().flex_1().child(label.clone()))
            .when(external, |row| {
                row.child(
                    Icon::default()
                        .path(LucideIcon::ExternalLink.asset_path())
                        .text_color(rgb(colors(cx).muted))
                        .xsmall(),
                )
            })
    })
    .accessibility_label(accessibility_label)
    .icon(Icon::default().path(icon.asset_path()))
    .disabled(!enabled)
}

fn profile_avatar(cx: &App, name: &str, photo: Option<std::sync::Arc<Image>>, size: Rems) -> Div {
    let avatar = div()
        .size(size)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .overflow_hidden()
        .bg(rgb(colors(cx).selected))
        .text_color(rgb(colors(cx).text));
    match photo {
        Some(photo) => avatar.child(
            img(photo)
                .size_full()
                .rounded_full()
                .object_fit(ObjectFit::Cover),
        ),
        None => {
            let initial: String = name
                .trim()
                .chars()
                .next()
                .unwrap_or('A')
                .to_uppercase()
                .collect();
            avatar
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .child(initial)
        }
    }
}

pub(crate) fn provider_icon(cx: &App, provider: &ProviderId) -> Div {
    provider_mark(
        cx,
        Some(provider),
        crate::theme::ui_rem(18.),
        LucideIcon::Bot,
    )
}

pub(crate) fn provider_mark(
    cx: &App,
    provider: Option<&ProviderId>,
    size: Rems,
    fallback: LucideIcon,
) -> Div {
    let metadata = provider
        .and_then(|provider| crate::provider::registry().resolve(provider).ok())
        .map(|adapter| adapter.metadata());
    let mark = match metadata {
        Some(metadata) if metadata.icon_bytes.is_some() => {
            let light = crate::theme::appearance(cx) == crate::theme::Appearance::Light;
            crate::assets::provider_logo(metadata.icon_path, size, light).into_any_element()
        }
        metadata => Icon::default()
            .path(metadata.map_or(fallback.asset_path(), |metadata| metadata.icon_path))
            .size(size)
            .into_any_element(),
    };
    div()
        .size(size)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(mark)
}

fn provider_title(
    cx: &App,
    provider: &ProviderId,
    status: TurnStatus,
    title: impl IntoElement,
) -> Div {
    let indicator = match status {
        TurnStatus::Working => Some(
            Spinner::new()
                .icon(Icon::default().path(LucideIcon::LoaderCircle.asset_path()))
                .color(rgb(colors(cx).warning).into())
                .xsmall()
                .into_any_element(),
        ),
        TurnStatus::Completed => Some(
            Icon::default()
                .path(LucideIcon::CircleCheck.asset_path())
                .text_color(rgb(colors(cx).success))
                .xsmall()
                .into_any_element(),
        ),
        TurnStatus::Idle => None,
    };
    div()
        .flex()
        .items_center()
        .justify_start()
        .min_w_0()
        .gap_1p5()
        .children(indicator.map(|icon| div().flex().items_center().flex_shrink_0().child(icon)))
        .child(provider_icon(cx, provider))
        .child(title)
}

fn control(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    action_button(id).label(label).ghost().small()
}

fn message(cx: &App, text: impl Into<SharedString>) -> Div {
    div()
        .p_6()
        .flex()
        .flex_col()
        .items_start()
        .gap_3()
        .text_color(rgb(colors(cx).muted))
        .child(text.into())
}

pub(crate) fn icon_control(
    id: impl Into<ElementId>,
    icon: LucideIcon,
    label: impl Into<SharedString>,
) -> Button {
    action_button(id)
        .icon(Icon::default().path(icon.asset_path()))
        .accessibility_label(label)
        .ghost()
        .small()
}

pub(crate) fn info_tooltip(
    cx: &App,
    id: &'static str,
    explanation: impl Into<SharedString>,
) -> Stateful<Div> {
    let explanation = explanation.into();
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(crate::theme::ui_rem(16.))
        .flex_shrink_0()
        .child(
            Icon::default()
                .path(LucideIcon::Info.asset_path())
                .size(crate::theme::ui_rem(12.))
                .text_color(rgb(colors(cx).muted)),
        )
        .tooltip(move |window, cx| {
            let explanation = explanation.clone();
            Tooltip::element(move |_, _| {
                div()
                    .max_w(crate::theme::ui_rem(240.))
                    .whitespace_normal()
                    .child(explanation.clone())
            })
            .build(window, cx)
        })
}

pub(crate) fn action_button(id: impl Into<ElementId>) -> Button {
    Button::new(id).cursor_pointer()
}

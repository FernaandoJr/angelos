mod account_rotation;
mod git_panel;
mod project_sidebar;
mod provider_settings;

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
                                .child(self.settings_view(page, cx)),
                        ),
                )
                .child(self.status_bar(cx))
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
            .when(self.git_panel.preview.is_some(), |root| {
                root.child(self.git_sidebar(compact, cx))
            });
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(colors(cx).chrome))
            .text_color(rgb(colors(cx).text))
            .child(self.title_bar(window, compact, cx))
            .child(div().flex_1().min_h_0().child(workspace))
            .child(self.status_bar(cx))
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

    fn title_bar(&self, window: &Window, compact: bool, cx: &Context<Self>) -> Div {
        let language = Language::resolve(self.layout.language);
        let sidebar_width = crate::theme::ui_rem(self.layout.sidebar_width.unwrap_or(248.));
        let tab_start = if compact || self.settings_page.is_some() {
            RAIL_WIDTH
        } else {
            rems(RAIL_WIDTH.0 + sidebar_width.0) + crate::theme::ui_rem(4.)
        };
        let title_bar = TitleBar::new()
            .on_close_window(|_, window, _cx| {
                #[cfg(windows)]
                if crate::tray::hide_on_close(window, _cx) {
                    return;
                }
                window.remove_window();
            })
            .flex_shrink_0()
            .when(!cfg!(target_os = "macos"), |bar| bar.pl_0())
            .bg(rgb(colors(cx).chrome))
            .border_b_0()
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .flex_1()
                    .w(px(0.))
                    .min_w_0()
                    .h_full()
                    .child(
                        div()
                            .w(RAIL_WIDTH)
                            .h_full()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .border_r_1()
                            .border_color(rgb(colors(cx).border))
                            .child(crate::app_icon::preview(
                                crate::app_icon::selected(self.layout.app_icon),
                                crate::theme::ui_rem(24.),
                            )),
                    )
                    .when(self.settings_page.is_none(), |bar| {
                        bar.when(!compact, |bar| {
                            bar.child(
                                div()
                                    .w(sidebar_width)
                                    .h_full()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .border_r_1()
                                    .border_color(rgb(colors(cx).border))
                                    .px_2()
                                    .children(
                                        [
                                            (
                                                false,
                                                LucideIcon::ArrowLeft,
                                                message!(language, "navigationBack"),
                                            ),
                                            (
                                                true,
                                                LucideIcon::ArrowRight,
                                                message!(language, "navigationForward"),
                                            ),
                                        ]
                                        .into_iter()
                                        .map(
                                            |(forward, icon, label)| {
                                                div().occlude().child(
                                                    icon_control(
                                                        ("tab-history", usize::from(forward)),
                                                        icon,
                                                        label.clone(),
                                                    )
                                                    .tooltip(label)
                                                    .disabled(
                                                        self.tab_history_index(forward).is_none(),
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.navigate_tab_history(
                                                                forward, window, cx,
                                                            );
                                                        },
                                                    )),
                                                )
                                            },
                                        ),
                                    ),
                            )
                            .child(div().w(crate::theme::ui_rem(4.)).flex_shrink_0())
                        })
                        .child(self.tab_bar(window, cx))
                        .child(div().w(crate::theme::ui_rem(32.)).h_full().flex_shrink_0())
                        .child(div().flex_shrink_0().occlude().child(self.git_toggle(cx)))
                    }),
            );
        div().relative().flex_shrink_0().child(title_bar).child(
            div()
                .absolute()
                .left(tab_start)
                .right_0()
                .bottom_0()
                .h(px(1.))
                .bg(rgb(colors(cx).border)),
        )
    }

    pub(crate) fn local_profile_avatar(&self, cx: &App, size: Rems) -> Div {
        profile_avatar(
            cx,
            &self.layout.local_profile_name,
            self.local_profile_photo.clone(),
            size,
        )
    }

    fn app_rail(&self, collapsed: bool, cx: &Context<Self>) -> impl IntoElement {
        let name = self.layout.local_profile_name.clone();
        let email = self.layout.local_profile_email.clone();
        let checking_updates = matches!(self.update_check, UpdateCheck::Checking);
        let language = crate::i18n::Language::resolve(self.layout.language);
        let photo = self.local_profile_photo.clone();
        let target = cx.weak_entity();
        let profiles = action_button("rail-profiles")
            .custom(ButtonCustomVariant::new(cx))
            .small()
            .compact()
            .p_0()
            .size(rems(1.5))
            .rounded_full()
            .items_center()
            .justify_center()
            .accessibility_label(crate::i18n::message!(language, "profile"))
            .child(self.local_profile_avatar(cx, rems(1.5)))
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, window, _| {
                let name = name.clone();
                let email = email.clone();
                let photo = photo.clone();
                let mut menu = menu
                    .max_w(rems(17.).to_pixels(window.rem_size()))
                    .item(
                        PopupMenuItem::element(move |_, cx| {
                            div()
                                .flex()
                                .items_center()
                                .gap(PROFILE_MENU_INSET)
                                // The header starts in the icon column reserved by PopupMenu.
                                .ml(-MENU_ICON_COLUMN)
                                .py_1()
                                .child(profile_avatar(cx, &name, photo.clone(), rems(1.75)))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(if name.is_empty() {
                                                    "Angelos".to_owned()
                                                } else {
                                                    name.clone()
                                                }),
                                        )
                                        .when(!email.is_empty(), |header| {
                                            header.child(
                                                div()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(rgb(colors(cx).muted))
                                                    .child(email.clone()),
                                            )
                                        }),
                                )
                        })
                        .disabled(true),
                    )
                    .separator();
                for (label, icon, page) in [
                    (
                        crate::i18n::message!(language, "settings"),
                        LucideIcon::Settings,
                        SettingsPage::General,
                    ),
                    (
                        crate::i18n::message!(language, "keyboardShortcuts"),
                        LucideIcon::Keyboard,
                        SettingsPage::Shortcuts,
                    ),
                ] {
                    let target = target.clone();
                    menu = menu.item(profile_menu_action(label, icon, true, false).on_click(
                        move |_, window, cx| {
                            let _ = target
                                .update(cx, |this, cx| this.show_settings_page(page, window, cx));
                        },
                    ));
                    if page == SettingsPage::General {
                        menu = menu.separator();
                    }
                }
                let updates = target.clone();
                let restart = target.clone();
                let menu = menu.item(
                    PopupMenuItem::new(crate::i18n::message!(language, "onboarding"))
                        .icon(Icon::default().path(LucideIcon::Map.asset_path()))
                        .disabled(true),
                );
                let menu = [
                    (
                        crate::i18n::message!(language, "changelog"),
                        LucideIcon::ScrollText,
                        "https://github.com/FernaandoJr/angelos/releases",
                    ),
                    (
                        crate::i18n::message!(language, "documentation"),
                        LucideIcon::BookOpen,
                        "https://github.com/FernaandoJr/angelos/tree/main/docs",
                    ),
                    (
                        "GitHub".to_owned(),
                        LucideIcon::GitBranch,
                        "https://github.com/FernaandoJr/angelos",
                    ),
                ]
                .into_iter()
                .fold(menu, |menu, (label, icon, url)| {
                    menu.item(
                        profile_menu_action(label, icon, true, true)
                            .on_click(move |_, _, cx| cx.open_url(url)),
                    )
                });
                menu.separator()
                    .item(
                        profile_menu_action(
                            crate::i18n::translate(
                                language,
                                if checking_updates {
                                    "checkingForUpdates"
                                } else {
                                    "checkForUpdates"
                                },
                                None,
                            ),
                            LucideIcon::RefreshCw,
                            !checking_updates,
                            false,
                        )
                        .on_click(move |_, window, cx| {
                            let _ = updates.update(cx, |this, cx| {
                                this.check_updates(UpdateCheckSource::ProfileMenu, window, cx);
                            });
                        }),
                    )
                    .item(
                        profile_menu_action(
                            crate::i18n::message!(language, "restartApp"),
                            LucideIcon::RotateCw,
                            true,
                            false,
                        )
                        .on_click(move |_, window, cx| {
                            let _ = restart.update(cx, |this, cx| {
                                this.persist(cx);
                                crate::diagnostics::event(
                                    "workspace.restart",
                                    serde_json::json!({}),
                                );
                            });
                            window.defer(cx, |_, cx| cx.restart());
                        }),
                    )
            });
        navigation_rail(cx, "app-rail")
            .justify_between()
            .border_r_1()
            .child(
                rail_button(
                    "rail-workspaces",
                    LucideIcon::Layers,
                    crate::i18n::message!(language, "workspaces"),
                )
                .selected(!collapsed && self.settings_page.is_none())
                .tooltip(crate::i18n::message!(language, "workspaces"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.settings_page.is_some() {
                        this.settings(window, cx);
                        if collapsed {
                            this.toggle_sidebar(window, cx);
                        }
                    } else {
                        this.toggle_sidebar(window, cx);
                    }
                })),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(
                        self.language_menu(
                            action_button("rail-language")
                                .ghost()
                                .small()
                                .size(rems(2.))
                                .p_0()
                                .items_center()
                                .justify_center()
                                .child(crate::assets::language_flag(language)),
                            cx,
                        ),
                    )
                    .child(profiles),
            )
    }

    fn git_toggle(&self, cx: &Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        icon_control(
            "toggle-git-panel",
            if self.git_panel.preview.is_some() {
                LucideIcon::PanelRightClose
            } else {
                LucideIcon::PanelRightOpen
            },
            message!(language, "sourceControl"),
        )
        .selected(self.git_panel.preview.is_some())
        .tooltip(if self.selected_project.is_some() {
            crate::i18n::message!(language, "sourceControl")
        } else {
            crate::i18n::message!(language, "selectProjectForGit")
        })
        .on_click(cx.listener(|this, _, window, cx| {
            if this.git_panel.preview.is_some() {
                this.close_git_sidebar(cx);
            } else if let Some(project) = this
                .projects
                .iter()
                .find(|project| Some(project.id) == this.selected_project)
                .cloned()
            {
                let path = this
                    .layout
                    .selected_checkout
                    .as_deref()
                    .unwrap_or(&project.primary_checkout);
                let path = project.current_checkout(path).to_owned();
                this.inspect_checkout(project, path, window, cx);
            }
        }))
    }

    fn tab_bar(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        const TAB_GROUP: &str = "session-tab";
        const TITLE_WIDTH: Rems = rems(10.);
        let font = window.text_style().font();
        let font_size = rems(0.875).to_pixels(window.rem_size());
        let title_width = TITLE_WIDTH.to_pixels(window.rem_size());
        div()
            .id("session-tabs")
            .h_full()
            .flex_1()
            .w(px(0.))
            .min_w_0()
            .overflow_x_scroll()
            .flex()
            .items_center()
            .gap_1()
            .pr_2()
            .py(px(4.))
            .bg(rgb(colors(cx).chrome))
            .children(self.visible_tabs().filter_map(|tab| {
                let (id, name, account) = match tab {
                    Tab::ProjectChat { project, chat } => {
                        let account = self.project_chat_account(*project, *chat)?;
                        let name = match self.project_agents.get(chat) {
                            Some(AgentState::Ready {
                                conversation_title: Some(title),
                                ..
                            }) => title.trim().to_owned(),
                            _ => account.name.clone(),
                        };
                        (format!("project-chat-{chat}"), name, Some(account))
                    }
                    Tab::Terminal(id) => (
                        id.to_string(),
                        self.terminals
                            .iter()
                            .find(|row| row.0 == *id)?
                            .1
                            .localized(language),
                        None,
                    ),
                };
                let id = SharedString::from(id);
                let selected = self.active.as_ref() == Some(tab);
                let select = tab.clone();
                let close = tab.clone();
                let name =
                    SharedString::from(name.split_whitespace().collect::<Vec<_>>().join(" "));
                let run = TextRun {
                    len: name.len(),
                    font: font.clone(),
                    color: rgb(colors(cx).text).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let runs = [run];
                let truncated = window
                    .text_system()
                    .shape_line(name.clone(), font_size, &runs, None)
                    .width
                    > title_width;
                let title = div()
                    .min_w_0()
                    .max_w(TITLE_WIDTH)
                    .truncate()
                    .child(name.clone());
                let label = match account {
                    Some(account) => provider_title(
                        cx,
                        &account.provider,
                        match tab {
                            Tab::ProjectChat { chat, .. } => self.project_chat_turn_status(*chat),
                            Tab::Terminal(_) => TurnStatus::Idle,
                        },
                        title,
                    ),
                    None => title,
                };
                let content = div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap_1()
                    .child(label)
                    .child(
                        div()
                            .id((ElementId::from("close-tab-action"), id.clone()))
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .when(!selected, |action| {
                                action
                                    .invisible()
                                    .group_hover(TAB_GROUP, |style| style.visible())
                            })
                            .child(
                                icon_control(
                                    (ElementId::from("close-tab"), id.clone()),
                                    LucideIcon::X,
                                    crate::i18n::message!(language, "closeTab"),
                                )
                                .custom(ButtonCustomVariant::new(cx))
                                .xsmall()
                                .tooltip(crate::i18n::message!(language, "closeTab"))
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.close(close.clone(), window, cx);
                                    },
                                )),
                            ),
                    );
                Some(
                    div().occlude().flex_shrink_0().child(
                        ListItem::new((ElementId::from("select-tab"), id.clone()))
                            .group(TAB_GROUP)
                            .accessibility_label(name.clone())
                            .when(truncated, |item| {
                                item.tooltip(move |window, cx| {
                                    Tooltip::new(name.clone()).build(window, cx)
                                })
                            })
                            .cursor_pointer()
                            .flex_shrink_0()
                            .h(px(26.))
                            .px(spacing::CONTROL_INSET)
                            .py_0()
                            .rounded_md()
                            .text_sm()
                            .line_height(rems(1.25))
                            .selected(selected)
                            .when(selected, |item| item.bg(rgb(colors(cx).selected)))
                            .child(content)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.activate(select.clone(), window, cx)
                            })),
                    ),
                )
            }))
            .child(
                div().occlude().flex_shrink_0().child(
                    icon_control(
                        "add-terminal",
                        LucideIcon::Plus,
                        crate::i18n::message!(language, "openTerminal"),
                    )
                    .tooltip(crate::i18n::message!(language, "openTerminal"))
                    .on_click(cx.listener(|this, _, window, cx| this.terminal_tab(window, cx))),
                ),
            )
    }

    fn active_content(&self, cx: &Context<Self>) -> AnyElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let Some(tab) = &self.active else {
            return self.welcome(cx).into_any_element();
        };
        let content = match tab {
            Tab::Terminal(id) => self.terminals.iter().find(|row| row.0 == *id).map_or_else(
                || div().into_any_element(),
                |row| match &row.2 {
                    Ok(terminal) => self.terminal_surface(terminal).into_any_element(),
                    Err(error) => message(cx, error.localized(language)).into_any_element(),
                },
            ),
            Tab::ProjectChat { project, chat } => self
                .project_chat_view(*project, *chat, cx)
                .into_any_element(),
        };
        let main = self.main_terminal(tab);
        let split = self
            .split_terminals
            .iter()
            .find(|split| &split.owner == tab);
        let vertical = split.is_some_and(|split| split.direction == SplitDirection::Down);
        let expanded = split.and_then(|split| split.expanded);
        let ratio = split.map_or(0.5, |split| split.ratio);
        let controls = |terminal: Option<&Entity<crate::workspace::Terminal>>| {
            let terminal = terminal.cloned();
            let fallback = colors(cx).canvas;
            div()
                .absolute()
                .top(spacing::CONTROL_INSET)
                .right(spacing::CONTROL_INSET)
                .flex()
                .items_center()
                .gap_1()
                .rounded_md()
                .occlude()
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            let background = terminal
                                .as_ref()
                                .map_or(fallback, |view| view.read(cx).background());
                            window.paint_quad(fill(bounds, rgb(background)).corner_radii(px(4.)));
                        },
                    )
                    .absolute()
                    .size_full(),
                )
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .size_full()
                    .min_h_0()
                    .flex_1()
                    .flex()
                    .when(vertical, |row| row.flex_col())
                    .on_drag_move::<TerminalDivider>(cx.listener(
                        |this, event: &DragMoveEvent<TerminalDivider>, _, cx| {
                            let Some(split) = this
                                .split_terminals
                                .iter_mut()
                                .find(|split| this.active.as_ref() == Some(&split.owner))
                            else {
                                return;
                            };
                            let (offset, size) = match split.direction {
                                SplitDirection::Right => (
                                    event.event.position.x - event.bounds.origin.x,
                                    event.bounds.size.width,
                                ),
                                SplitDirection::Down => (
                                    event.event.position.y - event.bounds.origin.y,
                                    event.bounds.size.height,
                                ),
                            };
                            if size > px(0.) {
                                split.ratio = (offset / size).clamp(0.23, 0.77);
                                cx.notify();
                            }
                        },
                    ))
                    .when(expanded != Some(true), |row| {
                        row.child(
                            div()
                                .relative()
                                .min_w_0()
                                .min_h_0()
                                .overflow_hidden()
                                .when(split.is_some() && expanded.is_none(), |pane| {
                                    pane.flex_shrink_0()
                                        .when(vertical, |pane| pane.h(relative(ratio)))
                                        .when(!vertical, |pane| pane.w(relative(ratio)))
                                })
                                .when(split.is_none() || expanded.is_some(), |pane| pane.flex_1())
                                .child(content)
                                .when(main.is_some() || split.is_none(), |pane| {
                                    pane.child(
                                        controls(main)
                                            .when_some(
                                                main.and_then(|_| self.tab_checkout_label(tab)),
                                                |bar, label| {
                                                    bar.child(
                                                        div()
                                                            .relative()
                                                            .max_w(rems(12.))
                                                            .px_1()
                                                            .truncate()
                                                            .text_xs()
                                                            .text_color(rgb(colors(cx).muted))
                                                            .child(label),
                                                    )
                                                },
                                            )
                                            .when(main.is_some(), |bar| {
                                                bar.child(self.terminal_search(cx))
                                            })
                                            .when(split.is_none(), |bar| {
                                                bar.child(
                                                    icon_control(
                                                        "open-split-terminal",
                                                        LucideIcon::Rows2,
                                                        message!(language, "splitTerminalRight"),
                                                    )
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.open_split_terminal(
                                                            SplitDirection::Right,
                                                            window,
                                                            cx,
                                                        );
                                                    })),
                                                )
                                            }),
                                    )
                                }),
                        )
                    })
                    .when_some(split.filter(|_| expanded != Some(false)), |row, split| {
                        let view = &split.view;
                        row.when(expanded.is_none(), |row| {
                            row.child(
                                div()
                                    .id("terminal-divider")
                                    .when(vertical, |divider| {
                                        divider.h(crate::theme::ui_rem(4.)).cursor_row_resize()
                                    })
                                    .when(!vertical, |divider| {
                                        divider.w(crate::theme::ui_rem(4.)).cursor_col_resize()
                                    })
                                    .flex_shrink_0()
                                    .bg(rgb(colors(cx).border))
                                    .hover(|style| style.bg(rgb(colors(cx).selected)))
                                    .on_drag(TerminalDivider, |drag, _, _, cx| {
                                        cx.new(|_| drag.clone())
                                    }),
                            )
                        })
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .overflow_hidden()
                                .child(self.terminal_surface(view))
                                .child(
                                    controls(Some(view))
                                        .when(main.is_none() || expanded == Some(true), |bar| {
                                            bar.child(self.terminal_search(cx))
                                        })
                                        .child(
                                            icon_control(
                                                "close-split-terminal",
                                                LucideIcon::X,
                                                message!(language, "closeSplitTerminal"),
                                            )
                                            .on_click(
                                                cx.listener(|this, _, window, cx| {
                                                    this.close_split_terminal(window, cx);
                                                }),
                                            ),
                                        ),
                                ),
                        )
                    }),
            )
            .into_any_element()
    }

    fn terminal_search(&self, cx: &Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        div()
            .id("terminal-search")
            .flex()
            .items_center()
            .justify_end()
            .gap_1()
            .child(
                icon_control(
                    "find-terminal",
                    LucideIcon::Search,
                    crate::i18n::message!(language, "searchTerminal"),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.terminal_find_target.is_some() {
                        this.close_terminal_search(window, cx);
                    } else {
                        this.open_terminal_search(window, cx);
                    }
                })),
            )
            .when(self.terminal_find_target.is_some(), |bar| {
                bar.child(
                    div().w(crate::theme::ui_rem(150.)).child(
                        Input::new(&self.terminal_find)
                            .aria_label(crate::i18n::message!(language, "searchTerminal")),
                    ),
                )
                .child(
                    action_button("terminal-search-case")
                        .small()
                        .ghost()
                        .label("Aa")
                        .tooltip(crate::i18n::message!(language, "matchCase"))
                        .selected(self.terminal_find_case)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.terminal_find_case = !this.terminal_find_case;
                            this.find_terminal_text(false, true, cx);
                        })),
                )
                .child(
                    action_button("terminal-search-regex")
                        .small()
                        .ghost()
                        .label(".*")
                        .tooltip(crate::i18n::message!(language, "regularExpression"))
                        .selected(self.terminal_find_regex)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.terminal_find_regex = !this.terminal_find_regex;
                            this.find_terminal_text(false, true, cx);
                        })),
                )
                .child(
                    icon_control(
                        "previous-terminal-match",
                        LucideIcon::ChevronUp,
                        crate::i18n::message!(language, "previousResult"),
                    )
                    .on_click(
                        cx.listener(|this, _, _, cx| this.find_terminal_text(true, false, cx)),
                    ),
                )
                .child(
                    icon_control(
                        "next-terminal-match",
                        LucideIcon::ChevronDown,
                        crate::i18n::message!(language, "nextResult"),
                    )
                    .on_click(
                        cx.listener(|this, _, _, cx| this.find_terminal_text(false, false, cx)),
                    ),
                )
                .child(
                    div().text_xs().text_color(rgb(colors(cx).muted)).child(
                        self.terminal_find_error
                            .map(|error| match error {
                                gpui_terminal::FindError::QueryTooLong { limit } => {
                                    crate::i18n::message!(
                                        language,
                                        "terminalQueryTooLong",
                                        limit = limit
                                    )
                                }
                                gpui_terminal::FindError::InvalidPattern => {
                                    crate::i18n::message!(language, "terminalInvalidPattern")
                                }
                            })
                            .unwrap_or_else(|| {
                                self.terminal_match
                                    .map(|(index, total)| {
                                        crate::i18n::message!(
                                            language,
                                            "terminalResultPosition",
                                            index = index as f64,
                                            total = total as f64
                                        )
                                    })
                                    .unwrap_or_else(|| {
                                        crate::i18n::message!(language, "noTerminalResults")
                                    })
                            }),
                    ),
                )
            })
    }

    fn terminal_surface(&self, terminal: &Entity<crate::workspace::Terminal>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let snippets = self
            .layout
            .terminal_snippets
            .iter()
            .filter(|item| item.project.is_none() || item.project == self.selected_project)
            .cloned()
            .collect::<Vec<_>>();
        let target = terminal.clone();
        div()
            .size_full()
            .child(terminal.clone())
            .context_menu(move |menu, _, _| {
                let menu = snippets.iter().fold(menu, |menu, snippet| {
                    let text = snippet.text.clone();
                    let target = target.clone();
                    menu.item(
                        PopupMenuItem::new(crate::i18n::message!(
                            language,
                            "insertSnippet",
                            name = snippet.label.as_str()
                        ))
                        .on_click(move |_, window, cx| {
                            target.update(cx, |view, cx| {
                                view.focus_handle(cx).focus(window, cx);
                                view.insert_snippet(&text, cx);
                            });
                        }),
                    )
                });
                let reset = target.clone();
                menu.item(
                    PopupMenuItem::new(crate::i18n::message!(language, "resetInputModes"))
                        .on_click(move |_, window, cx| {
                            reset.update(cx, |view, cx| {
                                view.focus_handle(cx).focus(window, cx);
                                view.reset_input_modes(cx);
                            });
                        }),
                )
            })
    }

    fn project_chat_view(
        &self,
        project: uuid::Uuid,
        chat: uuid::Uuid,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let content = match self.project_agents.get(&chat) {
            Some(AgentState::Ready { terminal, .. }) => {
                self.terminal_surface(terminal).into_any_element()
            }
            Some(AgentState::Failed(error)) => message(cx, error.localized(language))
                .child(
                    control(
                        "retry-project-chat",
                        crate::i18n::message!(language, "tryAgain"),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start_project_chat(project, chat, window, cx)
                    })),
                )
                .into_any_element(),
            _ => message(cx, crate::i18n::message!(language, "openingAgentSession"))
                .into_any_element(),
        };
        div()
            .size_full()
            .min_h_0()
            .flex()
            .overflow_hidden()
            .child(div().flex_1().min_w_0().overflow_hidden().child(content))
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
    let icon = provider
        .and_then(|provider| crate::provider::registry().resolve(provider).ok())
        .map(|adapter| adapter.icon());
    let mark = match icon {
        Some(icon) if icon.bytes.is_some() => {
            let light = crate::theme::appearance(cx) == crate::theme::Appearance::Light;
            crate::assets::provider_logo(icon.path, size, light).into_any_element()
        }
        icon => Icon::default()
            .path(icon.map_or(fallback.asset_path(), |icon| icon.path))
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

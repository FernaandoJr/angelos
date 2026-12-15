use crate::i18n::{Language, message};
use gpui_icons::LucideIcon;
use gpui_kit::component::{
    Disableable, Icon, Selectable, Sizable, TitleBar, WindowExt,
    accordion::Accordion,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    form::{Form, field, v_form},
    input::{Input, InputState},
    list::ListItem,
    menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
    spinner::Spinner,
    checkbox::Checkbox,
    tooltip::Tooltip,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::accounts::{Account, AccountId};
use crate::provider::ProviderId;
use crate::automatic_window;
use crate::live::TurnStatus;
use crate::settings::SettingsPage;
use crate::updates::{UpdateCheck, UpdateCheckSource};
use crate::workspace::{
    AgentState, CloseTab, CreateWorkspace, ExpandTerminal, FindTerminal, FocusOtherTerminal,
    Inspector, NextWorkspace, PreviousWorkspace, SearchAgents, ShowAccounts, SplitDirection,
    SplitTerminalDown, SplitTerminalRight, Tab, ToggleSidebar, Workspace,
};

use crate::theme::{spacing, colors};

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
                .child(self.title_bar(cx, ))
                .child(
                    div().flex().flex_1().min_h_0().child(self.app_rail(compact, cx)).child(
                        div().flex().flex_col().flex_1().min_w_0().min_h_0()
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
                    this.layout.sidebar_width =
                        Some(((event.event.position.x.as_f32() - rail_width) / scale).clamp(200., max));
                    cx.notify();
                },
            ))
            .on_drop(cx.listener(|this, _: &SidebarDrag, _, cx| this.persist(cx)))
            .child(self.app_rail(compact, cx))
            .when(!compact, |root| {
                root.child(self.sidebar(cx)).child(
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
                    .child(self.tab_bar(window, cx))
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
            .when(self.git_preview.is_some(), |root| {
                root.child(self.git_sidebar(compact, cx))
            })
            .child(self.git_rail(cx));
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(colors(cx).chrome))
            .text_color(rgb(colors(cx).text))
            .child(self.title_bar(cx, ))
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
            .child(div().h_full().children((!self.layout.hide_usage_bar).then(|| self.usage_bar(cx))))
            .child(
                div().flex_shrink_0().text_xs().text_color(rgb(colors(cx).muted))
                    .child(concat!("v", env!("CARGO_PKG_VERSION"))),
            )
    }

    fn close_git_sidebar(&mut self, cx: &mut Context<Self>) {
        self.git_preview = None;
        self.git_diff_file = None;
        self.git_panel_open = false;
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

    fn title_bar(&self, cx: &App) -> TitleBar {
        TitleBar::new()
            .on_close_window(|_, window, cx| {
                #[cfg(windows)]
                if crate::tray::hide_on_close(window, cx) {
                    return;
                }
                window.remove_window();
            })
            .flex_shrink_0()
            .bg(rgb(colors(cx).chrome))
            .border_color(rgb(colors(cx).border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h_full()
                    .px_2()
                    .child(crate::app_icon::preview(crate::app_icon::selected(self.layout.app_icon), crate::theme::ui_rem(16.)))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Angelos"),
                    ),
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
                                            div().truncate().font_weight(FontWeight::SEMIBOLD)
                                                .child(if name.is_empty() {
                                                    "Angelos".to_owned()
                                                } else {
                                                    name.clone()
                                                }),
                                        )
                                        .when(!email.is_empty(), |header| {
                                            header.child(
                                                div().truncate().text_xs().text_color(rgb(colors(cx).muted))
                                                    .child(email.clone()),
                                            )
                                        }),
                                )
                        })
                        .disabled(true),
                    )
                    .separator();
                for (label, icon, page) in [
                    (crate::i18n::message!(language, "settings"), LucideIcon::Settings, SettingsPage::General),
                    (
                        crate::i18n::message!(language, "keyboardShortcuts"),
                        LucideIcon::Keyboard,
                        SettingsPage::Shortcuts,
                    ),
                ] {
                    let target = target.clone();
                    menu = menu.item(
                        profile_menu_action(label, icon, true, false)
                            .on_click(move |_, window, cx| {
                                let _ = target.update(cx, |this, cx| {
                                    this.show_settings_page(page, window, cx)
                                });
                            }),
                    );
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
                    (crate::i18n::message!(language, "changelog"), LucideIcon::ScrollText, "https://github.com/FernaandoJr/angelos/releases"),
                    (crate::i18n::message!(language, "documentation"), LucideIcon::BookOpen, "https://github.com/FernaandoJr/angelos/tree/main/docs"),
                    ("GitHub".to_owned(), LucideIcon::GitBranch, "https://github.com/FernaandoJr/angelos"),
                ].into_iter().fold(menu, |menu, (label, icon, url)| {
                    menu.item(profile_menu_action(label, icon, true, true)
                        .on_click(move |_, _, cx| cx.open_url(url)))
                });
                menu.separator()
                    .item(
                        profile_menu_action(
                            crate::i18n::translate(language, if checking_updates { "checkingForUpdates" } else { "checkForUpdates" }, None),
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
                        profile_menu_action(crate::i18n::message!(language, "restartApp"), LucideIcon::RotateCw, true, false)
                            .on_click(move |_, window, cx| {
                                let _ = restart.update(cx, |this, cx| {
                                    this.persist(cx);
                                    crate::diagnostics::event("workspace.restart", serde_json::json!({}));
                                });
                                window.defer(cx, |_, cx| cx.restart());
                            }),
                    )
            });
        navigation_rail(cx, "app-rail")
            .justify_between()
            .border_r_1()
            .child(
                rail_button("rail-workspaces", LucideIcon::Layers, crate::i18n::message!(language, "workspaces"))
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
                div().w_full().flex().flex_col().items_center().gap_2()
                    .child(self.language_menu(
                        action_button("rail-language")
                            .ghost()
                            .small()
                            .size(rems(2.))
                            .p_0()
                            .items_center()
                            .justify_center()
                            .child(crate::assets::language_flag(language)),
                        cx,
                    ))
                    .child(profiles),
            )
    }

    fn git_rail(&self, cx: &Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        navigation_rail(cx, "git-rail")
            .border_l_1()
            .child(
                rail_button("rail-git", LucideIcon::GitBranch, crate::i18n::message!(language, "sourceControl"))
                    .selected(self.git_preview.is_some())
                    .tooltip(if self.selected_project.is_some() {
                        crate::i18n::message!(language, "sourceControl")
                    } else {
                        crate::i18n::message!(language, "selectProjectForGit")
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.git_preview.is_some() {
                            this.close_git_sidebar(cx);
                        } else if let Some(project) = this.projects.iter()
                            .find(|project| Some(project.id) == this.selected_project)
                            .cloned()
                        {
                            let path = this.layout.selected_checkout.as_deref()
                                .unwrap_or(&project.primary_checkout);
                            let path = project.current_checkout(path).to_owned();
                            this.inspect_checkout(project, path, window, cx);
                        }
                    })),
            )
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let query = self.search.read(cx).value().trim().to_lowercase();
        let workspace = cx.weak_entity();
        let projects = self.projects.clone();
        let add_project = icon_control("add-project", LucideIcon::Plus, crate::i18n::message!(language, "addProject"))
            .tooltip(crate::i18n::message!(language, "addProject"))
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |popup, _, _| {
                let add_target = workspace.clone();
                let clone_target = workspace.clone();
                let popup = popup
                    .item(PopupMenuItem::new(crate::i18n::message!(language, "addLocalRepository")).on_click(
                        move |_, window, cx| {
                            let _ =
                                add_target.update(cx, |this, cx| this.register_project(window, cx));
                        },
                    ))
                    .item(
                        PopupMenuItem::new(crate::i18n::message!(language, "cloneByUrl")).on_click(move |_, _, cx| {
                            let _ = clone_target.update(cx, |this, cx| {
                                this.clone_open = true;
                                this.error = None;
                                cx.notify();
                            });
                        }),
                    );
                projects.iter().fold(popup, |popup, project| {
                    let workspace = workspace.clone();
                    let project = project.clone();
                    popup.item(
                        PopupMenuItem::new(crate::i18n::message!(
                            language, "newWorkspaceForProject", project = project.name.as_str(),
                        )).on_click(
                            move |_, window, cx| {
                                let _ = workspace.update(cx, |this, cx| {
                                    this.begin_project_worktree(project.clone(), window, cx)
                                });
                            },
                        ),
                    )
                })
            });
        div()
            .w(crate::theme::ui_rem(
                self.layout.sidebar_width.unwrap_or(248.),
            ))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(colors(cx).chrome))
            .border_r_1()
            .border_color(rgb(colors(cx).border))
            .child(div().p(spacing::SIDEBAR_INSET).child(Input::new(&self.search).aria_label(crate::i18n::message!(language, "searchAgents"))))
            .child(
                div()
                    .id("agent-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(spacing::SIDEBAR_INSET)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .p(spacing::SIDEBAR_INSET)
                            .child(div().text_xs().text_color(rgb(colors(cx).muted)).child(crate::i18n::message!(language, "projects")))
                            .child(add_project),
                    )
                    .children(
                        self.projects
                            .iter()
                            .filter(|project| {
                                project.name.to_lowercase().contains(&query)
                                    || self.project_sessions.as_ref().and_then(|state| state.projects.get(&project.id))
                                        .is_some_and(|session| session.chats.keys().any(|chat| {
                                            self.project_chat_account(project.id, *chat).is_some_and(|account| account.name.to_lowercase().contains(&query))
                                        }))
                            })
                            .map(|project| self.project_sidebar_row(project, cx)),
                    ),
            )
    }

    fn project_sidebar_row(
        &self,
        project: &crate::projects::Project,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let id = project.id;
        let row_project = project.clone();
        let menu_project = project.clone();
        let target = cx.weak_entity();
        let memberships = self.project_sessions.as_ref().map(|sessions| {
            let session = sessions.projects.get(&id);
            self.accounts.iter().map(|account| {
                let selected = session.is_some_and(|session| {
                    session.chats.values().any(|chat| chat.enabled && chat.account == account.id)
                });
                (account.id.clone(), account.name.clone(), selected)
            }).collect::<Vec<_>>()
        });
        let expanded = self.expanded_projects.contains(&id);
        const PROJECT_ROW_GROUP: &str = "project-row";
        let selected = self.selected_project == Some(id);
        let disclosure_project = row_project.clone();
        let archive_count = self
            .archive_counts
            .get(&id)
            .copied()
            .filter(|count| *count > 0);
        div()
            .mb_2()
            .child(
                ListItem::new(SharedString::from(format!("project-{id}")))
                    .group(PROJECT_ROW_GROUP)
                    .accessibility_label(project.name.clone())
                    .cursor_pointer()
                    .min_h(rems(2.))
                    .p(spacing::SIDEBAR_INSET)
                    .text_sm()
                    .line_height(rems(1.25))
                    .rounded_md()
                    .selected(selected)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .min_w_0()
                            .gap_1p5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .id(SharedString::from(format!("project-disclosure-{id}")))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        if !this.expanded_projects.remove(&id) {
                                            this.expanded_projects.insert(id);
                                            this.refresh_project(disclosure_project.clone(), window, cx);
                                        }
                                        cx.notify();
                                    }))
                                    .child(
                                        Icon::default()
                                            .path(
                                                (if expanded {
                                                    LucideIcon::ChevronDown
                                                } else {
                                                    LucideIcon::ChevronRight
                                                })
                                                .asset_path(),
                                            )
                                            .size(crate::theme::ui_rem(14.)),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(project.name.clone()),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_project(row_project.clone(), window, cx);
                    }))
                    .suffix(move |_, cx| {
                        let memberships = memberships.clone();
                        let target = target.clone();
                        let menu_project = menu_project.clone();
                        div()
                            .id(SharedString::from(format!("project-actions-{id}")))
                            .flex()
                            .items_center()
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .when_some(archive_count, |actions, count| {
                                let target = target.clone();
                                let project = menu_project.clone();
                                actions.child(
                                    icon_control(
                                        SharedString::from(format!("scan-{id}")),
                                        LucideIcon::Archive,
                                        crate::i18n::message!(language, "reviewArchiveSuggestions"),
                                    )
                                    .custom(ButtonCustomVariant::new(cx))
                                    .xsmall()
                                    .label(message!(language, "archiveSuggestionCount", count = count))
                                    .tooltip(crate::i18n::message!(language, "reviewArchiveSuggestions"))
                                    .on_click(
                                        move |_, window, cx| {
                                            let _ = target.update(cx, |this, cx| {
                                                this.review_archive_batch(
                                                    project.clone(),
                                                    window,
                                                    cx,
                                                )
                                            });
                                        },
                                    ),
                                )
                            })
                            .child(
                                div()
                                    .id(SharedString::from(format!("project-menu-action-{id}")))
                                    .when(!selected, |action| {
                                        action
                                            .invisible()
                                            .group_hover(PROJECT_ROW_GROUP, |style| style.visible())
                                    })
                                    .child(
                                        icon_control(
                                            SharedString::from(format!("project-menu-{id}")),
                                            LucideIcon::Ellipsis,
                                            crate::i18n::message!(language, "projectActions"),
                                        )
                                        .custom(ButtonCustomVariant::new(cx))
                                        .xsmall()
                                        .tooltip(crate::i18n::message!(language, "projectActions"))
                                        .dropdown_menu_with_anchor(
                                            Anchor::TopRight,
                                            move |menu, window, cx| {
                                                let create = target.clone();
                                                let edit = target.clone();
                                                let import = target.clone();

                                                let hide = target.clone();
                                                let archives = target.clone();
                                                let batch = target.clone();
                                                let new_project = menu_project.clone();
                                                let edit_project = menu_project.clone();
                                                let archive_project = menu_project.clone();
                                                let batch_project = menu_project.clone();
                                                let menu = if let Some(accounts) = memberships.clone().filter(|accounts| !accounts.is_empty()) {
                                                    let membership_target = target.clone();
                                                    menu.submenu(message!(language, "agents"), window, cx, move |menu, _, _| {
                                                        accounts.iter().fold(menu, |menu, (account, label, selected)| {
                                                            let account = account.clone();
                                                            let target = membership_target.clone();
                                                            menu.item(PopupMenuItem::new(label.clone())
                                                                .checked(*selected)
                                                                .on_click(move |_, window, cx| {
                                                                    let _ = target.update(cx, |this, cx| {
                                                                        this.toggle_project_account(id, account.clone(), window, cx);
                                                                    });
                                                                }))
                                                        })
                                                    })
                                                } else {
                                                    menu
                                                };
                                                menu.item(
                                                    PopupMenuItem::new(crate::i18n::message!(language, "newWorkspaceMenu"))
                                                        .icon(Icon::default().path(
                                                            LucideIcon::GitBranchPlus.asset_path(),
                                                        ))
                                                        .on_click(move |_, window, cx| {
                                                            let _ =
                                                                create.update(cx, |this, cx| {
                                                                    this.begin_project_worktree(
                                                                        new_project.clone(),
                                                                        window,
                                                                        cx,
                                                                    )
                                                                });
                                                        }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(crate::i18n::message!(language, "preferencesMenu"))
                                                        .icon(Icon::default().path(
                                                            LucideIcon::Settings.asset_path(),
                                                        ))
                                                        .on_click(move |_, window, cx| {
                                                            let _ = edit.update(cx, |this, cx| {
                                                                this.select_project(
                                                                    edit_project.clone(),
                                                                    window,
                                                                    cx,
                                                                );
                                                                this.edit_project_preferences(
                                                                    &edit_project,
                                                                    window,
                                                                    cx,
                                                                );
                                                            });
                                                        }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(crate::i18n::message!(language, "importWorktreeMenu"))
                                                        .icon(Icon::default().path(
                                                            LucideIcon::FolderInput.asset_path(),
                                                        ))
                                                        .on_click(move |_, window, cx| {
                                                            let _ =
                                                                import.update(cx, |this, cx| {
                                                                    this.import_project_checkout(
                                                                        id, window, cx,
                                                                    )
                                                                });
                                                        }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(crate::i18n::message!(language, "archivedAndMissingMenu"))
                                                        .icon(
                                                            Icon::default().path(
                                                                LucideIcon::Archive.asset_path(),
                                                            ),
                                                        )
                                                        .on_click(move |_, window, cx| {
                                                            let _ =
                                                                archives.update(cx, |this, cx| {
                                                                    this.select_project(
                                                                        archive_project.clone(),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                    this.show_archived = true;
                                                                    cx.notify();
                                                                });
                                                        }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(
                                                        crate::i18n::message!(language, "reviewBatchArchiveMenu"),
                                                    )
                                                    .icon(
                                                        Icon::default().path(
                                                            LucideIcon::ListChecks.asset_path(),
                                                        ),
                                                    )
                                                    .on_click(move |_, window, cx| {
                                                        let _ = batch.update(cx, |this, cx| {
                                                            this.review_archive_batch(
                                                                batch_project.clone(),
                                                                window,
                                                                cx,
                                                            )
                                                        });
                                                    }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(crate::i18n::message!(language, "hideFromSidebar"))
                                                        .icon(
                                                            Icon::default().path(
                                                                LucideIcon::EyeOff.asset_path(),
                                                            ),
                                                        )
                                                        .on_click(move |_, window, cx| {
                                                            let _ = hide.update(cx, |this, cx| {
                                                                this.hide_project(id, window, cx)
                                                            });
                                                        }),
                                                )
                                            },
                                        ),
                                    ),
                            )
                    }),
            )
            .when(expanded, |row| {
                row.child(
                    div()
                        .ml(spacing::SIDEBAR_INDENT)
                        .children(self.project_sessions.as_ref().and_then(|state| state.projects.get(&id)).into_iter()
                            .flat_map(|session| session.chats.keys().copied())
                            .filter_map(|chat| {
                                let account = self.project_chat_account(id, chat)?;
                                Some(self.project_chat_row(id, chat, account, cx))
                            }))
                        .children(match self.project_checkouts.get(&id) {
                            Some(Ok(checkouts)) => checkouts
                                .iter()
                                .enumerate()
                                .map(|(index, checkout)| {
                                    self.checkout_sidebar_row(project, index, checkout, cx)
                                        .into_any_element()
                                })
                                .collect(),
                            Some(Err(_)) => vec![
                                div()
                                    .px_2()
                                    .text_xs()
                                    .text_color(rgb(colors(cx).error))
                                    .child(crate::i18n::message!(language, "repositoryUnavailable"))
                                    .into_any_element(),
                            ],
                            None => vec![
                                div()
                                    .px_2()
                                    .text_xs()
                                    .text_color(rgb(colors(cx).muted))
                                    .child(crate::i18n::message!(language, "loadingWorkspaces"))
                                    .into_any_element(),
                            ],
                        }),
                )
            })
    }

    fn project_chat_row(
        &self,
        project: uuid::Uuid,
        chat: uuid::Uuid,
        account: &Account,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let bound = self.project_sessions.as_ref()
            .and_then(|state| state.projects.get(&project))
            .and_then(|session| session.chats.get(&chat))
            .and_then(|binding| binding.worktree);
        let mut worktrees: Vec<_> = self.project_worktrees.get(&project).into_iter().flatten()
            .filter(|worktree| worktree.phase == crate::projects::CheckoutPhase::Ready)
            .map(|worktree| {
                let branch = worktree.branch.trim_start_matches("refs/heads/");
                (worktree.id, worktree.name.clone().unwrap_or_else(|| branch.to_owned()))
            })
            .collect();
        worktrees.sort_by(|(_, left), (_, right)| left.cmp(right));
        let checkout = worktrees.iter()
            .find(|(id, _)| Some(*id) == bound)
            .map(|(_, label)| label.clone());
        let selected = self.active == Some(Tab::ProjectChat { project, chat });
        let target = cx.weak_entity();
        ListItem::new(SharedString::from(format!("project-chat-{chat}")))
            .cursor_pointer()
            .p(spacing::SIDEBAR_INSET)
            .selected(selected)
            .child(provider_title(
                cx,
                &account.provider,
                self.project_chat_turn_status(chat),
                div().min_w_0().flex().flex_col()
                    .child(div().truncate().child(account.name.clone()))
                    .when_some(checkout, |label, checkout| {
                        label.child(div().text_xs().truncate().text_color(rgb(colors(cx).muted)).child(checkout))
                    }),
            ))
            .on_click(cx.listener(move |this, _, window, cx| this.open_project_chat(project, chat, window, cx)))
            .suffix(move |_, cx| {
                let worktrees = worktrees.clone();
                let target = target.clone();
                div().id(SharedString::from(format!("project-chat-worktree-menu-{chat}")))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(icon_control(
                        SharedString::from(format!("project-chat-worktrees-{chat}")),
                        LucideIcon::Ellipsis,
                        crate::i18n::message!(language, "workspaceActions"),
                    ).custom(ButtonCustomVariant::new(cx)).xsmall()
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
                            let private = target.clone();
                            let move_to = target.clone();
                            let new_chat = target.clone();
                            let destinations = worktrees.clone();
                            let menu = menu.item(PopupMenuItem::new(crate::i18n::message!(language, "projectChatPrivateWorktree"))
                                .checked(bound.is_none() || bound == Some(chat))
                                .on_click(move |_, window, cx| {
                                    let _ = private.update(cx, |this, cx| this.move_project_chat(project, chat, chat, window, cx));
                                }));
                            if worktrees.is_empty() {
                                return menu;
                            }
                            menu.submenu(crate::i18n::message!(language, "projectChatMoveWorktree"), window, cx, move |menu, _, _| {
                                destinations.iter().fold(menu, |menu, (id, label)| {
                                    let id = *id;
                                    let target = move_to.clone();
                                    menu.item(PopupMenuItem::new(label.clone()).checked(bound == Some(id))
                                        .on_click(move |_, window, cx| {
                                            let _ = target.update(cx, |this, cx| this.move_project_chat(project, chat, id, window, cx));
                                        }))
                                })
                            }).submenu(crate::i18n::message!(language, "projectChatNewInWorktree"), window, cx, {
                                let worktrees = worktrees.clone();
                                move |menu, _, _| {
                                    worktrees.iter().fold(menu, |menu, (id, label)| {
                                        let id = *id;
                                        let target = new_chat.clone();
                                        menu.item(PopupMenuItem::new(label.clone()).on_click(move |_, window, cx| {
                                            let _ = target.update(cx, |this, cx| this.new_chat_in_worktree(project, chat, id, window, cx));
                                        }))
                                    })
                                }
                            })
                        }))
            })
    }

    fn checkout_sidebar_row(
        &self,
        project: &crate::projects::Project,
        index: usize,
        checkout: &crate::git::Checkout,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        const WORKSPACE_CARD_GROUP: &str = "workspace-card";
        let id = project.id;
        let path = checkout.path.clone();
        let menu_path = path.clone();
        let editor_apps = self.layout.open_in_apps.clone();
        let target = cx.weak_entity();
        let open_project = project.clone();
        let menu_project = project.clone();
        let branch = checkout
            .branch
            .as_deref()
            .map(|name| name.trim_start_matches("refs/heads/"))
            .unwrap_or("HEAD")
            .to_owned();
        let label = if index == 0 {
            project.name.clone()
        } else if let Some(name) = &checkout.name {
            name.clone()
        } else {
            checkout
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| uuid::Uuid::parse_str(name).is_err())
                .map(str::to_owned)
                .unwrap_or_else(|| branch.rsplit('/').next().unwrap_or(&branch).to_owned())
        };
        let available = !checkout.bare && !checkout.prunable;
        let can_archive = checkout.managed && !checkout.locked;
        let accounts = self.accounts.clone();
        let sessions = self
            .layout
            .checkout_sessions
            .iter()
            .filter(|session| {
                session.project == id && project.current_checkout(&session.path) == checkout.path
            })
            .filter_map(|session| {
                self.agent(&session.account)
                    .map(|account| (session, account))
            })
            .collect::<Vec<_>>();
        let active = self.checkout_terminal_is_active(&checkout.path)
            || sessions.iter().any(|(session, account)| {
                self.layout.active_checkouts.get(&account.id) == Some(&session.id)
                    && matches!(&self.active, Some(Tab::Agent(current)) if current == &account.id)
            });
        let badge = if !available {
            Some(crate::i18n::message!(language, "workspaceMissing"))
        } else if checkout.locked {
            Some(crate::i18n::message!(language, "workspaceLocked"))
        } else if index == 0 {
            Some(crate::i18n::message!(language, "primaryWorkspace"))
        } else if checkout.imported {
            Some(crate::i18n::message!(language, "importedWorkspace"))
        } else if !checkout.managed {
            Some(crate::i18n::message!(language, "externalWorkspace"))
        } else {
            None
        };
        let title = label;
        let header = div()
            .id(SharedString::from(format!("checkout-header-{id}-{index}")))
            .group(WORKSPACE_CARD_GROUP)
            .flex()
            .items_center()
            .gap_2()
            .p(spacing::SIDEBAR_INSET)
            .rounded_md()
            .when(available && !active, |row| {
                row.hover(|row| row.bg(rgb(colors(cx).hover)))
            })
            .child(
                div()
                    .id(SharedString::from(format!("checkout-{id}-{index}")))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .w_full()
                            .text_sm()
                            .line_height(rems(1.25))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .when_some(badge, |row, badge| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .rounded_sm()
                                        .px_1()
                                        .bg(rgb(colors(cx).chrome))
                                        .text_size(crate::theme::ui_rem(10.))
                                        .line_height(rems(1.))
                                        .text_color(rgb(colors(cx).muted))
                                        .child(badge),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_1p5()
                            .w_full()
                            .items_center()
                            .text_xs()
                            .line_height(rems(1.))
                            .text_color(rgb(colors(cx).muted))
                            .child(
                                Icon::default()
                                    .path(LucideIcon::GitBranch.asset_path())
                                    .size(crate::theme::ui_rem(12.))
                                    .flex_shrink_0(),
                            )
                            .child(div().truncate().child(branch)),
                    )
                    .when(available, |row| {
                        row.cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_checkout_terminal(
                                    open_project.clone(),
                                    path.clone(),
                                    window,
                                    cx,
                                );
                            }))
                    }),
            )
            .when(available, |row| {
                let default_agent = project
                    .preferences
                    .default_agent
                    .as_ref()
                    .and_then(|id| self.agent(id));
                row.when_some(default_agent, |row, agent| {
                    let path = checkout.path.clone();
                    let account_id = agent.id.clone();
                    row.child(
                        icon_control(
                            SharedString::from(format!("checkout-agent-{id}-{index}")),
                            LucideIcon::Bot,
                            crate::i18n::message!(language, "openDefaultAgent"),
                        )
                        .tooltip(crate::i18n::message!(language, "openNamedAgent", name = agent.name.as_str()))
                        .custom(ButtonCustomVariant::new(cx))
                        .xsmall()
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.open_checkout_agent(
                                    id,
                                    path.clone(),
                                    account_id.clone(),
                                    window,
                                    cx,
                                );
                            },
                        )),
                    )
                })
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "checkout-menu-action-{id}-{index}"
                        )))
                        .flex_shrink_0()
                        .when(!active, |action| {
                            action
                                .invisible()
                                .group_hover(WORKSPACE_CARD_GROUP, |style| style.visible())
                        })
                        .child(
                            icon_control(
                                SharedString::from(format!("checkout-menu-{id}-{index}")),
                                LucideIcon::Ellipsis,
                                crate::i18n::message!(language, "workspaceActions"),
                            )
                            .custom(ButtonCustomVariant::new(cx))
                            .xsmall()
                            .tooltip(crate::i18n::message!(language, "workspaceActions"))
                            .dropdown_menu_with_anchor(
                                Anchor::TopRight,
                                move |menu, _, _| {
                                    let archive = target.clone();
                                    let archive_project = menu_project.clone();
                                    let archive_path = menu_path.clone();
                                    let menu = if can_archive {
                                        menu.item(PopupMenuItem::new(crate::i18n::message!(language, "archiveWorkspaceMenu")).on_click(
                                            move |_, window, cx| {
                                                let _ = archive.update(cx, |this, cx| {
                                                    this.select_project(
                                                        archive_project.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                    this.preview_archive(
                                                        archive_project.clone(),
                                                        archive_path.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            },
                                        ))
                                    } else {
                                        menu
                                    };
                                    let menu = std::iter::once((
                                        crate::i18n::message!(language, "showInFileManager"),
                                        None,
                                    ))
                                    .chain(editor_apps.iter().map(|app| {
                                        (crate::i18n::message!(language, "openWithApp", app = app.name.as_str()), Some(app.clone()))
                                    }))
                                    .fold(
                                        menu,
                                        |menu, (label, editor)| {
                                            let target = target.clone();
                                            let project = menu_project.clone();
                                            let path = menu_path.clone();
                                            menu.item(PopupMenuItem::new(label).on_click(
                                                move |_, window, cx| {
                                                    let _ = target.update(cx, |this, cx| {
                                                        this.open_checkout_externally(
                                                            project.clone(),
                                                            path.clone(),
                                                            editor.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                },
                                            ))
                                        },
                                    );
                                    accounts.iter().fold(menu, |menu, account| {
                                        let target = target.clone();
                                        let path = menu_path.clone();
                                        let account_id = account.id.clone();
                                        menu.item(
                                            PopupMenuItem::new(crate::i18n::message!(
                                                language, "openWorkspaceAgent", name = account.name.as_str()
                                            ))
                                            .on_click(move |_, window, cx| {
                                                let _ = target.update(cx, |this, cx| {
                                                    this.open_checkout_agent(
                                                        id,
                                                        path.clone(),
                                                        account_id.clone(),
                                                        window,
                                                        cx,
                                                    )
                                                });
                                            }),
                                        )
                                    })
                                },
                            ),
                        ),
                )
            });
        div()
            .mb_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(if active { colors(cx).muted } else { colors(cx).border }))
            .bg(rgb(if active { colors(cx).selected } else { colors(cx).surface }))
            .child(header)
            .when(available, |card| {
                card.children(sessions.into_iter().map(|(session, account)| {
                    let account_id = account.id.clone();
                    let path = checkout.path.clone();
                    let status = (self.layout.active_checkouts.get(&account_id) == Some(&session.id))
                        .then(|| self.agent_turn_status(&account_id))
                        .unwrap_or_default();
                    div()
                        .id(SharedString::from(format!(
                            "checkout-session-{}",
                            session.id
                        )))
                        .cursor_pointer()
                        .ml(spacing::SIDEBAR_INDENT)
                        .p(spacing::CONTROL_INSET)
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(rgb(colors(cx).muted))
                        .hover(|row| row.bg(rgb(colors(cx).hover)))
                        .child(agent_title(cx, account, status))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_checkout_agent(
                                id,
                                path.clone(),
                                account_id.clone(),
                                window,
                                cx,
                            )
                        }))
                }))
            })
    }

    fn project_chat_turn_status(&self, chat: uuid::Uuid) -> TurnStatus {
        match self.project_agents.get(&chat) {
            Some(AgentState::Ready { turn_status, .. }) => *turn_status,
            _ => TurnStatus::Idle,
        }
    }

    fn agent_turn_status(&self, id: &AccountId) -> TurnStatus {
        match self.agents.get(id) {
            Some(AgentState::Ready { turn_status, .. }) => *turn_status,
            _ => TurnStatus::Idle,
        }
    }

    fn agent_row(&self, account: &Account, cx: &Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        const AGENT_ROW_GROUP: &str = "agent-row";
        let id = account.id.clone();
        let selected = self.active.as_ref() == Some(&Tab::Agent(id.clone()));
        let status = match self.agents.get(&id) {
            Some(AgentState::Starting { .. }) => crate::i18n::message!(language, "sessionOpening"),
            Some(AgentState::Ready { .. }) => crate::i18n::message!(language, "sessionOpen"),
            Some(AgentState::Failed(_)) => crate::i18n::message!(language, "sessionFailed"),
            None => crate::i18n::message!(language, "sessionClosed"),
        };
        let menu = self.agent_menu(account, cx);
        let trigger_menu = menu.clone();
        let menu_id = SharedString::from(account.id.clone());
        let status_tooltip = crate::i18n::message!(language, "agentSessionStatus", name = account.name.as_str(), status = status);
        ListItem::new((ElementId::from("agent-row"), SharedString::from(id.clone())))
            .group(AGENT_ROW_GROUP)
            .accessibility_label(account.name.clone())
            .cursor_pointer()
            .my_0p5()
            .min_h(rems(2.))
            .p(spacing::SIDEBAR_INSET)
            .text_sm()
            .rounded_md()
            .selected(selected)
            .child(agent_title(cx, account, self.agent_turn_status(&id)).w_full())
            .tooltip(move |window, cx| Tooltip::new(status_tooltip.clone()).build(window, cx))
            .on_click(
                cx.listener(move |this, _, window, cx| this.open_agent(id.clone(), window, cx)),
            )
            .suffix(move |_, cx| {
                let menu = trigger_menu.clone();
                div()
                    .id((ElementId::from("agent-menu-action"), menu_id.clone()))
                    .flex()
                    .items_center()
                    .when(!selected, |action| {
                        action
                            .invisible()
                            .group_hover(AGENT_ROW_GROUP, |style| style.visible())
                    })
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        icon_control(
                            (ElementId::from("agent-menu"), menu_id.clone()),
                            LucideIcon::Ellipsis,
                            crate::i18n::message!(language, "agentActions"),
                        )
                        .custom(ButtonCustomVariant::new(cx))
                        .xsmall()
                        .tooltip(crate::i18n::message!(language, "agentActions"))
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |popup, _, _| {
                            menu(popup)
                        }),
                    )
            })
            .context_menu(move |popup, _, _| menu(popup))
    }

    fn agent_menu(
        &self,
        account: &Account,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu) -> PopupMenu + Clone + 'static {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let id = account.id.clone();
        let pinned = account.pinned;
        let open = self.tabs.contains(&Tab::Agent(id.clone()));
        let weak = cx.entity().downgrade();
        let inspector_enabled = self.active.as_ref() == Some(&Tab::Agent(id.clone()))
            && matches!(self.agents.get(&id), Some(AgentState::Ready { .. }));
        let inspector = self.inspector;
        // Providers without these features keep them out of the menu.
        let registry = crate::provider::registry();
        let history = registry.supports(&account.provider, crate::provider::Capability::ListConversations);
        let activity = registry.supports(&account.provider, crate::provider::Capability::Activity);
        move |popup| {
            let inspector_items: Vec<_> = [
                (crate::i18n::message!(language, "conversationHistory"), LucideIcon::Clock, Inspector::History, history),
                (crate::i18n::message!(language, "activity"), LucideIcon::Activity, Inspector::Activity, activity),
            ]
            .into_iter()
            .filter(|item| item.3)
            .collect();
            let popup = if inspector_enabled && !inspector_items.is_empty() {
                inspector_items
                .into_iter()
                .fold(popup, |popup, (label, icon, pane, _)| {
                    let weak = weak.clone();
                    let id = id.clone();
                    popup.item(
                        PopupMenuItem::new(label)
                            .icon(Icon::default().path(icon.asset_path()))
                            .checked(inspector == Some(pane))
                            .on_click(move |_, window, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.toggle_inspector(&id, pane, window, cx)
                                });
                            }),
                    )
                })
                .separator()
            } else {
                popup
            };
            popup
                .item(
                    PopupMenuItem::new(crate::i18n::message!(language, "openSession"))
                        .icon(Icon::default().path(LucideIcon::Terminal.asset_path()))
                        .on_click({
                            let weak = weak.clone();
                            let id = id.clone();
                            move |_, window, cx| {
                                let _ = weak.update(cx, |this, cx| this.open_agent(id.clone(), window, cx));
                            }
                        }),
                )
                .item(
                    PopupMenuItem::new(if pinned { crate::i18n::message!(language, "unpinTab") } else { crate::i18n::message!(language, "pinTab") })
                        .icon(Icon::default().path(
                            if pinned { LucideIcon::PinOff } else { LucideIcon::Pin }.asset_path(),
                        ))
                        .checked(pinned)
                        .on_click({
                            let weak = weak.clone();
                            let id = id.clone();
                            move |_, window, cx| {
                                let _ =
                                    weak.update(cx, |this, cx| this.toggle_pin(&id, window, cx));
                            }
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(crate::i18n::message!(language, "rename"))
                        .icon(Icon::default().path(LucideIcon::Pencil.asset_path()))
                        .on_click({
                            let weak = weak.clone();
                            let id = id.clone();
                            move |_, window, cx| {
                                let _ = weak.update(cx, |this, cx| this.edit(id.clone(), window, cx));
                            }
                        }),
                )
                .item(
                    PopupMenuItem::new(crate::i18n::message!(language, "closeTab"))
                        .icon(Icon::default().path(LucideIcon::X.asset_path()))
                        .disabled(pinned || !open)
                        .on_click({
                            let weak = weak.clone();
                            let tab = Tab::Agent(id.clone());
                            move |_, window, cx| {
                                let _ =
                                    weak.update(cx, |this, cx| this.close(tab.clone(), window, cx));
                            }
                        }),
                )
        }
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
            .h(crate::theme::ui_rem(46.))
            .overflow_x_scroll()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .bg(rgb(colors(cx).chrome))
            .border_b_1()
            .border_color(rgb(colors(cx).border))
            .children(self.visible_tabs().filter_map(|tab| {
                let (id, name, account) = match tab {
                    Tab::Agent(id) => {
                        let account = self.agent(id)?;
                        let label = match self.agents.get(id) {
                            Some(AgentState::Ready { conversation_title: Some(title), .. }) => {
                                title.trim().to_owned()
                            }
                            _ => crate::i18n::message!(language, "untitledConversation"),
                        };
                        (format!("agent-{id}"), label, Some(account))
                    }
                    Tab::ProjectChat { project, chat } => {
                        let account = self.project_chat_account(*project, *chat)?;
                        let name = match self.project_agents.get(chat) {
                            Some(AgentState::Ready { conversation_title: Some(title), .. }) => title.trim().to_owned(),
                            _ => account.name.clone(),
                        };
                        (format!("project-chat-{chat}"), name, Some(account))
                    }
                    Tab::Terminal(id) => (
                        id.to_string(),
                        self.terminals.iter().find(|row| row.0 == *id)?.1.localized(language),
                        None,
                    ),
                };
                let id = SharedString::from(id);
                let selected = self.active.as_ref() == Some(tab);
                let select = tab.clone();
                let close = tab.clone();
                let name = SharedString::from(name.split_whitespace().collect::<Vec<_>>().join(" "));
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
                    .width > title_width;
                let title = div().min_w_0().max_w(TITLE_WIDTH).truncate().child(name.clone());
                let label = match account {
                    Some(account) => provider_title(
                        cx,
                        &account.provider,
                        match tab {
                            Tab::ProjectChat { chat, .. } => self.project_chat_turn_status(*chat),
                            _ => self.agent_turn_status(&account.id),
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
                    .when(!self.is_pinned(tab), |content| {
                        content.child(
                            div()
                                .id((ElementId::from("close-tab-action"), id.clone()))
                                .flex()
                                .items_center()
                                .flex_shrink_0()
                                .when(!selected, |action| {
                                    action.invisible().group_hover(TAB_GROUP, |style| style.visible())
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
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.close(close.clone(), window, cx);
                                    })),
                                ),
                        )
                    });
                Some(
                    ListItem::new((ElementId::from("select-tab"), id.clone()))
                        .group(TAB_GROUP)
                        .accessibility_label(name.clone())
                        .when(truncated, |item| {
                            item.tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
                        })
                        .cursor_pointer()
                        .flex_shrink_0()
                        .h(rems(1.875))
                        .p(spacing::CONTROL_INSET)
                        .rounded_md()
                        .text_sm()
                        .line_height(rems(1.25))
                        .selected(selected)
                        .when(selected, |item| item.bg(rgb(colors(cx).selected)))
                        .child(content)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.activate(select.clone(), window, cx)
                        })),
                )
            }))
            .child(
                icon_control("add-terminal", LucideIcon::Plus, crate::i18n::message!(language, "openTerminal"))
                    .tooltip(crate::i18n::message!(language, "openTerminal"))
                    .on_click(cx.listener(|this, _, window, cx| this.terminal_tab(window, cx))),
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
            Tab::Agent(id) => self.agent_view(id, cx).into_any_element(),
            Tab::ProjectChat { project, chat } => match self.project_agents.get(chat) {
                Some(AgentState::Ready { terminal, .. }) => self.terminal_surface(terminal).into_any_element(),
                Some(AgentState::Failed(error)) => {
                    let (project, chat) = (*project, *chat);
                    message(cx, error.localized(language))
                        .child(control("retry-project-chat", crate::i18n::message!(language, "tryAgain"))
                            .on_click(cx.listener(move |this, _, window, cx| this.start_project_chat(project, chat, window, cx))))
                        .into_any_element()
                }
                _ => message(cx, crate::i18n::message!(language, "openingAgentSession")).into_any_element(),
            },
        };
        let main = self.main_terminal(tab);
        let split = self
            .split_terminals
            .iter()
            .find(|split| &split.owner == tab);
        let vertical = split.is_some_and(|split| split.direction == SplitDirection::Down);
        let expanded = split.and_then(|split| split.expanded);
        let ratio = split.map_or(0.5, |split| split.ratio);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .justify_end()
                    .border_b_1()
                    .border_color(rgb(colors(cx).border))
                    .p(spacing::CONTROL_INSET)
                    .when(main.is_some() || split.is_some(), |bar| {
                        bar.child(self.terminal_search(cx))
                    })
                    .when(split.is_none(), |bar| {
                        bar.child(
                            icon_control(
                                "open-split-terminal",
                                LucideIcon::PanelRightOpen,
                                crate::i18n::message!(language, "splitTerminalRight"),
                            )
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.open_split_terminal(SplitDirection::Right, window, cx)
                                },
                            )),
                        )
                    }),
            )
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
                                .min_w_0()
                                .min_h_0()
                                .overflow_hidden()
                                .when(split.is_some() && expanded.is_none(), |pane| {
                                    pane.flex_shrink_0()
                                        .when(vertical, |pane| pane.h(relative(ratio)))
                                        .when(!vertical, |pane| pane.w(relative(ratio)))
                                })
                                .when(split.is_none() || expanded.is_some(), |pane| pane.flex_1())
                                .child(content),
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
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .child(
                                    div().flex().justify_end().flex_shrink_0().px_2().child(
                                        icon_control(
                                            "close-split-terminal",
                                            LucideIcon::X,
                                            crate::i18n::message!(language, "closeSplitTerminal"),
                                        )
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.close_split_terminal(window, cx)
                                            }),
                                        ),
                                    ),
                                )
                                .child(div().flex_1().min_h_0().child(self.terminal_surface(view))),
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
                icon_control("find-terminal", LucideIcon::Search, crate::i18n::message!(language, "searchTerminal")).on_click(
                    cx.listener(|this, _, window, cx| {
                        if this.terminal_find_target.is_some() {
                            this.close_terminal_search(window, cx);
                        } else {
                            this.open_terminal_search(window, cx);
                        }
                    }),
                ),
            )
            .when(self.terminal_find_target.is_some(), |bar| {
                bar.child(
                    div()
                        .w(crate::theme::ui_rem(150.))
                        .child(Input::new(&self.terminal_find).aria_label(crate::i18n::message!(language, "searchTerminal"))),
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
                .child(div().text_xs().text_color(rgb(colors(cx).muted)).child(
                    self.terminal_find_error.map(|error| match error {
                        gpui_terminal::FindError::QueryTooLong { limit } => {
                            crate::i18n::message!(language, "terminalQueryTooLong", limit = limit)
                        }
                        gpui_terminal::FindError::InvalidPattern => {
                            crate::i18n::message!(language, "terminalInvalidPattern")
                        }
                    }).unwrap_or_else(|| {
                        self.terminal_match
                            .map(|(index, total)| crate::i18n::message!(language, "terminalResultPosition", index = index as f64, total = total as f64))
                            .unwrap_or_else(|| crate::i18n::message!(language, "noTerminalResults"))
                    }),
                ))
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
                        PopupMenuItem::new(crate::i18n::message!(language, "insertSnippet", name = snippet.label.as_str())).on_click(
                            move |_, window, cx| {
                                target.update(cx, |view, cx| {
                                    view.focus_handle(cx).focus(window, cx);
                                    view.insert_snippet(&text, cx);
                                });
                            },
                        ),
                    )
                });
                let reset = target.clone();
                menu.item(PopupMenuItem::new(crate::i18n::message!(language, "resetInputModes")).on_click(
                    move |_, window, cx| {
                        reset.update(cx, |view, cx| {
                            view.focus_handle(cx).focus(window, cx);
                            view.reset_input_modes(cx);
                        });
                    },
                ))
            })
    }

    fn agent_view(&self, id: &AccountId, cx: &Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let status = self.agents.get(id);
        let content = match status {
            Some(AgentState::Ready { terminal, .. }) => {
                self.terminal_surface(terminal).into_any_element()
            }
            Some(AgentState::Failed(error)) => {
                let retry_id = id.clone();
                let recovery_id = id.clone();
                message(cx, error.localized(language))
                    .child(control("retry", crate::i18n::message!(language, "tryAgain")).on_click(cx.listener(
                        move |this, _, window, cx| this.start_agent(&retry_id, window, cx),
                    )))
                    .child(
                        control("find-conversations", crate::i18n::message!(language, "chooseExistingConversation")).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.find_conversations(&recovery_id, window, cx)
                            }),
                        ),
                    )
                    .children(
                        self.details
                            .get(id)
                            .and_then(|details| details.conversations.as_ref())
                            .map(|result| match result {
                                Ok(conversations) if conversations.is_empty() => {
                                    message(cx, crate::i18n::message!(language, "noLocalConversations")).into_any_element()
                                }
                                Ok(conversations) => div()
                                    .id("recovery-list")
                                    .max_h(crate::theme::ui_rem(300.))
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .children(conversations.iter().map(|conversation| {
                                        let account = id.clone();
                                        let thread = conversation.id.clone();
                                        control(
                                            (
                                                ElementId::from("resume-thread"),
                                                SharedString::from(thread.clone()),
                                            ),
                                            conversation.title.clone(),
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.start_conversation(
                                                    &account,
                                                    Some(thread.clone()),
                                                    window,
                                                    cx,
                                                );
                                            }),
                                        )
                                    }))
                                    .into_any_element(),
                                Err(error) => message(cx, error.localized(language)).into_any_element(),
                            }),
                    )
                    .into_any_element()
            }
            _ => message(cx, crate::i18n::message!(language, "openingAgentSession")).into_any_element(),
        };
        div().size_full().flex().flex_col().child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .overflow_hidden()
                .child(div().flex_1().min_w_0().overflow_hidden().child(content))
                .when_some(
                    self.inspector
                        .filter(|_| matches!(status, Some(AgentState::Ready { .. }))),
                    |body, pane| body.child(self.inspector_view(id, pane, cx)),
                ),
        )
    }

    fn inspector_view(
        &self,
        id: &AccountId,
        pane: Inspector,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let details = self.details.get(id);
        let timeline = details.and_then(|details| details.timeline.as_ref());
        let refresh_id = id.clone();
        let older_id = id.clone();
        let title = match pane {
            Inspector::History => crate::i18n::message!(language, "conversationHistoryTitle"),
            Inspector::Activity => crate::i18n::message!(language, "receivedDelegations"),
        };
        div()
            .w(crate::theme::ui_rem(306.))
            .max_w(relative(0.48))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(colors(cx).chrome))
            .border_l_1()
            .border_color(rgb(colors(cx).border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p(spacing::PANEL_INSET)
                    .child(div().text_sm().child(title))
                    .child(
                        icon_control(
                            "refresh-history",
                            LucideIcon::RotateCw,
                            crate::i18n::message!(language, "refreshHistory"),
                        )
                        .tooltip(crate::i18n::message!(language, "refresh"))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.refresh_details(&refresh_id, false, window, cx)
                            },
                        )),
                    ),
            )
            .when(pane == Inspector::History, |panel| {
                panel.child(crate::usage_ui::conversation_tokens(
                    cx,
                    crate::i18n::Language::resolve(self.layout.language),
                    self.usage.get(id).and_then(|value| value.tokens.as_ref()),
                ))
            })
            .child(
                div()
                    .id((
                        ElementId::from("session-inspector"),
                        SharedString::from(id.clone()),
                    ))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(spacing::PANEL_INSET)
                    .children(
                        details
                            .and_then(|details| details.error.as_ref())
                            .map(|error| message(cx, error.localized(language))),
                    )
                    .when(
                        timeline.is_none() && details.is_none_or(|details| details.error.is_none()),
                        |panel| panel.child(message(cx, crate::i18n::message!(language, "loading"))),
                    )
                    .when_some(timeline, |panel, timeline| {
                        panel
                            .when(timeline.has_older(), |panel| {
                                panel.child(control("older-turns", crate::i18n::message!(language, "loadEarlierTurns")).on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        this.refresh_details(&older_id, true, window, cx)
                                    }),
                                ))
                            })
                            .child(match pane {
                                Inspector::History => {
                                    let label = self.agent(id)
                                        .and_then(|account| crate::provider::registry().resolve(&account.provider).ok())
                                        .map_or_else(|| crate::i18n::message!(language, "genericAgent"), |adapter| adapter.name().to_owned());
                                    crate::chat::render(cx, language, timeline, label.into()).into_any_element()
                                }
                                Inspector::Activity => crate::chat::render_activity(
                                    cx,
                                    Language::resolve(self.layout.language),
                                    timeline,
                                    self.agent(id).map_or("", |account| account.name.as_str()),
                                )
                                .into_any_element(),
                            })
                    }),
            )
    }

    pub(crate) fn accounts_view(&self, cx: &Context<Self>) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
        let registry = crate::provider::registry();
        let orphans: Vec<_> = self
            .accounts
            .iter()
            .filter(|account| registry.resolve(&account.provider).is_err())
            .collect();
        let planned: Vec<_> = crate::provider::catalog::planned(registry).collect();
        div().id("accounts-view").w_full().child(
            div()
                .max_w(crate::theme::ui_rem(660.))
                .flex()
                .flex_col()
                .gap_6()
                .children(
                    registry
                        .adapters()
                        .map(|adapter| self.provider_section(adapter.as_ref(), cx)),
                )
                .when(!orphans.is_empty(), |view| {
                    view.child(self.unavailable_provider_accounts(cx, &orphans))
                })
                .when(!planned.is_empty(), |view| view.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div().font_weight(FontWeight::SEMIBOLD).child(message!(language, "plannedIntegrations")),
                        )
                        .child(div().flex().flex_wrap().gap_2().children(
                            planned.into_iter().map(|candidate| {
                                control(
                                    (
                                        ElementId::from("planned-provider"),
                                        SharedString::from(candidate.id.to_string()),
                                    ),
                                    candidate.name,
                                )
                                .icon(Icon::default().path(LucideIcon::ExternalLink.asset_path()))
                                .tooltip(message!(language, "openDocumentation"))
                                .on_click(move |_, _, cx| cx.open_url(candidate.documentation))
                            }),
                        )),
                )),
        )
    }

    fn provider_section(
        &self,
        adapter: &dyn crate::provider::ProviderAdapter,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let language = Language::resolve(self.layout.language);
        use crate::provider::{Capability, Support};
        let provider = adapter.id();
        let accounts: Vec<_> = self
            .accounts
            .iter()
            .filter(|account| account.provider == provider)
            .collect();
        let missing = self.provider_cli.get(&provider).is_some_and(Result::is_err);
        let installing = self.installing_cli.contains(&provider);
        div()
            .id(SharedString::from(format!("provider-{provider}")))
            .flex()
            .flex_col()
            .gap_3()
            .p(spacing::PANEL_INSET)
            .rounded_md()
            .border_1()
            .border_color(rgb(colors(cx).border))
            .bg(rgb(colors(cx).surface))
            .shadow(crate::theme::Shadow::Sm.layers(cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(provider_icon(cx, &provider))
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(adapter.name()),
                    )
                    .when_some(
                        crate::provider::catalog::CANDIDATES.iter().find(|candidate| candidate.id == provider),
                        |heading, candidate| heading.child(
                            icon_control(
                                SharedString::from(format!("provider-docs-{provider}")),
                                LucideIcon::ExternalLink,
                                message!(language, "documentation"),
                            )
                            .ml_auto()
                            .tooltip(message!(language, "documentation"))
                            .on_click(move |_, _, cx| cx.open_url(candidate.documentation)),
                        ),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(colors(cx).muted))
                    .child(crate::i18n::translate(language, adapter.description_key(), None)),
            )
            .when(missing || installing, |section| {
                let row = div().flex().items_center();
                let id = provider.clone();
                if adapter.installer().is_some() {
                    section.child(row.child(
                        control(
                            SharedString::from(format!("install-cli-{id}")),
                            if installing { message!(language, "installingCli") } else { message!(language, "installCli") },
                        )
                        .disabled(installing)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.install_provider_cli(id.clone(), window, cx);
                        })),
                    ))
                } else {
                    section.when_some(
                        crate::provider::catalog::CANDIDATES.iter().find(|entry| entry.id == id),
                        |section, entry| section.child(row.child(
                            control(SharedString::from(format!("install-guide-{id}")), message!(language, "installationGuide"))
                                .on_click(move |_, _, cx| cx.open_url(entry.setup)),
                        )),
                    )
                }
            })
            .child(
                div().flex().flex_col().gap_1().children(Capability::ALL.chunks(3).map(|row| {
                    div().flex().gap_4().children(row.iter().map(|&capability| {
                        let (icon, color, text) = match adapter.support(capability) {
                            Support::Supported => (LucideIcon::Check, colors(cx).success, crate::i18n::translate(language, capability.label_key(), None)),
                            Support::Unsupported(reason) => (
                                LucideIcon::Minus,
                                colors(cx).muted,
                                message!(
                                    language, "providerCapabilityExplanation",
                                    capability = crate::i18n::translate(language, capability.label_key(), None),
                                    reason = crate::i18n::translate(language, reason, None),
                                ),
                            ),
                        };
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .gap_2()
                            .text_xs()
                            .child(div().flex_shrink_0().child(
                                Icon::default()
                                    .path(icon.asset_path())
                                    .size(crate::theme::ui_rem(12.))
                                    .text_color(rgb(color)),
                            ))
                            .child(div().flex_1().min_w_0().text_color(rgb(colors(cx).muted)).child(text))
                    }))
                    .children((row.len()..3).map(|_| div().flex_1().min_w_0()))
                })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(message!(language, "accounts")),
                            )
                            .child(
                                control(
                                    (
                                        ElementId::from("add-account"),
                                        SharedString::from(provider.to_string()),
                                    ),
                                    message!(language, "add"),
                                )
                                .primary()
                                .icon(Icon::default().path(LucideIcon::Plus.asset_path()))
                                .disabled(missing || installing)
                                .on_click({
                                    let provider = provider.clone();
                                    cx.listener(move |this, _, window, cx| {
                                        this.begin_account(provider.clone(), window, cx)
                                    })
                                }),
                            ),
                    )
                    .when(accounts.is_empty(), |card| {
                        card.child(
                            div()
                                .text_sm()
                                .text_color(rgb(colors(cx).muted))
                                .child(message!(language, "noAccounts")),
                        )
                    })
                    .when(!accounts.is_empty(), |card| {
                        card.child(self.provider_accounts(&provider, &accounts, cx))
                    }),
            )
    }

    fn unavailable_provider_accounts(&self, cx: &App, accounts: &[&Account]) -> Div {
        let language = Language::resolve(self.layout.language);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(message!(language, "unavailableProviders")),
            )
            .children(accounts.iter().map(|account| {
                let reason = crate::provider::Unavailable::UnknownProvider(account.provider.clone());
                div()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(colors(cx).border))
                    .child(message!(language, "accountAndProvider", account = account.name.as_str(), provider = account.provider.to_string()))
                    .child(div().text_xs().text_color(rgb(colors(cx).muted)).child(reason.localized(language)))
            }))
    }

    pub(crate) fn open_add_account_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        let owner = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, cx| {
            let body = owner.update(cx, |this, cx| {
                let language = Language::resolve(this.layout.language);
                (language, div().flex().flex_col().gap_2()
                    .child(this.account_name_form(cx))
                    .children(this.error.iter().map(|error| {
                        div().text_sm().text_color(rgb(colors(cx).error)).child(error.localized(language))
                    })))
            });
            let Ok((language, body)) = body else { return dialog };
            let close = owner.clone();
            dialog.centered()
                .bg(rgb(colors(cx).surface))
                .w(px(400.).min(window.viewport_size().width * 0.9))
                .title(message!(language, "addAccount"))
                .close_button(false)
                .overlay(true)
                .on_ok(|_, _, _| false)
                .on_close(move |_, window, cx| {
                    let _ = close.update(cx, |this, cx| this.clear_account_edit(window, cx));
                })
                .child(body)
        });
        let input = self.account_name.clone();
        window.on_next_frame(move |window, cx| input.read(cx).focus_handle(cx).focus(window, cx));
    }

    fn account_name_form(&self, cx: &Context<Self>) -> Form {
        let language = Language::resolve(self.layout.language);
        v_form()
            .small()
            .child(field().label(message!(language, "accountName")).child(Input::new(&self.account_name).aria_label(crate::i18n::message!(language, "accountName"))))
            .footer(
                div().flex().items_center().gap_2()
                    .child(
                        control("save-account", message!(language, "add"))
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| this.save_account(window, cx))),
                    )
                    .child(control("cancel-edit", message!(language, "cancel")).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.clear_account_edit(window, cx);
                            window.close_dialog(cx);
                        }),
                    )),
            )
    }

    fn provider_accounts(
        &self,
        provider: &ProviderId,
        accounts: &[&Account],
        cx: &Context<Self>,
    ) -> Accordion {
        let language = Language::resolve(self.layout.language);
        let ids: Vec<_> = accounts.iter().map(|account| account.id.clone()).collect();
        let owner = cx.weak_entity();
        let accordion = Accordion::new(SharedString::from(format!("provider-accounts-{provider}")))
            .w_full()
            .h_auto()
            .small()
            .bordered(false)
            .rounded_md()
            .overflow_hidden()
            .on_toggle_click(move |open, window, cx| {
                let id = open.first().and_then(|&index| ids.get(index)).cloned();
                let _ = owner.update(cx, |this, cx| {
                    this.set_expanded_provider_account(id, window, cx);
                });
            });
        accounts.iter().enumerate().fold(accordion, |accordion, (index, account)| {
            let open = self.expanded_provider_account.as_ref() == Some(&account.id);
            let first = index == 0;
            let last = index + 1 == accounts.len();
            let status = self.browser_logins.get(&account.id).map(|status| match status {
                None => (message!(language, "waitingForSignIn"), colors(cx).muted),
                Some(true) => (message!(language, "connected"), colors(cx).success),
                Some(false) => (message!(language, "signInIncomplete"), colors(cx).error),
            });
            let id = account.id.clone();
            let email = self.usage.get(&id)
                .and_then(|usage| usage.identity.as_ref())
                .map(|identity| identity.email.trim())
                .filter(|email| !email.is_empty());
            let check = self.profile_checks.get(&id);
            let checking = check.is_some_and(Option::is_none);
            let title = div().flex_1().flex().items_center().gap_2().min_w_0()
                .child(
                    div().flex_1().min_w_0().flex().flex_col()
                        .child(div().truncate().text_sm().font_weight(FontWeight::SEMIBOLD)
                            .child(account.name.clone()))
                        .when_some(email, |labels, email| {
                            labels.child(div().truncate().text_xs().text_color(rgb(colors(cx).muted))
                                .child(email.to_owned()))
                        }),
                )
                .when_some(status, |row, (status, color)| {
                    row.child(div().flex_shrink_0().text_xs().text_color(rgb(color)).child(status))
                })
                .child(
                    icon_control(
                        (ElementId::from("check-profile"), SharedString::from(id.clone())),
                        LucideIcon::RefreshCw,
                        message!(language, "testProfile"),
                    )
                    .tooltip(check.map_or_else(|| message!(language, "testProfile"), |result| {
                        match result {
                            None => message!(language, "checkingProfile"),
                            Some(Ok(health)) => health.localized(language),
                            Some(Err(error)) => error.localized(language),
                        }
                    }))
                    .flex_shrink_0()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        if !checking {
                            this.check_profile(id.clone(), window, cx);
                        }
                    })),
                )
                .child(
                    icon_control(
                        (ElementId::from("delete-provider-account"), SharedString::from(account.id.clone())),
                        LucideIcon::Trash2,
                        message!(language, "deleteAccount"),
                    )
                    .tooltip(message!(language, "deleteAccount"))
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .foreground(rgb(colors(cx).error).into())
                            .hover(Hsla::from(rgb(colors(cx).error)).opacity(0.15))
                            .active(Hsla::from(rgb(colors(cx).error)).opacity(0.25)),
                    )
                    .flex_shrink_0()
                    .on_click(cx.listener({
                        let id = account.id.clone();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            if this.deleting_provider_account.is_none() {
                                this.confirm_provider_account_deletion(&id, window, cx);
                            }
                        }
                    })),
                );
            accordion.item(|item| {
                let mut title_style = StyleRefinement::default().cursor_pointer();
                if first {
                    title_style = title_style.rounded_t_md();
                }
                if last && !open {
                    title_style = title_style.rounded_b_md();
                }
                let item = item.title(title)
                    .open(open)
                    .when(first, |item| item.rounded_t_md())
                    .when(last, |item| item.rounded_b_md())
                    .title_style(title_style)
                    .hover(|style| style.bg(rgb(colors(cx).hover)));
                if open { item.child(self.provider_account_form(account, cx)) } else { item }
            })
        })
    }

    fn provider_account_form(&self, account: &Account, cx: &Context<Self>) -> Div {
        let language = Language::resolve(self.layout.language);
        let id = account.id.clone();
        div().flex().flex_col().gap_3()
            .when(self.browser_logins.get(&id) == Some(&Some(false)), |panel| {
                let id = id.clone();
                panel.child(
                    div().flex().child(
                        control("retry-provider-login", message!(language, "retrySignIn"))
                            .on_click(cx.listener(move |this, _, window, cx| this.login(&id, window, cx))),
                    ),
                )
            })
            .child(v_form().small().child(
                field().label(message!(language, "accountName")).child(
                    div().flex().items_center().gap_2()
                        .child(div().w(crate::theme::ui_rem(180.)).min_w_0()
                            .child(Input::new(&self.rename_account_name).aria_label(crate::i18n::message!(language, "accountName")).small()))
                        .child(control("save-provider-account-name", message!(language, "save"))
                            .primary()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.save_account_name(&id, window, cx)
                            }))),
                ),
            ))
            .when_some(self.usage_schedule_input.as_ref(), |panel, input| {
                panel.child(self.usage_schedule_panel(account, input, cx))
            })
    }

    fn confirm_provider_account_deletion(&mut self, id: &AccountId, window: &mut Window, cx: &mut Context<Self>) {
        if self.agent(id).is_none() { return; }
        self.error = None;
        let id = id.clone();
        let owner = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, cx| {
            let Ok((language, deleting, error, account)) = owner.read_with(cx, |this, _| {
                let language = Language::resolve(this.layout.language);
                (
                    language,
                    this.deleting_provider_account.as_ref() == Some(&id),
                    this.error.as_ref().map(|error| error.localized(language)),
                    this.agent(&id).map(|account| account.name.clone()),
                )
            }) else { return dialog };
            let exists = account.is_some();
            let message = account.map(|name| message!(language, "confirmAccountDeletion", account = name));
            let id = id.clone();
            let owner = owner.clone();
            dialog.centered()
                .bg(rgb(colors(cx).surface))
                .w(px(440.).min(window.viewport_size().width * 0.9))
                .title(message!(language, "deleteAccount"))
                .overlay(true)
                .keyboard(!deleting)
                .overlay_closable(!deleting)
                .close_button(false)
                .on_ok(|_, _, _| false)
                .child(div().flex().flex_col().gap_3()
                    .children(message.map(|message| div().text_sm().child(message)))
                    .children(error.map(|error| div().text_sm().text_color(rgb(colors(cx).error)).child(error)))
                    .child(div().flex().justify_end().gap_2()
                        .child(control("cancel-account-deletion", message!(language, "cancel"))
                            .disabled(deleting)
                            .on_click(|_, window, cx| window.close_dialog(cx)))
                        .child(control("confirm-account-deletion", if deleting { message!(language, "deleting") } else { message!(language, "delete") })
                            .danger()
                            .loading(deleting)
                            .disabled(deleting || !exists)
                            .on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.delete_provider_account(id.clone(), window, cx);
                                });
                            }))))
        });
    }

    pub(crate) fn set_expanded_provider_account(
        &mut self,
        id: Option<AccountId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.expanded_provider_account == id {
            return;
        }
        self.expanded_provider_account = id;
        self.usage_schedule_input = None;
        self.editing_usage_window_target = false;
        self.usage_schedule_error = None;
        cx.notify();
        let Some(id) = self.expanded_provider_account.clone() else { return };
        let Some(account) = self.agent(&id) else { return };
        let name = account.name.clone();
        self.rename_account_name.update(cx, |input, cx| input.set_value(name, window, cx));
        if !crate::provider::registry().supports(
            &account.provider,
            crate::provider::Capability::AutomaticUsageWindow,
        ) {
            return;
        }
        let home = account.home.clone();
        let target = self.layout.usage_window_targets.get(&id).copied();
        self.usage_schedule_input = Some(cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("23:00");
            if let Some(target) = target {
                input.set_value(format!("{:02}:{:02}", target / 60, target % 60), window, cx);
            }
            input
        }));
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(async move { automatic_window::history(&home) }).await;
            let _ = this.update_in(cx, |this, _, cx| {
                if let Ok(records) = result {
                    this.usage_schedule_history.entry(id).or_insert(records);
                    cx.notify();
                }
            });
        }).detach();
    }

    fn usage_schedule_panel(
        &self,
        account: &Account,
        input: &Entity<gpui_kit::component::input::InputState>,
        cx: &Context<Self>,
    ) -> Div {
        let language = Language::resolve(self.layout.language);
        let id = account.id.clone();
        let enabled = self.layout.automatic_usage_windows.contains_key(&id);
        let use_target = self.editing_usage_window_target
            || self.layout.usage_window_targets.contains_key(&id);
        let toggle_id = id.clone();
        let target_id = id.clone();
        let input = input.clone();
        let form = v_form().small().child(
            field()
                .child(
                    div().flex().items_center().gap_1()
                    .child(Checkbox::new("usage-window-enabled")
                        .small()
                        .label(message!(language, "enableAutomaticWindow"))
                        .checked(enabled)
                        .cursor_pointer()
                        .on_change(cx.listener(move |this, enabled: &bool, _, cx| {
                            if *enabled {
                                this.layout.automatic_usage_windows.insert(toggle_id.clone(), crate::usage::now());
                                this.request_usage_refresh(cx);
                            } else {
                                this.layout.automatic_usage_windows.remove(&toggle_id);
                                this.editing_usage_window_target = false;
                            }
                            crate::diagnostics::event(
                                "usage.automatic_window.preference",
                                serde_json::json!({"profile": toggle_id, "enabled": enabled}),
                            );
                            this.usage_schedule_error = None;
                            this.persist(cx);
                        })))
                    .child(info_tooltip(
                        cx,
                        "usage-window-help",
                        message!(language, "automaticWindowHelp"),
                    )),
                ),
        );
        let form = if enabled {
            form.child(
                field()
                    .label_indent(false)
                    .child(div().flex().items_center().gap_1()
                    .child(Checkbox::new("usage-window-use-target")
                        .small()
                        .label(message!(language, "useTargetTime"))
                        .checked(use_target)
                        .cursor_pointer()
                        .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                            this.editing_usage_window_target = *checked;
                            this.usage_schedule_error = None;
                            if !*checked {
                                this.layout.usage_window_targets.remove(&target_id);
                                this.request_usage_refresh(cx);
                                this.persist(cx);
                            } else {
                                cx.notify();
                            }
                        })))
                    .child(info_tooltip(
                        cx,
                        "usage-window-target-help",
                        message!(language, "targetTimeHelp"),
                    ))),
            ).child(
                field()
                    .label_indent(false)
                    .visible(use_target)
                    .child(
                        div().flex().items_center().gap_2()
                            .child(div().w(rems(5.)).child(Input::new(&input).small().aria_label(message!(language, "targetTime"))))
                            .child(control("save-usage-window-target", message!(language, "save"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let value = input.read(cx).value();
                                    let value = value.trim();
                                    if let Some(minute) = automatic_window::parse_target(value) {
                                        this.layout.usage_window_targets.insert(id.clone(), minute);
                                        this.layout.automatic_usage_windows.insert(id.clone(), crate::usage::now());
                                        this.editing_usage_window_target = false;
                                    } else {
                                        this.usage_schedule_error = Some(crate::i18n::UiError::message("invalidTargetTime"));
                                        cx.notify();
                                        return;
                                    }
                                    this.usage_schedule_error = None;
                                    this.persist(cx);
                                }))),
                    ),
            )
        } else {
            form
        };
        div().flex().flex_col().gap_2()
            .child(form)
            .children(self.usage_schedule_error.as_ref().map(|error| {
                div().text_sm().text_color(rgb(colors(cx).error)).child(error.localized(language))
            }))
    }
}

fn profile_menu_action(label: impl Into<SharedString>, icon: LucideIcon, enabled: bool, external: bool) -> PopupMenuItem {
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
                row.child(Icon::default().path(LucideIcon::ExternalLink.asset_path())
                    .text_color(rgb(colors(cx).muted)).xsmall())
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
            img(photo).size_full().rounded_full().object_fit(ObjectFit::Cover),
        ),
        None => {
            let initial: String = name.trim().chars().next().unwrap_or('A').to_uppercase().collect();
            avatar.text_xs().font_weight(FontWeight::SEMIBOLD).child(initial)
        }
    }
}

pub(crate) fn provider_icon(cx: &App, provider: &ProviderId) -> Div {
    provider_mark(cx, Some(provider), crate::theme::ui_rem(18.), LucideIcon::Bot)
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
        },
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

fn agent_title(cx: &App, account: &Account, status: TurnStatus) -> Div {
    provider_title(
        cx,
        &account.provider,
        status,
        div().min_w_0().truncate().child(account.name.clone()),
    )
}

fn provider_title(cx: &App, provider: &ProviderId, status: TurnStatus, title: impl IntoElement) -> Div {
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

pub(crate) fn info_tooltip(cx: &App, id: &'static str, explanation: impl Into<SharedString>) -> Stateful<Div> {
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

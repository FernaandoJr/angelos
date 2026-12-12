use gpui_icons::LucideIcon;
use gpui_kit::component::{
    Icon, Selectable, Sizable, TitleBar,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    input::Input,
    list::ListItem,
    menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
    tooltip::Tooltip,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::accounts::{Account, AccountId, Provider};
use crate::workspace::{
    AgentState, CloseTab, CreateWorkspace, ExpandTerminal, FindTerminal, FocusOtherTerminal,
    Inspector, NextWorkspace, PreviousWorkspace, SearchAgents, ShowAccounts, SplitDirection,
    SplitTerminalDown, SplitTerminalRight, Tab, ToggleSidebar, Workspace,
};

use crate::theme::{
    BORDER, CANVAS, CHROME, ERROR, HOVER, MUTED, SELECTED, SUCCESS, SURFACE, TEXT,
};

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
        if let Some(page) = self.settings_page {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(rgb(CHROME))
                .text_color(rgb(TEXT))
                .child(self.title_bar(cx))
                .child(div().flex_1().min_h_0().child(self.settings_view(page, cx)))
                .when(!self.layout.hide_usage_bar, |root| {
                    root.child(self.usage_bar(cx))
                })
                .into_any_element();
        }
        let compact = if window.viewport_size().width
            < crate::theme::ui_rem(720.).to_pixels(window.rem_size())
        {
            !self.narrow_sidebar_open
        } else {
            self.layout.sidebar_collapsed
        };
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
            .bg(rgb(CANVAS))
            .text_color(rgb(TEXT))
            .on_drag_move::<SidebarDrag>(cx.listener(
                |this, event: &DragMoveEvent<SidebarDrag>, window, cx| {
                    let scale = f32::from(this.ui_zoom()) / 100.;
                    let max =
                        (window.viewport_size().width.as_f32() / scale - 430.).clamp(200., 360.);
                    this.layout.sidebar_width =
                        Some((event.event.position.x.as_f32() / scale).clamp(200., max));
                    cx.notify();
                },
            ))
            .on_drop(cx.listener(|this, _: &SidebarDrag, _, cx| this.persist(cx)))
            .child(self.sidebar(compact, cx))
            .when(!compact, |root| {
                root.child(
                    div()
                        .id("sidebar-resize")
                        .w(crate::theme::ui_rem(4.))
                        .flex_shrink_0()
                        .cursor_col_resize()
                        .hover(|style| style.bg(rgb(BORDER)))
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
                                .px_4()
                                .py_2()
                                .text_sm()
                                .text_color(rgb(ERROR))
                                .child(error.clone())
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
            .when(
                self.git_preview.is_none() && self.selected_project.is_some(),
                |root| {
                    root.child(
                        div()
                            .flex_shrink_0()
                            .border_l_1()
                            .border_color(rgb(BORDER))
                            .p_1()
                            .child(
                                icon_control(
                                    "open-git-sidebar",
                                    LucideIcon::PanelRightOpen,
                                    "Abrir painel Git",
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        if let Some(project) = this
                                            .projects
                                            .iter()
                                            .find(|project| {
                                                Some(project.id) == this.selected_project
                                            })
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
                                    },
                                )),
                            ),
                    )
                },
            );
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(CHROME))
            .text_color(rgb(TEXT))
            .child(self.title_bar(cx))
            .child(div().flex_1().min_h_0().child(workspace))
            .when(!self.layout.hide_usage_bar, |root| {
                root.child(self.usage_bar(cx))
            })
            .into_any_element()
    }
}

impl Workspace {
    fn git_sidebar(&self, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        div()
            .w(crate::theme::ui_rem(if compact { 275. } else { 344. }))
            .flex_shrink_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(CHROME))
            .border_l_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .h(crate::theme::ui_rem(36.))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(BORDER))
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
                                    .child("Controle de versão"),
                            ),
                    )
                    .child(
                        icon_control(
                            "close-git-sidebar",
                            LucideIcon::PanelRightClose,
                            "Recolher painel Git",
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.git_preview = None;
                            this.git_diff_file = None;
                            this.git_panel_open = false;
                            this.persist(cx);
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

    fn title_bar(&self, cx: &Context<Self>) -> TitleBar {
        TitleBar::new()
            .flex_shrink_0()
            .bg(rgb(CHROME))
            .border_color(rgb(BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h_full()
                    .px_2()
                    .child(
                        icon_control(
                            "toggle-sidebar",
                            LucideIcon::PanelLeft,
                            "Alternar barra lateral",
                        )
                        .tooltip("Alternar barra lateral")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.toggle_sidebar(window, cx)),
                        ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Angelos"),
                    ),
            )
    }

    fn sidebar(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let workspace = cx.weak_entity();
        let projects = self.projects.clone();
        let add_project = icon_control("add-project", LucideIcon::Plus, "Adicionar projeto")
            .tooltip("Adicionar projeto")
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |popup, _, _| {
                let add_target = workspace.clone();
                let clone_target = workspace.clone();
                let popup = popup
                    .item(PopupMenuItem::new("Adicionar repositório local…").on_click(
                        move |_, window, cx| {
                            let _ =
                                add_target.update(cx, |this, cx| this.register_project(window, cx));
                        },
                    ))
                    .item(
                        PopupMenuItem::new("Clonar por URL…").on_click(move |_, _, cx| {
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
                        PopupMenuItem::new(format!("Novo workspace · {}", project.name)).on_click(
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
            .w(crate::theme::ui_rem(if compact {
                54.
            } else {
                self.layout.sidebar_width.unwrap_or(248.)
            }))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(CHROME))
            .border_r_1()
            .border_color(rgb(BORDER))
            .when(!compact, |sidebar| {
                sidebar.child(div().mx_3().mt_3().mb_3().child(Input::new(&self.search)))
            })
            .child(
                div()
                    .id("agent-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_2()
                            .when(!compact, |row| {
                                row.child(div().text_xs().text_color(rgb(MUTED)).child("Projetos"))
                            })
                            .child(add_project),
                    )
                    .when(!compact, |list| {
                        list.children(
                            self.projects
                                .iter()
                                .filter(|project| project.name.to_lowercase().contains(&query))
                                .map(|project| self.project_sidebar_row(project, cx)),
                        )
                        .child(
                            div()
                                .px_2()
                                .pt_2()
                                .pb_1()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child("Agentes"),
                        )
                    })
                    .children(
                        self.accounts
                            .iter()
                            .filter(|account| {
                                compact || account.name.to_lowercase().contains(&query)
                            })
                            .map(|account| self.agent_row(account, compact, cx)),
                    ),
            )
            .child(
                div().p_2().border_t_1().border_color(rgb(BORDER)).child(
                    icon_control("accounts", LucideIcon::Settings, "Configurações")
                        .when(!compact, |button| button.label("Configurações"))
                        .tooltip("Configurações")
                        .on_click(cx.listener(|this, _, window, cx| this.settings(window, cx))),
                ),
            )
    }

    fn project_sidebar_row(
        &self,
        project: &crate::projects::Project,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let id = project.id;
        let row_project = project.clone();
        let menu_project = project.clone();
        let target = cx.weak_entity();
        let expanded = self.expanded_projects.contains(&id);
        const PROJECT_ROW_GROUP: &str = "project-row";
        let selected = self.layout.selected_project == Some(id);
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
                    .p_2()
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
                        if !this.expanded_projects.remove(&id) {
                            this.expanded_projects.insert(id);
                            this.refresh_project(row_project.clone(), window, cx);
                        }
                        cx.notify();
                    }))
                    .suffix(move |_, cx| {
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
                                        "Revisar sugestões",
                                    )
                                    .custom(ButtonCustomVariant::new(cx))
                                    .xsmall()
                                    .label(count.to_string())
                                    .tooltip("Revisar sugestões de arquivamento")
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
                                            "Ações do projeto",
                                        )
                                        .custom(ButtonCustomVariant::new(cx))
                                        .xsmall()
                                        .tooltip("Ações do projeto")
                                        .dropdown_menu_with_anchor(
                                            Anchor::TopRight,
                                            move |menu, _, _| {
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
                                                menu.item(
                                                    PopupMenuItem::new("Novo workspace…")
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
                                                    PopupMenuItem::new("Preferências…")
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
                                                    PopupMenuItem::new("Importar worktree…")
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
                                                    PopupMenuItem::new("Arquivados e ausentes…")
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
                                                        "Revisar arquivamento em lote…",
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
                                                    PopupMenuItem::new("Ocultar da barra lateral")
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
                        .ml_3()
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
                                    .text_color(rgb(ERROR))
                                    .child("Repositório indisponível")
                                    .into_any_element(),
                            ],
                            None => vec![
                                div()
                                    .px_2()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child("Carregando workspaces…")
                                    .into_any_element(),
                            ],
                        }),
                )
            })
    }

    fn checkout_sidebar_row(
        &self,
        project: &crate::projects::Project,
        index: usize,
        checkout: &crate::git::Checkout,
        cx: &Context<Self>,
    ) -> impl IntoElement {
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
            Some("Ausente")
        } else if checkout.locked {
            Some("Bloqueado")
        } else if index == 0 {
            Some("Principal")
        } else if checkout.imported {
            Some("Importado")
        } else if !checkout.managed {
            Some("Externo")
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
            .p_2()
            .rounded_md()
            .when(available && !active, |row| {
                row.hover(|row| row.bg(rgb(HOVER)))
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
                                        .bg(rgb(CHROME))
                                        .text_size(crate::theme::ui_rem(10.))
                                        .line_height(rems(1.))
                                        .text_color(rgb(MUTED))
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
                            .text_color(rgb(MUTED))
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
                            "Abrir agente padrão",
                        )
                        .tooltip(format!("Abrir {}", agent.name))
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
                                "Ações do workspace",
                            )
                            .custom(ButtonCustomVariant::new(cx))
                            .xsmall()
                            .tooltip("Ações do workspace")
                            .dropdown_menu_with_anchor(
                                Anchor::TopRight,
                                move |menu, _, _| {
                                    let archive = target.clone();
                                    let archive_project = menu_project.clone();
                                    let archive_path = menu_path.clone();
                                    let menu = if can_archive {
                                        menu.item(PopupMenuItem::new("Arquivar…").on_click(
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
                                        "Mostrar no gerenciador de arquivos".to_owned(),
                                        None,
                                    ))
                                    .chain(editor_apps.iter().map(|app| {
                                        (format!("Abrir com {}", app.name), Some(app.clone()))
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
                                            PopupMenuItem::new(format!(
                                                "Abrir agente · {}",
                                                account.name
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
            .border_color(rgb(if active { MUTED } else { BORDER }))
            .bg(rgb(if active { SELECTED } else { SURFACE }))
            .child(header)
            .when(available, |card| {
                card.children(sessions.into_iter().map(|(session, account)| {
                    let account_id = account.id.clone();
                    let path = checkout.path.clone();
                    div()
                        .id(SharedString::from(format!(
                            "checkout-session-{}",
                            session.id
                        )))
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .hover(|row| row.bg(rgb(HOVER)))
                        .child(agent_title(account))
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

    fn agent_row(&self, account: &Account, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        const AGENT_ROW_GROUP: &str = "agent-row";
        let id = account.id.clone();
        let selected = self.active.as_ref() == Some(&Tab::Agent(id.clone()));
        let status = match self.agents.get(&id) {
            Some(AgentState::Starting { .. }) => "Abrindo",
            Some(AgentState::Ready { .. }) => "Sessão aberta",
            Some(AgentState::Failed(_)) => "Falha na sessão",
            None => "Sessão fechada",
        };
        let title = if compact {
            let initial = account.name.chars().next()
                .map(|letter| letter.to_uppercase().to_string())
                .unwrap_or_default();
            div().w_full().text_center().child(initial)
        } else {
            agent_title(account).w_full()
        };
        let menu = self.agent_menu(account, cx);
        let menu_id = SharedString::from(account.id.clone());
        let status_tooltip = format!("{} · {status}", account.name);
        ListItem::new((ElementId::from("agent-row"), SharedString::from(id.clone())))
            .group(AGENT_ROW_GROUP)
            .accessibility_label(account.name.clone())
            .cursor_pointer()
            .my_0p5()
            .min_h(rems(2.))
            .p_2()
            .text_sm()
            .rounded_md()
            .selected(selected)
            .child(title)
            .tooltip(move |window, cx| Tooltip::new(status_tooltip.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_agent(id.clone(), window, cx)
            }))
            .when(!compact, |row| {
                let menu = menu.clone();
                row.suffix(move |_, cx| {
                    let menu = menu.clone();
                    div()
                        .id((ElementId::from("agent-menu-action"), menu_id.clone()))
                        .flex()
                        .items_center()
                        .when(!selected, |action| {
                            action.invisible().group_hover(AGENT_ROW_GROUP, |style| style.visible())
                        })
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            icon_control(
                                (ElementId::from("agent-menu"), menu_id.clone()),
                                LucideIcon::Ellipsis,
                                "Ações do agente",
                            )
                            .custom(ButtonCustomVariant::new(cx))
                            .xsmall()
                            .tooltip("Ações do agente")
                            .dropdown_menu_with_anchor(Anchor::TopRight, move |popup, _, _| menu(popup)),
                        )
                })
            })
            .context_menu(move |popup, _, _| menu(popup))
    }

    fn agent_menu(
        &self,
        account: &Account,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu) -> PopupMenu + Clone + 'static {
        let id = account.id.clone();
        let pinned = account.pinned;
        let open = self.tabs.contains(&Tab::Agent(id.clone()));
        let weak = cx.entity().downgrade();
        let inspector_enabled = self.active.as_ref() == Some(&Tab::Agent(id.clone()))
            && matches!(self.agents.get(&id), Some(AgentState::Ready { .. }));
        let inspector = self.inspector;
        move |popup| {
            let popup = if inspector_enabled {
                [
                    ("Histórico", LucideIcon::Clock, Inspector::History),
                    ("Atividade", LucideIcon::Activity, Inspector::Activity),
                ]
                .into_iter()
                .fold(popup, |popup, (label, icon, pane)| {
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
                    PopupMenuItem::new("Abrir sessão")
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
                    PopupMenuItem::new(if pinned { "Desafixar aba" } else { "Fixar aba" })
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
                    PopupMenuItem::new("Renomear")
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
                    PopupMenuItem::new("Fechar aba")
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
            .bg(rgb(CHROME))
            .border_b_1()
            .border_color(rgb(BORDER))
            .children(self.tabs.iter().filter_map(|tab| {
                let (id, name, account) = match tab {
                    Tab::Agent(id) => {
                        let account = self.agent(id)?;
                        let label = match self.agents.get(id) {
                            Some(AgentState::Ready { conversation_title: Some(title), .. }) => {
                                title.trim().to_owned()
                            }
                            _ => "Conversa sem título".to_owned(),
                        };
                        (format!("agent-{id}"), label, Some(account))
                    }
                    Tab::Terminal(id) => (
                        id.to_string(),
                        self.terminals.iter().find(|row| row.0 == *id)?.1.clone(),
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
                    color: rgb(TEXT).into(),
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
                    Some(account) => provider_title(account.provider(), title),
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
                                        "Fechar aba",
                                    )
                                    .custom(ButtonCustomVariant::new(cx))
                                    .xsmall()
                                    .tooltip("Fechar aba")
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
                        .px_2()
                        .py_0()
                        .rounded_md()
                        .text_sm()
                        .line_height(rems(1.25))
                        .selected(selected)
                        .when(selected, |item| item.bg(rgb(SELECTED)))
                        .child(content)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.activate(select.clone(), window, cx)
                        })),
                )
            }))
            .child(
                icon_control("add-terminal", LucideIcon::Plus, "Abrir terminal")
                    .tooltip("Abrir terminal")
                    .on_click(cx.listener(|this, _, window, cx| this.terminal_tab(window, cx))),
            )
    }

    fn active_content(&self, cx: &Context<Self>) -> AnyElement {
        let Some(tab) = &self.active else {
            return self.welcome(cx).into_any_element();
        };
        let content = match tab {
            Tab::Terminal(id) => self.terminals.iter().find(|row| row.0 == *id).map_or_else(
                || div().into_any_element(),
                |row| match &row.2 {
                    Ok(terminal) => self.terminal_surface(terminal).into_any_element(),
                    Err(error) => message(error.clone()).into_any_element(),
                },
            ),
            Tab::Agent(id) => self.agent_view(id, cx).into_any_element(),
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
                    .border_color(rgb(BORDER))
                    .px_2()
                    .when(main.is_some() || split.is_some(), |bar| {
                        bar.child(self.terminal_search(cx))
                    })
                    .when(split.is_none(), |bar| {
                        bar.child(
                            icon_control(
                                "open-split-terminal",
                                LucideIcon::PanelRightOpen,
                                "Dividir terminal à direita",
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
                                    .bg(rgb(BORDER))
                                    .hover(|style| style.bg(rgb(SELECTED)))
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
                                            "Fechar terminal auxiliar",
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
        div()
            .id("terminal-search")
            .flex()
            .items_center()
            .justify_end()
            .gap_1()
            .child(
                icon_control("find-terminal", LucideIcon::Search, "Buscar no terminal").on_click(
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
                        .child(Input::new(&self.terminal_find)),
                )
                .child(
                    action_button("terminal-search-case")
                        .small()
                        .ghost()
                        .label("Aa")
                        .tooltip("Diferenciar maiúsculas e minúsculas")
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
                        .tooltip("Expressão regular")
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
                        "Resultado anterior",
                    )
                    .on_click(
                        cx.listener(|this, _, _, cx| this.find_terminal_text(true, false, cx)),
                    ),
                )
                .child(
                    icon_control(
                        "next-terminal-match",
                        LucideIcon::ChevronDown,
                        "Próximo resultado",
                    )
                    .on_click(
                        cx.listener(|this, _, _, cx| this.find_terminal_text(false, false, cx)),
                    ),
                )
                .child(div().text_xs().text_color(rgb(MUTED)).child(
                    self.terminal_find_error.clone().unwrap_or_else(|| {
                        self.terminal_match
                            .map(|(index, total)| format!("{index}/{total}"))
                            .unwrap_or_else(|| "0 resultados".to_owned())
                    }),
                ))
            })
    }

    fn terminal_surface(&self, terminal: &Entity<crate::workspace::Terminal>) -> impl IntoElement {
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
            .p(crate::theme::ui_rem(8.))
            .bg(rgb(CANVAS))
            .child(terminal.clone())
            .context_menu(move |menu, _, _| {
                let menu = snippets.iter().fold(menu, |menu, snippet| {
                    let text = snippet.text.clone();
                    let target = target.clone();
                    menu.item(
                        PopupMenuItem::new(format!("Inserir {}", snippet.label)).on_click(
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
                menu.item(PopupMenuItem::new("Restaurar modos de entrada").on_click(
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
        let status = self.agents.get(id);
        let content = match status {
            Some(AgentState::Ready { terminal, .. }) => {
                self.terminal_surface(terminal).into_any_element()
            }
            Some(AgentState::Failed(error)) => {
                let retry_id = id.clone();
                let recovery_id = id.clone();
                message(error.clone())
                    .child(control("retry", "Tentar novamente").on_click(cx.listener(
                        move |this, _, window, cx| this.start_agent(&retry_id, window, cx),
                    )))
                    .child(
                        control("find-conversations", "Escolher conversa existente").on_click(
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
                                    message("Nenhuma conversa local encontrada.").into_any_element()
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
                                Err(error) => message(error.clone()).into_any_element(),
                            }),
                    )
                    .into_any_element()
            }
            _ => message("Abrindo sessão do Codex…").into_any_element(),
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
        let details = self.details.get(id);
        let timeline = details.and_then(|details| details.timeline.as_ref());
        let refresh_id = id.clone();
        let older_id = id.clone();
        let title = match pane {
            Inspector::History => "Histórico da conversa",
            Inspector::Activity => "Delegações recebidas",
        };
        div()
            .w(crate::theme::ui_rem(306.))
            .max_w(relative(0.48))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(CHROME))
            .border_l_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .child(div().text_sm().child(title))
                    .child(
                        icon_control(
                            "refresh-history",
                            LucideIcon::RotateCw,
                            "Atualizar histórico",
                        )
                        .tooltip("Atualizar")
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.refresh_details(&refresh_id, false, window, cx)
                            },
                        )),
                    ),
            )
            .when(pane == Inspector::History, |panel| {
                panel.child(crate::usage_ui::conversation_tokens(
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
                    .px_3()
                    .children(
                        details
                            .and_then(|details| details.error.as_ref())
                            .map(|error| message(error.clone())),
                    )
                    .when(
                        timeline.is_none() && details.is_none_or(|details| details.error.is_none()),
                        |panel| panel.child(message("Carregando…")),
                    )
                    .when_some(timeline, |panel, timeline| {
                        panel
                            .when(timeline.has_older(), |panel| {
                                panel.child(control("older-turns", "Carregar anteriores").on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        this.refresh_details(&older_id, true, window, cx)
                                    }),
                                ))
                            })
                            .child(match pane {
                                Inspector::History => {
                                    crate::chat::render(timeline).into_any_element()
                                }
                                Inspector::Activity => crate::chat::render_activity(
                                    timeline,
                                    self.agent(id).map_or("", |account| account.name.as_str()),
                                )
                                .into_any_element(),
                            })
                    }),
            )
    }

    pub(crate) fn accounts_view(&self, cx: &Context<Self>) -> impl IntoElement {
        div().id("accounts-view").w_full().child(
            div()
                .max_w(crate::theme::ui_rem(660.))
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Codex"),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child("Cada agente usa o próprio login do Codex."),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .py_2()
                        .child(
                            div()
                                .w(crate::theme::ui_rem(230.))
                                .child(Input::new(&self.account_name)),
                        )
                        .child(
                            control(
                                "save-account",
                                if self.editing.is_some() {
                                    "Salvar nome"
                                } else {
                                    "Adicionar conta"
                                },
                            )
                            .primary()
                            .on_click(
                                cx.listener(|this, _, window, cx| this.save_account(window, cx)),
                            ),
                        )
                        .when(self.editing.is_some(), |row| {
                            row.child(control("cancel-edit", "Cancelar").on_click(cx.listener(
                                |this, _, window, cx| this.clear_account_edit(window, cx),
                            )))
                        }),
                )
                .children(self.accounts.iter().map(|account| {
                    let id = account.id.clone();
                    let menu = self.agent_menu(account, cx);
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(BORDER))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px_2()
                                .child(account.name.clone())
                                .when_some(self.profile_checks.get(&id), |row, result| {
                                    row.child(div().text_xs().text_color(rgb(MUTED)).child(
                                        result.as_deref().unwrap_or("Verificando…").to_owned(),
                                    ))
                                }),
                        )
                        .child(
                            icon_control(
                                (
                                    ElementId::from("check-profile"),
                                    SharedString::from(id.clone()),
                                ),
                                LucideIcon::RefreshCw,
                                "Testar perfil",
                            )
                            .tooltip("Testar perfil")
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _, window, cx| {
                                    this.check_profile(id.clone(), window, cx)
                                }
                            })),
                        )
                        .when_some(self.browser_logins.get(&id), |row, result| match result {
                            None => row.child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child("Aguardando login no navegador…"),
                            ),
                            Some(true) => row
                                .child(div().text_xs().text_color(rgb(SUCCESS)).child("Conectado")),
                            Some(false) => row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(ERROR))
                                            .child("Login não concluído"),
                                    )
                                    .child(
                                        control(
                                            (
                                                ElementId::from("retry-login"),
                                                SharedString::from(id.clone()),
                                            ),
                                            "Tentar novamente",
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.login(&id, window, cx)
                                            }),
                                        ),
                                    ),
                            ),
                        })
                        .child(
                            icon_control(
                                (
                                    ElementId::from("account-menu"),
                                    SharedString::from(account.id.clone()),
                                ),
                                LucideIcon::Ellipsis,
                                "Ações da conta",
                            )
                            .tooltip("Ações da conta")
                            .dropdown_menu_with_anchor(Anchor::TopRight, move |popup, _, _| {
                                menu(popup)
                            }),
                        )
                })),
        )
    }
}

fn provider_icon(provider: Provider) -> Icon {
    let path = match provider {
        Provider::Codex => "icons/angelos-openai.svg",
    };
    Icon::default().path(path).size(crate::theme::ui_rem(13.))
}

fn agent_title(account: &Account) -> Div {
    provider_title(
        account.provider(),
        div().min_w_0().truncate().child(account.name.clone()),
    )
}

fn provider_title(provider: Provider, title: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .justify_start()
        .min_w_0()
        .gap_1p5()
        .child(
            div().flex().items_center().justify_center().flex_shrink_0()
                .child(provider_icon(provider)),
        )
        .child(title)
}

fn control(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    action_button(id).label(label).ghost().small()
}

fn message(text: impl Into<SharedString>) -> Div {
    div()
        .p_6()
        .flex()
        .flex_col()
        .items_start()
        .gap_3()
        .text_color(rgb(MUTED))
        .child(text.into())
}

pub(crate) fn icon_control(
    id: impl Into<ElementId>,
    icon: LucideIcon,
    label: &'static str,
) -> Button {
    action_button(id)
        .icon(Icon::default().path(icon.asset_path()))
        .accessibility_label(label)
        .ghost()
        .small()
}

pub(crate) fn action_button(id: impl Into<ElementId>) -> Button {
    Button::new(id).cursor_pointer()
}

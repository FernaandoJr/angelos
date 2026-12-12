use gpui_icons::LucideIcon;
use gpui_kit::component::{
    Icon, Selectable, Sizable, TitleBar,
    button::{Button, ButtonVariants},
    input::Input,
    menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::accounts::{Account, AccountId};
use crate::workspace::{
    AgentState, CloseTab, CreateWorkspace, FindTerminal, Inspector, NextWorkspace,
    PreviousWorkspace, SearchAgents, ShowAccounts, Tab, ToggleSidebar, Workspace,
};

use crate::theme::{
    BORDER, CANVAS, CHROME, ERROR, HOVER, MUTED, SELECTED, SUCCESS, SURFACE, TEXT, WARNING,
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
        let compact = if window.viewport_size().width < px(720.) {
            !self.narrow_sidebar_open
        } else {
            self.layout.sidebar_collapsed
        };
        let workspace = div()
            .key_context("Angelos")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &FindTerminal, window, cx| {
                if this.active.is_some() {
                    this.terminal_find_open = true;
                    this.terminal_find
                        .read(cx)
                        .focus_handle(cx)
                        .focus(window, cx);
                    cx.notify();
                }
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
                    let max = (window.viewport_size().width.as_f32() - 430.).clamp(200., 360.);
                    this.layout.sidebar_width =
                        Some(event.event.position.x.as_f32().clamp(200., max));
                    cx.notify();
                },
            ))
            .on_drop(cx.listener(|this, _: &SidebarDrag, _, cx| this.persist(cx)))
            .child(self.sidebar(compact, cx))
            .when(!compact, |root| {
                root.child(
                    div()
                        .id("sidebar-resize")
                        .w(px(4.))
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
                    .child(self.tab_bar(cx))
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
            .w(px(if compact { 275. } else { 344. }))
            .flex_shrink_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(CHROME))
            .border_l_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .h(px(36.))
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
            .w(px(if compact {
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
        div()
            .mb_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .id(SharedString::from(format!("project-{id}")))
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .rounded_md()
                            .px_2()
                            .py_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .hover(|row| row.bg(rgb(HOVER)))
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
                                    .size(px(13.)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(project.name.clone()),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if !this.expanded_projects.remove(&id) {
                                    this.expanded_projects.insert(id);
                                    this.refresh_project(row_project.clone(), window, cx);
                                }
                                cx.notify();
                            })),
                    )
                    .when_some(
                        self.archive_counts
                            .get(&id)
                            .copied()
                            .filter(|count| *count > 0),
                        |row, count| {
                            let project = project.clone();
                            row.child(
                                icon_control(
                                    SharedString::from(format!("scan-{id}")),
                                    LucideIcon::Archive,
                                    "Revisar sugestões",
                                )
                                .label(count.to_string())
                                .tooltip("Revisar sugestões de arquivamento")
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.review_archive_batch(project.clone(), window, cx)
                                    },
                                )),
                            )
                        },
                    )
                    .child(
                        icon_control(
                            SharedString::from(format!("project-menu-{id}")),
                            LucideIcon::Ellipsis,
                            "Ações do projeto",
                        )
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
                                menu.item(PopupMenuItem::new("Novo workspace…").on_click(
                                    move |_, window, cx| {
                                        let _ = create.update(cx, |this, cx| {
                                            this.begin_project_worktree(
                                                new_project.clone(),
                                                window,
                                                cx,
                                            )
                                        });
                                    },
                                ))
                                .item(PopupMenuItem::new("Preferências…").on_click(
                                    move |_, window, cx| {
                                        let _ = edit.update(cx, |this, cx| {
                                            this.select_project(edit_project.clone(), window, cx);
                                            this.edit_project_preferences(
                                                &edit_project,
                                                window,
                                                cx,
                                            );
                                        });
                                    },
                                ))
                                .item(PopupMenuItem::new("Importar worktree…").on_click(
                                    move |_, window, cx| {
                                        let _ = import.update(cx, |this, cx| {
                                            this.import_project_checkout(id, window, cx)
                                        });
                                    },
                                ))
                                .item(PopupMenuItem::new("Arquivados e ausentes…").on_click(
                                    move |_, window, cx| {
                                        let _ = archives.update(cx, |this, cx| {
                                            this.select_project(
                                                archive_project.clone(),
                                                window,
                                                cx,
                                            );
                                            this.show_archived = true;
                                            cx.notify();
                                        });
                                    },
                                ))
                                .item(
                                    PopupMenuItem::new("Revisar arquivamento em lote…").on_click(
                                        move |_, window, cx| {
                                            let _ = batch.update(cx, |this, cx| {
                                                this.review_archive_batch(
                                                    batch_project.clone(),
                                                    window,
                                                    cx,
                                                )
                                            });
                                        },
                                    ),
                                )
                                .item(
                                    PopupMenuItem::new("Ocultar da barra lateral").on_click(
                                        move |_, window, cx| {
                                            let _ = hide.update(cx, |this, cx| {
                                                this.hide_project(id, window, cx)
                                            });
                                        },
                                    ),
                                )
                            },
                        ),
                    ),
            )
            .when(expanded, |row| {
                row.child(
                    div()
                        .ml_3()
                        .pl_2()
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
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id(SharedString::from(format!("checkout-{id}-{index}")))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .flex_col()
                    .items_start()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .w_full()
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
                                        .text_size(px(10.))
                                        .text_color(rgb(MUTED))
                                        .child(badge),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .w_full()
                            .items_center()
                            .text_color(rgb(MUTED))
                            .child(
                                Icon::default()
                                    .path(LucideIcon::GitBranch.asset_path())
                                    .size(px(11.)),
                            )
                            .child(div().truncate().child(branch)),
                    )
                    .when(available, |row| {
                        row.cursor_pointer()
                            .hover(|row| row.bg(rgb(HOVER)))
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
                    icon_control(
                        SharedString::from(format!("checkout-menu-{id}-{index}")),
                        LucideIcon::Ellipsis,
                        "Ações do workspace",
                    )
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
                            .chain(
                                editor_apps.iter().map(|app| {
                                    (format!("Abrir com {}", app.name), Some(app.clone()))
                                }),
                            )
                            .fold(menu, |menu, (label, editor)| {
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
                            });
                            accounts.iter().fold(menu, |menu, account| {
                                let target = target.clone();
                                let path = menu_path.clone();
                                let account_id = account.id.clone();
                                menu.item(
                                    PopupMenuItem::new(format!("Abrir agente · {}", account.name))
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
                    let live = self.layout.active_checkouts.get(&account_id) == Some(&session.id)
                        && matches!(self.agents.get(&account_id), Some(AgentState::Ready { .. }));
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
                        .child(div().size(px(6.)).rounded_full().bg(rgb(if live {
                            SUCCESS
                        } else {
                            MUTED
                        })))
                        .child(div().truncate().child(account.name.clone()))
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
        let id = account.id.clone();
        let selected = self.active.as_ref() == Some(&Tab::Agent(id.clone()));
        let status = match self.agents.get(&id) {
            Some(AgentState::Starting { .. }) => "Abrindo",
            Some(AgentState::Ready { .. }) => "Sessão aberta",
            Some(AgentState::Failed(_)) => "Falha na sessão",
            None => "Sessão fechada",
        };
        let status_color = match self.agents.get(&id) {
            Some(AgentState::Starting { .. }) => WARNING,
            Some(AgentState::Ready { .. }) => SUCCESS,
            Some(AgentState::Failed(_)) => ERROR,
            None => MUTED,
        };
        let label = if compact {
            account
                .name
                .chars()
                .next()
                .map(|letter| letter.to_uppercase().to_string())
                .unwrap_or_default()
        } else {
            account.name.clone()
        };
        let menu = self.agent_menu(account, cx);
        div()
            .id((ElementId::from("agent-row"), SharedString::from(id.clone())))
            .flex()
            .items_center()
            .my_0p5()
            .rounded_md()
            .when(selected, |row| row.bg(rgb(SELECTED)))
            .when(!selected, |row| row.hover(|row| row.bg(rgb(HOVER))))
            .when(!compact, |row| {
                row.child(
                    div()
                        .ml_2()
                        .size(px(6.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(status_color)),
                )
            })
            .child(
                div().flex_1().min_w_0().child(
                    control(
                        (
                            ElementId::from("open-agent"),
                            SharedString::from(id.clone()),
                        ),
                        "",
                    )
                    .accessibility_label(account.name.clone())
                    .w_full()
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .when(compact, |row| row.text_center())
                            .child(label),
                    )
                    .overflow_hidden()
                    .tooltip(format!("{} · {status}", account.name))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_agent(id.clone(), window, cx)
                    })),
                ),
            )
            .when(!compact, |row| {
                let menu = menu.clone();
                row.child(
                    icon_control(
                        (
                            ElementId::from("agent-menu"),
                            SharedString::from(account.id.clone()),
                        ),
                        LucideIcon::Ellipsis,
                        "Ações do agente",
                    )
                    .tooltip("Ações do agente")
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |popup, _, _| menu(popup)),
                )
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
        move |popup| {
            popup
                .item(PopupMenuItem::new("Abrir sessão").on_click({
                    let weak = weak.clone();
                    let id = id.clone();
                    move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| this.open_agent(id.clone(), window, cx));
                    }
                }))
                .item(
                    PopupMenuItem::new(if pinned { "Desafixar aba" } else { "Fixar aba" })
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
                .item(PopupMenuItem::new("Renomear").on_click({
                    let weak = weak.clone();
                    let id = id.clone();
                    move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| this.edit(id.clone(), window, cx));
                    }
                }))
                .item(
                    PopupMenuItem::new("Fechar aba")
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

    fn tab_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .id("session-tabs")
            .h(px(46.))
            .overflow_x_scroll()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .bg(rgb(CHROME))
            .border_b_1()
            .border_color(rgb(BORDER))
            .children(self.tabs.iter().filter_map(|tab| {
                let (id, name) = match tab {
                    Tab::Agent(id) => (format!("agent-{id}"), self.agent(id)?.name.clone()),
                    Tab::Terminal(id) => (
                        id.to_string(),
                        self.terminals.iter().find(|row| row.0 == *id)?.1.clone(),
                    ),
                };
                let id = SharedString::from(id);
                let selected = self.active.as_ref() == Some(tab);
                let select = tab.clone();
                let close = tab.clone();
                Some(
                    div()
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .rounded_md()
                        .when(selected, |tab| tab.bg(rgb(SELECTED)))
                        .child(
                            control((ElementId::from("select-tab"), id.clone()), name)
                                .max_w(px(200.))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.activate(select.clone(), window, cx)
                                })),
                        )
                        .when(!self.is_pinned(tab), |tab| {
                            tab.child(
                                icon_control(
                                    (ElementId::from("close-tab"), id),
                                    LucideIcon::X,
                                    "Fechar aba",
                                )
                                .tooltip("Fechar aba")
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.close(close.clone(), window, cx)
                                    },
                                )),
                            )
                        }),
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
                    Ok(terminal) => div().size_full().child(terminal.clone()).into_any_element(),
                    Err(error) => message(error.clone()).into_any_element(),
                },
            ),
            Tab::Agent(id) => self.agent_view(id, cx).into_any_element(),
        };
        let main = match tab {
            Tab::Terminal(id) => self
                .terminals
                .iter()
                .find(|row| row.0 == *id)
                .and_then(|row| row.2.as_ref().ok()),
            Tab::Agent(id) => match self.agents.get(id) {
                Some(AgentState::Ready { terminal, .. }) => Some(terminal),
                _ => None,
            },
        };
        let split = self
            .split_terminals
            .iter()
            .find(|(owner, _, _)| owner == tab);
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
                    .when_some(main, |bar, view| {
                        bar.child(self.terminal_tools(view, "main-terminal", true, cx))
                    })
                    .child(
                        icon_control(
                            "toggle-split-terminal",
                            if split.is_some() {
                                LucideIcon::PanelRightClose
                            } else {
                                LucideIcon::PanelRightOpen
                            },
                            if split.is_some() {
                                "Fechar terminal auxiliar"
                            } else {
                                "Dividir terminal à direita"
                            },
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| {
                                this.toggle_split_terminal(window, cx)
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .size_full()
                    .min_h_0()
                    .flex_1()
                    .flex()
                    .on_drag_move::<TerminalDivider>(cx.listener(
                        |this, event: &DragMoveEvent<TerminalDivider>, _, cx| {
                            let width = event.bounds.size.width;
                            if width > px(0.) {
                                this.terminal_split_ratio =
                                    ((event.event.position.x - event.bounds.origin.x) / width)
                                        .clamp(0.23, 0.77);
                                cx.notify();
                            }
                        },
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .when(split.is_some(), |pane| {
                                pane.w(relative(self.terminal_split_ratio)).flex_shrink_0()
                            })
                            .when(split.is_none(), |pane| pane.flex_1())
                            .child(content),
                    )
                    .when_some(split, |row, (_, view, _)| {
                        row.child(
                            div()
                                .id("terminal-divider")
                                .w(px(4.))
                                .flex_shrink_0()
                                .bg(rgb(BORDER))
                                .hover(|style| style.bg(rgb(SELECTED)))
                                .cursor_col_resize()
                                .on_drag(TerminalDivider, |drag, _, _, cx| {
                                    cx.new(|_| drag.clone())
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .child(self.terminal_tools(view, "aux-terminal", false, cx))
                                .child(div().flex_1().min_h_0().child(view.clone())),
                        )
                    }),
            )
            .into_any_element()
    }

    fn terminal_tools(
        &self,
        view: &Entity<crate::workspace::Terminal>,
        id: &'static str,
        search: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let terminal = view.clone();
        let copy = view.clone();
        let paste = view.clone();
        let recent = view.clone();
        let live = view.clone();
        let file_source = view.clone();
        let editors = self.layout.open_in_apps.clone();
        let owner = cx.weak_entity();
        let url_source = view.clone();
        let find_next = view.clone();
        let find_prev = view.clone();
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_end()
            .gap_1()
            .when(search, |bar| {
                bar.child(
                    icon_control("find-terminal", LucideIcon::Search, "Buscar no terminal")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.terminal_find_open = !this.terminal_find_open;
                            this.terminal_match = None;
                            if this.terminal_find_open {
                                this.terminal_find
                                    .read(cx)
                                    .focus_handle(cx)
                                    .focus(window, cx);
                            } else {
                                terminal.focus_handle(cx).focus(window, cx);
                            }
                            cx.notify();
                        })),
                )
            })
            .when(search && self.terminal_find_open, |bar| {
                bar.child(div().w(px(160.)).child(Input::new(&self.terminal_find)))
                    .child(
                        icon_control(
                            "previous-terminal-match",
                            LucideIcon::ChevronUp,
                            "Resultado anterior",
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let query = this.terminal_find.read(cx).value();
                            this.terminal_match =
                                find_prev.update(cx, |view, cx| view.find_text(&query, true, cx));
                            cx.notify();
                        })),
                    )
                    .child(
                        icon_control(
                            "next-terminal-match",
                            LucideIcon::ChevronDown,
                            "Próximo resultado",
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let query = this.terminal_find.read(cx).value();
                            this.terminal_match =
                                find_next.update(cx, |view, cx| view.find_text(&query, false, cx));
                            cx.notify();
                        })),
                    )
                    .child(
                        div().text_xs().text_color(rgb(MUTED)).child(
                            self.terminal_match
                                .map(|(index, total)| format!("{index}/{total}"))
                                .unwrap_or_default(),
                        ),
                    )
            })
            .child(
                icon_control(
                    "copy-terminal-selection",
                    LucideIcon::Copy,
                    "Copiar seleção",
                )
                .on_click(move |_, _, cx| copy.update(cx, |view, cx| view.copy_selection(cx))),
            )
            .child(
                icon_control("paste-terminal", LucideIcon::Clipboard, "Colar").on_click(
                    move |_, window, cx| {
                        paste.update(cx, |view, cx| {
                            view.focus_handle(cx).focus(window, cx);
                            view.paste_clipboard(cx);
                        })
                    },
                ),
            )
            .child(
                icon_control(
                    "terminal-recent-output",
                    LucideIcon::FileText,
                    "Copiar saída recente",
                )
                .on_click(move |_, _, cx| recent.update(cx, |view, cx| view.copy_recent(cx))),
            )
            .child(
                icon_control(
                    "terminal-open-url",
                    LucideIcon::ExternalLink,
                    "Abrir URL selecionada",
                )
                .on_click(move |_, _, cx| {
                    if let Some(text) = url_source.read(cx).selected_text() {
                        let url = text.trim();
                        if (url.starts_with("https://") || url.starts_with("http://"))
                            && !url.contains(char::is_whitespace)
                        {
                            cx.open_url(url);
                        }
                    }
                }),
            )
            .when(!editors.is_empty(), |bar| {
                bar.child(
                    icon_control(
                        "terminal-open-file",
                        LucideIcon::FolderOpen,
                        "Abrir arquivo selecionado no editor",
                    )
                    .dropdown_menu_with_anchor(
                        Anchor::TopRight,
                        move |menu, _, _| {
                            editors.iter().fold(menu, |menu, editor| {
                                let editor = editor.clone();
                                let terminal = file_source.clone();
                                let owner = owner.clone();
                                menu.item(PopupMenuItem::new(editor.name.clone()).on_click(
                                    move |_, window, cx| {
                                        if let Some(selection) = terminal.read(cx).selected_text() {
                                            let _ = owner.update(cx, |this, cx| {
                                                this.open_terminal_file(
                                                    selection,
                                                    editor.clone(),
                                                    window,
                                                    cx,
                                                )
                                            });
                                        }
                                    },
                                ))
                            })
                        },
                    ),
                )
            })
            .child(
                icon_control(
                    "terminal-jump-live",
                    LucideIcon::ArrowDownToLine,
                    "Ir ao fim do terminal",
                )
                .on_click(move |_, _, cx| live.update(cx, |view, cx| view.jump_to_live(cx))),
            )
    }

    fn agent_view(&self, id: &AccountId, cx: &Context<Self>) -> impl IntoElement {
        let status = self.agents.get(id);
        let content = match status {
            Some(AgentState::Ready { terminal, .. }) => {
                div().size_full().child(terminal.clone()).into_any_element()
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
                                    .max_h(px(300.))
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
        div()
            .size_full()
            .flex()
            .flex_col()
            .when_some(self.agent(id), |view, account| {
                let menu = self.agent_menu(account, cx);
                view.child(
                    div()
                        .h(px(48.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_4()
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(account.name.clone()),
                        )
                        .child(div().text_xs().text_color(rgb(MUTED)).child("Codex"))
                        .child(div().flex_1())
                        .when(matches!(status, Some(AgentState::Ready { .. })), |header| {
                            header
                                .child(self.inspector_button(
                                    id,
                                    Inspector::History,
                                    "Histórico",
                                    cx,
                                ))
                                .child(self.inspector_button(
                                    id,
                                    Inspector::Activity,
                                    "Atividade",
                                    cx,
                                ))
                        })
                        .child(
                            icon_control(
                                "active-agent-menu",
                                LucideIcon::Ellipsis,
                                "Ações da sessão",
                            )
                            .tooltip("Ações da sessão")
                            .dropdown_menu_with_anchor(Anchor::TopRight, move |popup, _, _| {
                                menu(popup)
                            }),
                        ),
                )
            })
            .child(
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

    fn inspector_button(
        &self,
        id: &AccountId,
        pane: Inspector,
        title: &'static str,
        cx: &Context<Self>,
    ) -> Button {
        let id = id.clone();
        control(title, title)
            .selected(self.inspector == Some(pane))
            .on_click(
                cx.listener(move |this, _, window, cx| {
                    this.toggle_inspector(&id, pane, window, cx)
                }),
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
            .w(px(306.))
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
                .max_w(px(660.))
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
                        .child(div().w(px(230.)).child(Input::new(&self.account_name)))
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

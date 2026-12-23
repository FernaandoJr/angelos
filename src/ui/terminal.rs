use super::*;

impl Workspace {
    pub(super) fn active_content(&self, cx: &Context<Self>) -> AnyElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let Some(tab) = &self.active else {
            return self.welcome(cx).into_any_element();
        };
        let content = match tab {
            Tab::Terminal(id) => self.terminals.iter().find(|row| row.0 == *id).map_or_else(
                || div().into_any_element(),
                |row| match &row.2 {
                    Ok(terminal) => self.terminal_surface(terminal, cx).into_any_element(),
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
            let connection = terminal.and_then(|view| view.read(cx).terminal().connection_state());
            let retry = terminal
                .filter(|_| connection == Some(gpui_terminal::ConnectionState::Unavailable))
                .cloned();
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
                .when_some(connection, |bar, state| {
                    use gpui_terminal::ConnectionState;

                    let (label, color) = match state {
                        ConnectionState::Connecting => ("terminalHostConnecting", colors(cx).muted),
                        ConnectionState::Connected => ("terminalHostConnected", colors(cx).muted),
                        ConnectionState::Reconnecting => {
                            ("terminalHostReconnecting", colors(cx).muted)
                        }
                        ConnectionState::Restored => ("terminalHostRestored", colors(cx).muted),
                        ConnectionState::Unavailable => {
                            ("terminalHostUnavailable", colors(cx).error)
                        }
                        ConnectionState::Exited => ("terminalHostExited", colors(cx).muted),
                    };
                    bar.child(
                        div()
                            .relative()
                            .px_1()
                            .text_xs()
                            .text_color(rgb(color))
                            .child(crate::i18n::translate(language, label, None)),
                    )
                })
                .when_some(retry, |bar, view| {
                    bar.child(
                        icon_control(
                            ("retry-terminal-host", view.entity_id()),
                            LucideIcon::RotateCw,
                            message!(language, "retryTerminalConnection"),
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.retry_hosted_terminal(&view, window, cx);
                            },
                        )),
                    )
                })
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
                                .iter()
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
                                this.set_split_ratio((offset / size).clamp(0.23, 0.77), cx);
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
                                .child(self.terminal_surface(view, cx))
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

    fn terminal_surface(
        &self,
        terminal: &Entity<crate::workspace::Terminal>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let owner = cx.weak_entity();
        let target = terminal.clone();
        div()
            .size_full()
            .child(terminal.clone())
            .context_menu(move |menu, _, cx| {
                let Some(owner) = owner.upgrade() else {
                    return menu;
                };
                let workspace = owner.read(cx);
                let language = crate::i18n::Language::resolve(workspace.layout.language);
                let snippets = workspace.layout.terminal_snippets.iter().filter(|item| {
                    item.project.is_none() || item.project == workspace.selected_project
                });
                let menu = snippets.fold(menu, |menu, snippet| {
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
                self.terminal_surface(terminal, cx).into_any_element()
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

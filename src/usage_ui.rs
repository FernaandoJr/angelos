use gpui_icons::LucideIcon;
use gpui_kit::component::{
    Disableable, Icon, Selectable, Sizable,
    button::{Button, ButtonVariants},
    popover::{Popover, PopoverState},
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::{
    accounts::{self, Account, UsageDisplay},
    theme::{BORDER, CHROME, ERROR, MUTED, TEXT, WARNING},
    usage::{LimitWindow, TokenUsage},
    workspace::{AgentState, Tab, Workspace},
};

impl Workspace {
    fn usage_account(&self) -> Option<&Account> {
        match &self.active {
            Some(Tab::Agent(id)) => self.agent(id),
            _ => None,
        }
    }

    pub(crate) fn usage_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let display = self.layout.usage_display;
        let account = self.usage_account();
        let usage = account.and_then(|account| self.usage.get(&account.id));
        let limits = usage.and_then(|usage| usage.limits.as_ref());
        let tightest = limits.and_then(|limits| {
            limits
                .windows()
                .max_by_key(|window| window.used_percent.clamp(0, 100))
        });
        let stale = limits.is_some_and(|limits| limits.stale(self.usage_now))
            || usage.is_some_and(|usage| usage.error.is_some())
            || account.is_some_and(|account| {
                !matches!(self.agents.get(&account.id), Some(AgentState::Ready { .. }))
            });
        let percentage = tightest.map_or_else(
            || "—".to_owned(),
            |window| format!("{}%", display.percent(window.used_percent)),
        );
        let tooltip = account.map_or_else(
            || "Uso do Codex".to_owned(),
            |account| {
                format!(
                    "Codex · {} · {} {}",
                    account.name,
                    display.label(),
                    percentage
                )
            },
        );
        let title = crate::ui::action_button("codex-usage-button")
            .ghost()
            .small()
            .compact()
            .h(crate::theme::ui_rem(20.))
            .accessibility_label("Uso e contas do Codex")
            .tooltip(tooltip)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(crate::theme::ui_rem(11.))
                    .child(openai_logo())
                    .child(
                        div()
                            .text_color(rgb(tightest
                                .map_or(MUTED, |window| usage_color(window.used_percent, stale))))
                            .child(percentage),
                    ),
            );
        let weak = cx.entity().downgrade();
        div()
            .id("usage-bar")
            .h(crate::theme::ui_rem(24.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .border_t_1()
            .border_color(rgb(BORDER))
            .bg(rgb(CHROME))
            .child(
                div()
                    .text_size(crate::theme::ui_rem(11.))
                    .text_color(rgb(MUTED))
                    .child(display.label()),
            )
            .child(
                Popover::new("codex-usage")
                    .anchor(Anchor::BottomLeft)
                    .offset(px(8.))
                    .trigger(title)
                    .content(move |_, window, cx| {
                        let popover = cx.entity().downgrade();
                        weak.read_with(cx, |workspace, _| {
                            workspace
                                .usage_roster(window.viewport_size().width, weak.clone(), popover)
                                .into_any_element()
                        })
                        .unwrap_or_else(|_| div().into_any_element())
                    }),
            )
            .child(self.usage_refresh_button(cx.entity().downgrade(), "usage-footer-refresh"))
    }

    fn usage_refresh_button(&self, workspace: WeakEntity<Self>, id: &'static str) -> Button {
        crate::ui::action_button(id)
            .ghost()
            .small()
            .compact()
            .h(crate::theme::ui_rem(20.))
            .icon(Icon::default().path(LucideIcon::RefreshCw.asset_path()))
            .accessibility_label("Atualizar uso")
            .tooltip(if self.usage_refreshing {
                "Atualizando uso…"
            } else {
                "Atualizar uso"
            })
            .disabled(self.usage_refreshing)
            .when(self.usage_refreshing, |button| button.cursor_default())
            .on_click(move |_, _, cx| {
                let _ = workspace.update(cx, |this, cx| this.request_usage_refresh(cx));
            })
    }

    fn usage_roster(
        &self,
        width: Pixels,
        workspace: WeakEntity<Self>,
        popover: WeakEntity<PopoverState>,
    ) -> impl IntoElement {
        let selected = self.usage_account();
        div()
            .w((width - px(28.)).clamp(px(190.), px(440.)))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(openai_logo())
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Codex"),
                    )
                    .child(self.usage_refresh_button(workspace.clone(), "usage-panel-refresh")),
            )
            .child(
                div().flex().items_center().gap_1().children(
                    [UsageDisplay::Remaining, UsageDisplay::Used]
                        .into_iter()
                        .map(|display| {
                            let workspace = workspace.clone();
                            crate::ui::action_button(display.label())
                                .ghost()
                                .small()
                                .compact()
                                .label(display.label())
                                .selected(self.layout.usage_display == display)
                                .on_click(move |_, _, cx| {
                                    let _ = workspace.update(cx, |this, cx| {
                                        this.layout.usage_display = display;
                                        if let Err(error) = accounts::save_workspace(&this.layout) {
                                            this.error = Some(error.to_string());
                                        }
                                        crate::diagnostics::event(
                                            "workspace.usage.display",
                                            serde_json::json!({"display": display}),
                                        );
                                        cx.notify();
                                    });
                                })
                        }),
                ),
            )
            .child(
                div()
                    .id("usage-roster")
                    .max_h(crate::theme::ui_rem(360.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .when_some(selected, |panel, account| {
                        panel.child(self.usage_row(account, true, &workspace, &popover))
                    })
                    .when(self.accounts.len() > 1, |panel| {
                        panel
                            .child(
                                div()
                                    .pt_2()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child("Outras contas"),
                            )
                            .children(
                                self.accounts
                                    .iter()
                                    .filter(|account| {
                                        selected.is_none_or(|selected| selected.id != account.id)
                                    })
                                    .map(|account| {
                                        self.usage_row(account, false, &workspace, &popover)
                                    }),
                            )
                    })
                    .when(self.accounts.is_empty(), |panel| {
                        panel.child(
                            div()
                                .py_2()
                                .text_sm()
                                .text_color(rgb(MUTED))
                                .child("Nenhum perfil Codex configurado"),
                        )
                    }),
            )
    }

    fn usage_row(
        &self,
        account: &Account,
        selected: bool,
        workspace: &WeakEntity<Self>,
        popover: &WeakEntity<PopoverState>,
    ) -> impl IntoElement {
        let data = self.usage.get(&account.id);
        let live = matches!(self.agents.get(&account.id), Some(AgentState::Ready { .. }));
        let limits = data.and_then(|usage| usage.limits.as_ref());
        let state = match (live, data.and_then(|usage| usage.error.as_ref()), limits) {
            (_, Some(_), _) => "Falha ao atualizar",
            (false, _, Some(_)) => "Última leitura · sessão fechada",
            (false, _, None) => "Abra a sessão para consultar",
            (true, _, Some(limits)) if limits.stale(self.usage_now) => "Leitura desatualizada",
            (true, _, Some(_)) => "Limites da conta Codex",
            _ => "Aguardando primeira leitura",
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .py_2()
            .border_t_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(openai_logo())
                    .child(
                        crate::ui::action_button(SharedString::from(format!(
                            "usage-open:{}",
                            account.id
                        )))
                        .ghost()
                        .small()
                        .compact()
                        .label(account.name.clone())
                        .on_click({
                            let id = account.id.clone();
                            let workspace = workspace.clone();
                            let popover = popover.clone();
                            move |_, window, cx| {
                                let _ = popover.update(cx, |state, cx| state.dismiss(window, cx));
                                let _ = workspace
                                    .update(cx, |this, cx| this.open_agent(id.clone(), window, cx));
                            }
                        }),
                    )
                    .when(selected, |row| {
                        row.child(div().text_xs().text_color(rgb(MUTED)).child("Em foco"))
                    }),
            )
            .child(div().text_xs().text_color(rgb(MUTED)).child(state))
            .when_some(
                limits.filter(|limits| limits.observed_at > 0),
                |row, limits| {
                    let age = self.usage_now.saturating_sub(limits.observed_at);
                    row.child(div().text_xs().text_color(rgb(MUTED)).child(if age < 60 {
                        "Atualizado agora".to_owned()
                    } else {
                        format!("Atualizado há {}", short_duration(age))
                    }))
                },
            )
            .children(
                limits
                    .into_iter()
                    .flat_map(|limits| limits.windows())
                    .map(|limit| {
                        let duration = limit
                            .window_duration_mins
                            .map(|minutes| short_duration(minutes * 60));
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .child(
                                div()
                                    .w(crate::theme::ui_rem(55.))
                                    .text_color(rgb(MUTED))
                                    .child(duration.unwrap_or_else(|| "Limite".into())),
                            )
                            .child(usage_window(
                                limit,
                                self.usage_now,
                                self.layout.usage_display,
                            ))
                    }),
            )
    }
}

impl UsageDisplay {
    fn label(self) -> &'static str {
        match self {
            Self::Remaining => "Restante",
            Self::Used => "Usado",
        }
    }

    fn percent(self, used: i32) -> i32 {
        let used = used.clamp(0, 100);
        match self {
            Self::Remaining => 100 - used,
            Self::Used => used,
        }
    }
}

fn openai_logo() -> impl IntoElement {
    svg()
        .path("icons/angelos-openai.svg")
        .size(px(11.))
        .text_color(rgb(TEXT))
}

fn usage_color(used: i32, stale: bool) -> u32 {
    if stale {
        MUTED
    } else if used >= 90 {
        ERROR
    } else if used >= 70 {
        WARNING
    } else {
        TEXT
    }
}

fn usage_window(window: &LimitWindow, now: u64, display: UsageDisplay) -> Div {
    let percentage = display.percent(window.used_percent);
    let color = usage_color(window.used_percent, false);
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_color(rgb(color))
        .child(
            div()
                .w(crate::theme::ui_rem(72.))
                .h(crate::theme::ui_rem(4.))
                .rounded_full()
                .bg(rgb(BORDER))
                .child(
                    div()
                        .w(relative(percentage as f32 / 100.))
                        .h_full()
                        .rounded_full()
                        .bg(rgb(color)),
                ),
        )
        .child(format!("{percentage}%"))
        .when_some(window.resets_at, |row, resets_at| {
            row.child(div().text_color(rgb(MUTED)).child(if resets_at <= now {
                "renovando".to_owned()
            } else {
                short_duration(resets_at - now)
            }))
        })
}

fn short_duration(seconds: u64) -> String {
    let minutes = seconds.div_ceil(60);
    let hours = minutes / 60;
    if hours >= 24 {
        format!("{}d {}h", hours / 24, hours % 24)
    } else if hours > 0 {
        format!("{}h {}m", hours, minutes % 60)
    } else {
        format!("{minutes}m")
    }
}

pub(crate) fn conversation_tokens(value: Option<&TokenUsage>) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .px_3()
        .py_2()
        .text_xs()
        .border_b_1()
        .border_color(rgb(BORDER))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child("Tokens da conversa"),
        )
        .when_some(value, |panel, usage| {
            let total = &usage.total;
            panel
                .child(format!(
                    "{} no total · {} na última medição",
                    total.total_tokens, usage.last.total_tokens
                ))
                .child(div().text_color(rgb(MUTED)).child(format!(
                    "{} entrada · {} cache",
                    total.input_tokens, total.cached_input_tokens
                )))
                .child(div().text_color(rgb(MUTED)).child(format!(
                    "{} saída · {} raciocínio",
                    total.output_tokens, total.reasoning_output_tokens
                )))
                .when_some(usage.model_context_window, |panel, size| {
                    panel.child(
                        div()
                            .text_color(rgb(MUTED))
                            .child(format!("Janela de contexto · {size}")),
                    )
                })
        })
        .when(value.is_none(), |panel| {
            panel.child(
                div()
                    .text_color(rgb(MUTED))
                    .child("Aguardando dados do Codex"),
            )
        })
}

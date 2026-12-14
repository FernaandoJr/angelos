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
    provider::{self, Capability, ProviderId},
    theme::{BORDER, ERROR, MUTED, SELECTED, SUCCESS, TEXT, WARNING, spacing},
    usage::{LimitWindow, TokenUsage},
    workspace::{Tab, Workspace},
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
        let percentage = tightest.map_or_else(
            || "—".to_owned(),
            |window| format!("{}%", display.percent(window.used_percent)),
        );
        let tooltip = account.map_or_else(
            || "Uso dos agentes".to_owned(),
            |account| {
                let name = provider::display_name(&account.provider);
                if limits.is_none()
                    && let Some(tokens) = usage.and_then(|usage| usage.tokens.as_ref())
                {
                    return format!(
                        "{name} · {} · {} tokens na conversa",
                        account.name, tokens.total.total_tokens
                    );
                }
                if provider::registry().supports(&account.provider, Capability::Usage) {
                    format!(
                        "{name} · {} · {} {}",
                        account.name,
                        display.label(),
                        percentage
                    )
                } else {
                    format!("{name} · {} · Uso indisponível", account.name)
                }
            },
        );
        let title = crate::ui::action_button("usage-button")
            .ghost()
            .small()
            .compact()
            .p_0()
            .px(spacing::CONTROL_INSET)
            .h(crate::theme::ui_rem(20.))
            .accessibility_label("Uso e contas dos agentes")
            .tooltip(tooltip)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(crate::theme::ui_rem(11.))
                    .child(div().text_color(rgb(MUTED)).child(display.label()))
                    .child(usage_icon(account.map(|account| &account.provider)))
                    .child(
                        div()
                            .text_color(rgb(tightest
                                .map_or(MUTED, |window| usage_color(window.used_percent, false))))
                            .child(percentage),
                    ),
            );
        let weak = cx.entity().downgrade();
        div()
            .id("usage-bar")
            .h_full()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Popover::new("agent-usage")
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
        let display = self.layout.usage_display;
        let mode_workspace = workspace.clone();
        let mode_popover = popover.clone();
        div()
            .w((width - px(28.)).clamp(px(190.), px(460.)))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(usage_icon(None))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Uso dos agentes"),
                    )
                    .child(self.usage_refresh_button(workspace.clone(), "usage-panel-refresh"))
                    .child(
                        crate::ui::action_button("usage-display-toggle")
                            .ml_auto()
                            .ghost()
                            .small()
                            .compact()
                            .selected(true)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(display.label())
                                    .child(
                                        Icon::default()
                                            .path(LucideIcon::ArrowUpDown.asset_path())
                                            .size(crate::theme::ui_rem(12.))
                                            .text_color(rgb(MUTED)),
                                    ),
                            )
                            .accessibility_label("Alternar entre uso restante e usado")
                            .tooltip("Alternar entre restante e usado")
                            .on_click(move |_, _, cx| {
                                let _ = mode_workspace.update(cx, |this, cx| {
                                    let display = match this.layout.usage_display {
                                        UsageDisplay::Remaining => UsageDisplay::Used,
                                        UsageDisplay::Used => UsageDisplay::Remaining,
                                    };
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
                                let _ = mode_popover.update(cx, |_, cx| cx.notify());
                            }),
                    ),
            )
            .child(
                div()
                    .p(spacing::CONTROL_INSET)
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child("Contas"),
            )
            .child(
                div()
                    .id("usage-roster")
                    .max_h(rems(22.5))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(spacing::CONTROL_INSET)
                    .children(self.accounts.iter().map(|account| {
                        self.usage_row(
                            account,
                            selected.is_some_and(|current| current.id == account.id),
                            &workspace,
                            &popover,
                        )
                    }))
                    .when(self.accounts.is_empty(), |panel| {
                        panel.child(
                            div()
                                .p(spacing::SIDEBAR_INSET)
                                .text_sm()
                                .text_color(rgb(MUTED))
                                .child("Nenhum agente configurado"),
                        )
                    }),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .pt(spacing::CONTROL_INSET)
                    .child(
                        crate::ui::action_button("usage-manage-accounts")
                            .ghost()
                            .small()
                            .w_full()
                            .child(div().w_full().text_left().child("Gerenciar contas…"))
                            .accessibility_label("Gerenciar contas")
                            .on_click(move |_, window, cx| {
                                let _ = popover.update(cx, |state, cx| state.dismiss(window, cx));
                                let _ = workspace.update(cx, |this, cx| {
                                    this.show_settings_page(
                                        crate::settings::SettingsPage::Providers,
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    ),
            )
    }

    fn usage_row(
        &self,
        account: &Account,
        selected: bool,
        workspace: &WeakEntity<Self>,
        popover: &WeakEntity<PopoverState>,
    ) -> impl IntoElement {
        let supported = provider::registry().supports(&account.provider, Capability::Usage);
        let data = self.usage.get(&account.id);
        let limits = data.and_then(|usage| usage.limits.as_ref());
        let tokens_without_limits = limits
            .is_none()
            .then(|| data.and_then(|usage| usage.tokens.as_ref()))
            .flatten();
        let identity = data.and_then(|usage| usage.identity.as_ref());
        let email = identity
            .map(|identity| identity.email.trim())
            .filter(|email| !email.is_empty());
        let plan = identity.and_then(|identity| identity.plan_type.as_deref());
        let caption = match (email, plan) {
            (Some(email), Some(plan)) if !email.eq_ignore_ascii_case(&account.name) => {
                format!("{email} / {}", plan_label(plan))
            }
            (Some(email), None) if !email.eq_ignore_ascii_case(&account.name) => email.to_owned(),
            (_, Some(plan)) => plan_label(plan),
            _ => String::new(),
        };
        let stale = data.is_some_and(|usage| usage.error.is_some())
            || limits.is_some_and(|limits| limits.stale(self.usage_now));
        let mut windows: Vec<_> = limits
            .into_iter()
            .flat_map(|limits| limits.windows())
            .collect();
        windows.sort_by_key(|window| window.window_duration_mins.unwrap_or(u64::MAX));
        let short = windows.first().copied();
        let short_idle = short
            .zip(limits)
            .is_some_and(|(window, limits)| window.is_idle_estimate(limits.observed_at));
        let id = account.id.clone();
        let workspace = workspace.clone();
        let popover = popover.clone();
        let tooltip = if caption.is_empty() {
            account.name.clone()
        } else {
            format!("{} · {caption}", account.name)
        };
        crate::ui::action_button(SharedString::from(format!("usage-open:{id}")))
            .ghost()
            .small()
            .compact()
            .w_full()
            .h_auto()
            .p(spacing::CONTROL_INSET)
            .selected(selected)
            .when(selected, |row| row.bg(rgb(SELECTED)))
            .accessibility_label(account.name.clone())
            .tooltip(tooltip)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w_4()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(selected, |slot| {
                                slot.child(
                                    Icon::default()
                                        .path(LucideIcon::Check.asset_path())
                                        .text_color(rgb(MUTED))
                                        .xsmall(),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .items_start()
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(account.name.clone()),
                            )
                            .when(!caption.is_empty(), |label| {
                                label.child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child(caption),
                                )
                            }),
                    )
                    .when(supported && tokens_without_limits.is_none(), |row| {
                        row.child(usage_window(
                            short,
                            self.usage_now,
                            self.layout.usage_display,
                            stale,
                            short_idle,
                        ))
                        .child(usage_window(
                            windows.get(1).copied(),
                            self.usage_now,
                            self.layout.usage_display,
                            stale,
                            false,
                        ))
                    })
                    .when_some(tokens_without_limits, |row, tokens| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child(format!("{} tokens", tokens.total.total_tokens)),
                        )
                    })
                    .when(!supported, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child("Uso indisponível"),
                        )
                    }),
            )
            .on_click(move |_, window, cx| {
                let _ = popover.update(cx, |state, cx| state.dismiss(window, cx));
                let _ = workspace.update(cx, |this, cx| this.open_agent(id.clone(), window, cx));
            })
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

fn usage_icon(id: Option<&ProviderId>) -> impl IntoElement {
    crate::ui::provider_mark(id, crate::theme::ui_rem(14.), LucideIcon::Gauge)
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

const LIMIT_COLUMN: Rems = rems(5.75);

fn plan_label(plan: &str) -> String {
    let mut chars = plan.chars();
    match chars.next() {
        Some(initial) => format!("{}{}", initial.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn usage_window(
    window: Option<&LimitWindow>,
    now: u64,
    display: UsageDisplay,
    stale: bool,
    idle: bool,
) -> Div {
    let column = div()
        .w(LIMIT_COLUMN)
        .flex_shrink_0()
        .flex()
        .flex_col()
        .items_end();
    let Some(window) = window else {
        return column.text_xs().text_color(rgb(MUTED)).child("—");
    };
    let percentage = display.percent(window.used_percent);
    let color = match usage_color(window.used_percent, stale) {
        TEXT => SUCCESS,
        color => color,
    };
    column
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(rems(1.75))
                        .h(rems(0.25))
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
                .child(
                    div()
                        .w(rems(2.25))
                        .text_right()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("{percentage}%")),
                ),
        )
        .when_some(window.resets_at, |column, reset| {
            let caption = if idle {
                "Sem janela ativa".to_owned()
            } else if reset <= now {
                "Renovando".to_owned()
            } else {
                short_duration(reset - now)
            };
            column.child(
                div()
                    .text_size(rems(0.625))
                    .text_color(rgb(MUTED))
                    .child(caption),
            )
        })
}

fn short_duration(seconds: u64) -> String {
    let minutes = seconds.div_ceil(60);
    let hours = minutes / 60;
    if hours >= 24 {
        let days = hours / 24;
        let hours = hours % 24;
        if hours == 0 {
            format!("{days}d")
        } else {
            format!("{days}d {hours}h")
        }
    } else if hours > 0 {
        let minutes = minutes % 60;
        if minutes == 0 {
            format!("{hours}h")
        } else {
            format!("{hours}h {minutes}m")
        }
    } else {
        format!("{minutes}m")
    }
}

pub(crate) fn conversation_tokens(value: Option<&TokenUsage>) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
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
                    .child("Aguardando dados de uso do perfil"),
            )
        })
}

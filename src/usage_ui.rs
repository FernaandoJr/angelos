use crate::i18n::{Language, message};
use gpui_icons::LucideIcon;
use gpui_kit::component::{
    Disableable, Icon, Selectable, Sizable,
    button::{Button, ButtonVariants},
    popover::{Popover, PopoverState},
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::{
    accounts::{Account, UsageDisplay},
    provider::{self, Capability, ProviderId},
    theme::{spacing, colors},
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
        let language = Language::resolve(self.layout.language);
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
            |window| {
                message!(
                    language,
                    "quotaPercent",
                    value = display.percent(window.used_percent)
                )
            },
        );
        let tooltip = account.map_or_else(
            || message!(language, "agentUsage"),
            |account| {
                let name = provider::display_name(&account.provider);
                let detail = if limits.is_none()
                    && let Some(tokens) = usage.and_then(|usage| usage.tokens.as_ref())
                {
                    message!(language, "tokenCount", count = tokens.total.total_tokens)
                } else if provider::registry().supports(&account.provider, Capability::Usage) {
                    message!(
                        language, "usagePercentageDetail",
                        mode = display.label(language), percentage = percentage.as_str(),
                    )
                } else {
                    message!(language, "usageUnavailable")
                };
                message!(
                    language, "accountUsageTooltip",
                    provider = name, account = account.name.as_str(), detail = detail,
                )
            },
        );
        let title = crate::ui::action_button("usage-button")
            .ghost()
            .small()
            .compact()
            .p_0()
            .px(spacing::CONTROL_INSET)
            .h(crate::theme::ui_rem(20.))
            .accessibility_label(message!(language, "agentUsageAndAccounts"))
            .tooltip(tooltip)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(crate::theme::ui_rem(11.))
                    .child(div().text_color(rgb(colors(cx).muted)).child(display.label(language)))
                    .child(usage_icon(cx, account.map(|account| &account.provider)))
                    .child(
                        div()
                            .text_color(rgb(tightest
                                .map_or(colors(cx).muted, |window| usage_color(cx, window.used_percent, false))))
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
                    .shadow(crate::theme::Shadow::Md.layers(cx))
                    .trigger(title)
                    .content(move |_, window, cx| {
                        let popover = cx.entity().downgrade();
                        weak.read_with(cx, |workspace, cx| {
                            workspace
                                .usage_roster(cx, window.viewport_size().width, weak.clone(), popover)
                                .into_any_element()
                        })
                        .unwrap_or_else(|_| div().into_any_element())
                    }),
            )
            .child(self.usage_refresh_button(cx.entity().downgrade(), "usage-footer-refresh"))
    }

    fn usage_refresh_button(&self, workspace: WeakEntity<Self>, id: &'static str) -> Button {
        let language = Language::resolve(self.layout.language);
        crate::ui::action_button(id)
            .ghost()
            .small()
            .compact()
            .h(crate::theme::ui_rem(20.))
            .icon(Icon::default().path(LucideIcon::RefreshCw.asset_path()))
            .accessibility_label(message!(language, "refreshUsage"))
            .tooltip(if self.usage_refreshing {
                message!(language, "refreshingUsage")
            } else {
                message!(language, "refreshUsage")
            })
            .disabled(self.usage_refreshing)
            .when(self.usage_refreshing, |button| button.cursor_default())
            .on_click(move |_, _, cx| {
                let _ = workspace.update(cx, |this, cx| this.request_usage_refresh(cx));
            })
    }

    fn usage_roster(
        &self,
        cx: &App,
        width: Pixels,
        workspace: WeakEntity<Self>,
        popover: WeakEntity<PopoverState>,
    ) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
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
                    .child(usage_icon(cx, None))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(message!(language, "agentUsage")),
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
                                    .child(display.label(language))
                                    .child(
                                        Icon::default()
                                            .path(LucideIcon::ArrowUpDown.asset_path())
                                            .size(crate::theme::ui_rem(12.))
                                            .text_color(rgb(colors(cx).muted)),
                                    ),
                            )
                            .accessibility_label(message!(language, "toggleUsageDisplay"))
                            .tooltip(message!(language, "toggleUsageDisplay"))
                            .on_click(move |_, _, cx| {
                                let _ = mode_workspace.update(cx, |this, cx| {
                                    let display = match this.layout.usage_display {
                                        UsageDisplay::Remaining => UsageDisplay::Used,
                                        UsageDisplay::Used => UsageDisplay::Remaining,
                                    };
                                    this.layout.usage_display = display;
                                    this.persist(cx);
                                    crate::diagnostics::event(
                                        "workspace.usage.display",
                                        serde_json::json!({"display": display}),
                                    );
                                });
                                let _ = mode_popover.update(cx, |_, cx| cx.notify());
                            }),
                    ),
            )
            .child(
                div()
                    .p(spacing::CONTROL_INSET)
                    .text_xs()
                    .text_color(rgb(colors(cx).muted))
                    .child(message!(language, "accounts")),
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
                            cx,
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
                                .text_color(rgb(colors(cx).muted))
                                .child(message!(language, "noAgentsConfigured")),
                        )
                    }),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(colors(cx).border))
                    .pt(spacing::CONTROL_INSET)
                    .child(
                        crate::ui::action_button("usage-manage-accounts")
                            .ghost()
                            .small()
                            .w_full()
                            .child(
                                div()
                                    .w_full()
                                    .text_left()
                                    .child(message!(language, "manageAccounts")),
                            )
                            .accessibility_label(message!(language, "manageAccounts"))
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
        cx: &App,
        account: &Account,
        selected: bool,
        workspace: &WeakEntity<Self>,
        popover: &WeakEntity<PopoverState>,
    ) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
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
                message!(language, "accountEmailAndPlan", email = email, plan = plan_label(language, plan))
            }
            (Some(email), None) if !email.eq_ignore_ascii_case(&account.name) => email.to_owned(),
            (_, Some(plan)) => plan_label(language, plan),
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
            .when(selected, |row| row.bg(rgb(colors(cx).selected)))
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
                                        .text_color(rgb(colors(cx).muted))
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
                                        .text_color(rgb(colors(cx).muted))
                                        .child(caption),
                                )
                            }),
                    )
                    .when(supported && tokens_without_limits.is_none(), |row| {
                        row.child(usage_window(
                            cx,
                            language,
                            short,
                            self.usage_now,
                            self.layout.usage_display,
                            stale,
                            short_idle,
                        ))
                        .child(usage_window(
                            cx,
                            language,
                            windows.get(1).copied(),
                            self.usage_now,
                            self.layout.usage_display,
                            stale,
                            false,
                        ))
                    })
                    .when_some(tokens_without_limits, |row, tokens| {
                        row.child(div().text_xs().text_color(rgb(colors(cx).muted)).child(message!(
                            language,
                            "tokenCount",
                            count = tokens.total.total_tokens
                        )))
                    })
                    .when(!supported, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(rgb(colors(cx).muted))
                                .child(message!(language, "usageUnavailable")),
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
    fn label(self, language: Language) -> String {
        match self {
            Self::Remaining => message!(language, "remainingQuota"),
            Self::Used => message!(language, "usedQuota"),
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

fn usage_icon(cx: &App, id: Option<&ProviderId>) -> impl IntoElement {
    crate::ui::provider_mark(cx, id, crate::theme::ui_rem(14.), LucideIcon::Gauge)
}

fn usage_color(cx: &App, used: i32, stale: bool) -> u32 {
    if stale {
        colors(cx).muted
    } else if used >= 90 {
        colors(cx).error
    } else if used >= 70 {
        colors(cx).warning
    } else {
        colors(cx).text
    }
}

const LIMIT_COLUMN: Rems = rems(5.75);

fn plan_label(language: Language, plan: &str) -> String {
    if plan.eq_ignore_ascii_case("free") {
        return message!(language, "freePlan");
    }

    let mut chars = plan.chars();
    match chars.next() {
        Some(initial) => format!("{}{}", initial.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn usage_window(
    cx: &App,
    language: Language,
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
        return column.text_xs().text_color(rgb(colors(cx).muted)).child("—");
    };
    let percentage = display.percent(window.used_percent);
    let color = if !stale && window.used_percent < 70 {
        colors(cx).success
    } else {
        usage_color(cx, window.used_percent, stale)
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
                        .bg(rgb(colors(cx).border))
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
                        .child(message!(language, "quotaPercent", value = percentage)),
                ),
        )
        .when_some(window.resets_at, |column, reset| {
            let caption = if idle {
                message!(language, "noActiveWindow")
            } else if reset <= now {
                message!(language, "quotaResetting")
            } else {
                short_duration(language, reset - now)
            };
            column.child(
                div()
                    .text_size(rems(0.625))
                    .text_color(rgb(colors(cx).muted))
                    .child(caption),
            )
        })
}

fn short_duration(language: Language, seconds: u64) -> String {
    let minutes = seconds.div_ceil(60);
    let hours = minutes / 60;
    if hours >= 24 {
        let days = hours / 24;
        let hours = hours % 24;
        if hours == 0 {
            message!(language, "shortDays", count = days)
        } else {
            message!(
                language, "shortDaysAndHours",
                days = days, hours = hours,
            )
        }
    } else if hours > 0 {
        let minutes = minutes % 60;
        if minutes == 0 {
            message!(language, "shortHours", count = hours)
        } else {
            message!(
                language, "shortHoursAndMinutes",
                hours = hours, minutes = minutes,
            )
        }
    } else {
        message!(language, "shortMinutes", count = minutes)
    }
}

pub(crate) fn conversation_tokens(
    cx: &App,
    language: Language,
    value: Option<&TokenUsage>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .text_xs()
        .border_b_1()
        .border_color(rgb(colors(cx).border))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(message!(language, "conversationTokens")),
        )
        .when_some(value, |panel, usage| {
            let total = &usage.total;
            panel
                .child(message!(
                    language,
                    "tokenTotals",
                    total = total.total_tokens,
                    last = usage.last.total_tokens
                ))
                .child(div().text_color(rgb(colors(cx).muted)).child(message!(
                    language,
                    "inputTokenTotals",
                    input = total.input_tokens,
                    cached = total.cached_input_tokens
                )))
                .child(div().text_color(rgb(colors(cx).muted)).child(message!(
                    language,
                    "outputTokenTotals",
                    output = total.output_tokens,
                    reasoning = total.reasoning_output_tokens
                )))
                .when_some(usage.model_context_window, |panel, size| {
                    panel.child(div().text_color(rgb(colors(cx).muted)).child(message!(
                        language,
                        "contextWindowSize",
                        size = size
                    )))
                })
        })
        .when(value.is_none(), |panel| {
            panel.child(
                div()
                    .text_color(rgb(colors(cx).muted))
                    .child(message!(language, "waitingForProfileUsage")),
            )
        })
}

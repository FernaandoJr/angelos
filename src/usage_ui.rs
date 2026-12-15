use crate::i18n::{Language, message};
use gpui_icons::LucideIcon;
use gpui_kit::component::{
    Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
    popover::{Popover, PopoverState},
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::{
    accounts::{Account, UsageDisplay},
    provider::{self, Capability, ProviderId},
    theme::{colors, spacing},
    usage::{LimitWindow, TokenUsage},
    workspace::{Tab, Workspace},
};

impl Workspace {
    fn usage_account(&self) -> Option<&Account> {
        match &self.active {
            Some(Tab::ProjectChat { project, chat }) => self.project_chat_account(*project, *chat),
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
                        language,
                        "usagePercentageDetail",
                        mode = display.label(language),
                        percentage = percentage.as_str(),
                    )
                } else {
                    message!(language, "usageUnavailable")
                };
                message!(
                    language,
                    "accountUsageTooltip",
                    provider = name,
                    account = account.name.as_str(),
                    detail = detail,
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
                    .child(
                        div()
                            .text_color(rgb(colors(cx).muted))
                            .child(display.label(language)),
                    )
                    .child(usage_icon(cx, account.map(|account| &account.provider)))
                    .child(
                        div()
                            .text_color(rgb(tightest.map_or(colors(cx).muted, |window| {
                                usage_color(cx, window.used_percent, false)
                            })))
                            .child(percentage),
                    ),
            );
        let weak = cx.entity().downgrade();
        let reset = weak.clone();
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
                    .appearance(false)
                    .trigger(title)
                    .on_open_change(move |open, _, cx| {
                        if !open {
                            let _ = reset.update(cx, |this, cx| {
                                if this.usage_provider.take().is_some() {
                                    cx.notify();
                                }
                            });
                        }
                    })
                    .content(move |_, window, cx| {
                        let popover = cx.entity().downgrade();
                        weak.read_with(cx, |this, cx| {
                            this.usage_menu(window, cx, &weak, &popover)
                                .into_any_element()
                        })
                        .unwrap_or_else(|_| div().into_any_element())
                    }),
            )
            .child(self.usage_refresh_button(cx.entity().downgrade(), "usage-footer-refresh", None))
    }

    fn usage_refresh_button(
        &self,
        workspace: WeakEntity<Self>,
        id: &'static str,
        provider: Option<ProviderId>,
    ) -> Button {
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
                let _ = workspace.update(cx, |this, cx| {
                    this.request_scoped_usage_refresh(provider.clone(), cx)
                });
            })
    }

    fn usage_menu(
        &self,
        window: &Window,
        cx: &App,
        workspace: &WeakEntity<Self>,
        popover: &WeakEntity<PopoverState>,
    ) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
        let mut providers: Vec<_> = self
            .accounts
            .iter()
            .map(|account| &account.provider)
            .collect();
        providers.sort_unstable();
        providers.dedup();
        providers.sort_by_cached_key(|id| provider::display_name(id));
        let active = self.usage_provider.clone();
        let viewport = window.viewport_size();
        let side_by_side = viewport.width >= px(600.);
        let menu_width = (viewport.width - px(32.)).clamp(px(170.), px(280.));
        let detail_width = (viewport.width - menu_width - px(48.)).clamp(px(220.), px(430.));
        let max_height = viewport.height * if side_by_side { 0.48 } else { 0.31 };
        let mode = workspace.clone();
        let redraw = popover.clone();
        let manage = workspace.clone();
        let dismiss = popover.clone();
        let surface = || {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(colors(cx).border))
                .bg(rgb(colors(cx).surface))
                .shadow(crate::theme::Shadow::Sm.layers(cx))
        };
        let menu = surface()
            .w(menu_width)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .min_w_0()
                            .truncate()
                            .child(message!(language, "agentUsage")),
                    )
                    .child(self.usage_refresh_button(
                        workspace.clone(),
                        "usage-panel-refresh",
                        None,
                    ))
                    .child(
                        crate::ui::action_button("usage-display-toggle")
                            .ml_auto()
                            .flex_shrink_0()
                            .ghost()
                            .small()
                            .compact()
                            .accessibility_label(message!(language, "toggleUsageDisplay"))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(self.layout.usage_display.label(language))
                                    .child(
                                        Icon::default()
                                            .path(LucideIcon::ArrowUpDown.asset_path())
                                            .size(crate::theme::ui_rem(12.))
                                            .text_color(rgb(colors(cx).muted)),
                                    ),
                            )
                            .tooltip(message!(language, "toggleUsageDisplay"))
                            .on_click(move |_, _, cx| {
                                let _ = mode.update(cx, |this, cx| {
                                    this.layout.usage_display = match this.layout.usage_display {
                                        UsageDisplay::Remaining => UsageDisplay::Used,
                                        UsageDisplay::Used => UsageDisplay::Remaining,
                                    };
                                    this.persist(cx);
                                    crate::diagnostics::event(
                                        "workspace.usage.display",
                                        serde_json::json!({"display": this.layout.usage_display}),
                                    );
                                });
                                let _ = redraw.update(cx, |_, cx| cx.notify());
                            }),
                    ),
            )
            .child(div().border_t_1().border_color(rgb(colors(cx).border)))
            .child(
                div()
                    .id("usage-providers")
                    .flex()
                    .flex_col()
                    .max_h(max_height)
                    .overflow_y_scroll()
                    .when(providers.is_empty(), |list| {
                        list.child(message!(language, "noAgentsConfigured"))
                    })
                    .children(providers.into_iter().map(|id| {
                        let provider = id.clone();
                        let owner = workspace.clone();
                        let popover = popover.clone();
                        let select = move |cx: &mut App| {
                            let changed = owner
                                .update(cx, |this, cx| {
                                    if this.usage_provider.as_ref() == Some(&provider) {
                                        return false;
                                    }
                                    this.usage_provider = Some(provider.clone());
                                    cx.notify();
                                    true
                                })
                                .unwrap_or(false);
                            if changed {
                                let _ = popover.update(cx, |_, cx| cx.notify());
                            }
                        };
                        let hover = select.clone();
                        let label = provider::display_name(id);
                        div()
                            .id(SharedString::from(format!("usage-provider:{id}")))
                            .on_hover(move |inside, _, cx| {
                                if *inside {
                                    hover(cx);
                                }
                            })
                            .child(
                                crate::ui::action_button(SharedString::from(format!(
                                    "usage-open-provider:{id}"
                                )))
                                .ghost()
                                .w_full()
                                .toggled(active.as_ref() == Some(id))
                                .accessibility_label(label.clone())
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .w_full()
                                        .gap_2()
                                        .child(usage_icon(cx, Some(id)))
                                        .child(div().flex_1().text_left().child(label))
                                        .child(
                                            Icon::default()
                                                .path(LucideIcon::ChevronRight.asset_path())
                                                .xsmall(),
                                        ),
                                )
                                .on_click(move |_, _, cx| select(cx)),
                            )
                    })),
            )
            .child(div().border_t_1().border_color(rgb(colors(cx).border)))
            .child(
                crate::ui::action_button("usage-manage-accounts")
                    .ghost()
                    .small()
                    .label(message!(language, "manageAccounts"))
                    .on_click(move |_, window, cx| {
                        let _ = dismiss.update(cx, |state, cx| state.dismiss(window, cx));
                        let _ = manage.update(cx, |this, cx| {
                            this.show_settings_page(
                                crate::settings::SettingsPage::Providers,
                                window,
                                cx,
                            );
                        });
                    }),
            );
        div()
            .flex()
            .items_end()
            .when(!side_by_side, |panels| panels.flex_col_reverse())
            .child(menu)
            .when_some(active, |panels, provider| {
                let selected = self.usage_account();
                let columns = quota_columns(
                    self.accounts
                        .iter()
                        .filter(|account| account.provider == provider)
                        .filter_map(|account| self.usage.get(&account.id)?.limits.as_ref())
                        .flat_map(|limits| limits.windows()),
                );
                panels.child(
                    surface()
                        .w(if side_by_side {
                            detail_width
                        } else {
                            menu_width
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(usage_icon(cx, Some(&provider)))
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(provider::display_name(&provider)),
                                )
                                .child(
                                    self.usage_refresh_button(
                                        workspace.clone(),
                                        "usage-provider-refresh",
                                        Some(provider.clone()),
                                    )
                                    .ml_auto()
                                    .flex_shrink_0(),
                                ),
                        )
                        .child(
                            div()
                                .id("usage-provider-accounts")
                                .flex()
                                .flex_col()
                                .max_h(max_height)
                                .overflow_y_scroll()
                                .when(!columns.is_empty(), |list| {
                                    list.child(
                                        div()
                                            .flex()
                                            .justify_end()
                                            .gap_2()
                                            .px_1()
                                            .text_xs()
                                            .text_color(rgb(colors(cx).muted))
                                            .children(columns.iter().map(|&duration| {
                                                div()
                                                    .w(LIMIT_COLUMN)
                                                    .text_right()
                                                    .child(quota_column_label(language, duration))
                                            })),
                                    )
                                })
                                .children(
                                    self.accounts
                                        .iter()
                                        .filter(|account| account.provider == provider)
                                        .map(|account| {
                                            let owner = workspace.clone();
                                            let dismiss = popover.clone();
                                            let id = account.id.clone();
                                            crate::ui::action_button(SharedString::from(format!(
                                                "usage-open:{id}"
                                            )))
                                            .ghost()
                                            .w_full()
                                            .h_auto()
                                            .p_1()
                                            .accessibility_label(account.name.clone())
                                            .child(
                                                self.usage_row(
                                                    cx,
                                                    account,
                                                    selected.is_some_and(|active| {
                                                        active.id == account.id
                                                    }),
                                                    &columns,
                                                ),
                                            )
                                            .on_click(move |_, window, cx| {
                                                let _ = dismiss.update(cx, |state, cx| {
                                                    state.dismiss(window, cx)
                                                });
                                                let _ = owner.update(cx, |this, cx| {
                                                    if !this.focus_account_chat(&id, window, cx) {
                                                        this.edit(id.clone(), window, cx);
                                                    }
                                                });
                                            })
                                        }),
                                ),
                        ),
                )
            })
    }

    fn usage_row(
        &self,
        cx: &App,
        account: &Account,
        selected: bool,
        columns: &[Option<u64>],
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
                message!(
                    language,
                    "accountEmailAndPlan",
                    email = email,
                    plan = plan_label(language, plan)
                )
            }
            (Some(email), None) if !email.eq_ignore_ascii_case(&account.name) => email.to_owned(),
            (_, Some(plan)) => plan_label(language, plan),
            _ => String::new(),
        };
        let stale = data.is_some_and(|usage| usage.error.is_some())
            || limits.is_some_and(|limits| limits.stale(self.usage_now));
        div().w_full().child(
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
                    row.children(columns.iter().map(|&duration| {
                        let window = limits.and_then(|limits| {
                            limits
                                .windows()
                                .find(|window| window.window_duration_mins == duration)
                        });
                        let idle = window.zip(limits).is_some_and(|(window, limits)| {
                            window.is_idle_estimate(limits.observed_at)
                        });
                        usage_window(
                            cx,
                            language,
                            window,
                            self.usage_now,
                            self.layout.usage_display,
                            stale,
                            idle,
                        )
                    }))
                })
                .when_some(tokens_without_limits, |row, tokens| {
                    row.child(
                        div()
                            .text_xs()
                            .text_color(rgb(colors(cx).muted))
                            .child(message!(
                                language,
                                "tokenCount",
                                count = tokens.total.total_tokens
                            )),
                    )
                })
                .when(!supported && tokens_without_limits.is_none(), |row| {
                    row.child(
                        div()
                            .text_xs()
                            .text_color(rgb(colors(cx).muted))
                            .child(message!(language, "usageUnavailable")),
                    )
                }),
        )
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

fn quota_columns<'a>(windows: impl Iterator<Item = &'a LimitWindow>) -> Vec<Option<u64>> {
    let mut columns: Vec<_> = windows.map(|window| window.window_duration_mins).collect();
    columns.sort_unstable_by_key(|duration| duration.unwrap_or(u64::MAX));
    columns.dedup();
    columns.truncate(2);
    columns
}

fn quota_column_label(language: Language, duration: Option<u64>) -> String {
    match duration {
        Some(10_080) => message!(language, "usageWindowWeekly"),
        Some(43_200) => message!(language, "usageWindowMonthly"),
        Some(minutes) if minutes > 0 => short_duration(language, minutes.saturating_mul(60)),
        _ => message!(language, "usageWindowQuota"),
    }
}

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
        return column
            .text_xs()
            .text_color(rgb(colors(cx).muted))
            .child("—");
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
            message!(language, "shortDaysAndHours", days = days, hours = hours,)
        }
    } else if hours > 0 {
        let minutes = minutes % 60;
        if minutes == 0 {
            message!(language, "shortHours", count = hours)
        } else {
            message!(
                language,
                "shortHoursAndMinutes",
                hours = hours,
                minutes = minutes,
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

#[cfg(test)]
mod quota_column_tests {
    use super::{quota_column_label, quota_columns};
    use crate::{i18n::Language, usage::LimitWindow};

    #[test]
    fn quota_columns_align_accounts_by_reported_duration() {
        let window = |duration| LimitWindow {
            window_duration_mins: duration,
            ..LimitWindow::default()
        };
        let windows = [
            window(Some(10_080)),
            window(Some(300)),
            window(Some(10_080)),
        ];
        assert_eq!(quota_columns(windows.iter()), [Some(300), Some(10_080)]);
        assert_eq!(quota_columns([window(None)].iter()), [None]);
        assert_eq!(
            quota_column_label(Language::English, Some(43_200)),
            "Monthly"
        );
    }
}

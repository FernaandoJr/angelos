use super::*;
use crate::account_rotation::{Criterion, Policy, Window as QuotaWindow};

impl Workspace {
    fn edit_rotation(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Policy)) {
        edit(
            self.layout
                .account_rotation
                .entry(ProviderId::CODEX)
                .or_default(),
        );
        self.rotation_attempts.clear();
        self.persist(cx);
    }

    pub(super) fn rotation_settings(&self, accounts: &[&Account], cx: &Context<Self>) -> Div {
        let lang = Language::resolve(self.layout.language);
        let policy = self
            .layout
            .account_rotation
            .get(&ProviderId::CODEX)
            .cloned()
            .unwrap_or_default();
        let mut accounts = accounts.to_vec();
        accounts.sort_by_key(|account| {
            policy
                .queue
                .iter()
                .position(|id| id == &account.id)
                .unwrap_or(usize::MAX)
        });
        let threshold = policy.remaining.unwrap_or(25);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(message!(lang, "rotationTitle")),
            )
            .child(
                control(
                    "rotation-toggle",
                    if policy.enabled {
                        message!(lang, "enabled")
                    } else {
                        message!(lang, "disabled")
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.edit_rotation(cx, |policy| policy.enabled = !policy.enabled)
                })),
            )
            .when(policy.enabled, |panel| {
                panel
                    .child(
                        div().flex().flex_wrap().gap_2().children(
                            [
                                (Criterion::Queue, "rotationQueue"),
                                (Criterion::Remaining, "rotationMostRemaining"),
                                (Criterion::Reset, "rotationNearestReset"),
                            ]
                            .into_iter()
                            .map(|(criterion, key)| {
                                control(key, crate::i18n::translate(lang, key, None))
                                    .disabled(policy.criterion == criterion)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.edit_rotation(cx, |policy| {
                                            policy.criterion = criterion
                                        })
                                    }))
                            }),
                        ),
                    )
                    .child(
                        div().flex().flex_wrap().gap_2().children(
                            [
                                (QuotaWindow::Any, "rotationAnyWindow"),
                                (QuotaWindow::Short, "rotationShortWindow"),
                                (QuotaWindow::Weekly, "rotationWeeklyWindow"),
                            ]
                            .into_iter()
                            .map(|(window, key)| {
                                control(key, crate::i18n::translate(lang, key, None))
                                    .disabled(policy.window == window)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.edit_rotation(cx, |policy| policy.window = window)
                                    }))
                            }),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .items_center()
                            .child(
                                control(
                                    "rotation-threshold-mode",
                                    if policy.remaining.is_some() {
                                        message!(lang, "rotationPercentage")
                                    } else {
                                        message!(lang, "rotationExhaustion")
                                    },
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.edit_rotation(cx, |policy| {
                                            policy.remaining =
                                                policy.remaining.is_none().then_some(25);
                                        })
                                    },
                                )),
                            )
                            .when(policy.remaining.is_some(), |row| {
                                row.child(
                                    control("rotation-decrease", "−")
                                        .disabled(threshold == 1)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.edit_rotation(cx, |policy| {
                                                policy.remaining = policy
                                                    .remaining
                                                    .map(|value| value.saturating_sub(1).max(1));
                                            })
                                        })),
                                )
                                .child(div().child(format!("{threshold}%")))
                                .child(
                                    control("rotation-increase", "+")
                                        .disabled(threshold == 99)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.edit_rotation(cx, |policy| {
                                                policy.remaining = policy
                                                    .remaining
                                                    .map(|value| value.saturating_add(1).min(99));
                                            })
                                        })),
                                )
                                .child(
                                    control(
                                        "rotation-basis",
                                        if policy.threshold_is_used {
                                            message!(lang, "usedQuota")
                                        } else {
                                            message!(lang, "remainingQuota")
                                        },
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.edit_rotation(cx, |policy| {
                                                policy.threshold_is_used =
                                                    !policy.threshold_is_used;
                                            })
                                        },
                                    )),
                                )
                            }),
                    )
                    .children(accounts.into_iter().map(|account| {
                        let id = account.id.clone();
                        let toggle = id.clone();
                        let reorder = id.clone();
                        let position = policy.queue.iter().position(|candidate| candidate == &id);
                        let paused = policy.paused.contains(&id);
                        div()
                            .id(SharedString::from(format!("rotation-{id}")))
                            .flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .child(div().min_w_0().child(account.name.clone()))
                            .child(
                                control(
                                    "rotation-profile-toggle",
                                    if position.is_some() {
                                        message!(lang, "rotationRemove")
                                    } else {
                                        message!(lang, "rotationInclude")
                                    },
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.edit_rotation(cx, |policy| {
                                            if policy.queue.contains(&toggle) {
                                                policy.queue.retain(|id| id != &toggle);
                                                policy.paused.retain(|id| id != &toggle);
                                            } else {
                                                policy.queue.push(toggle.clone());
                                            }
                                        })
                                    },
                                )),
                            )
                            .when(position.is_some(), |row| {
                                row.child(
                                    control(
                                        "rotation-profile-pause",
                                        if paused {
                                            message!(lang, "rotationResume")
                                        } else {
                                            message!(lang, "rotationPause")
                                        },
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.edit_rotation(cx, |policy| {
                                                if policy.paused.contains(&id) {
                                                    policy.paused.retain(|entry| entry != &id);
                                                } else {
                                                    policy.paused.push(id.clone());
                                                }
                                            })
                                        },
                                    )),
                                )
                                .child(
                                    control(
                                        "rotation-profile-up",
                                        message!(lang, "rotationMoveUp"),
                                    )
                                    .disabled(position == Some(0))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.edit_rotation(cx, |policy| {
                                                if let Some(index) = policy
                                                    .queue
                                                    .iter()
                                                    .position(|id| id == &reorder)
                                                    .filter(|index| *index > 0)
                                                {
                                                    policy.queue.swap(index, index - 1);
                                                }
                                            })
                                        },
                                    )),
                                )
                            })
                    }))
            })
    }
}

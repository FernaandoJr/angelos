use super::*;
use crate::account_rotation::{Criterion, Policy};

const STRATEGIES: [(Criterion, &str); 2] = [
    (Criterion::Remaining, "rotationMostRemaining"),
    (Criterion::Reset, "rotationNearestReset"),
];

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

    pub(crate) fn save_rotation_threshold(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self
            .layout
            .account_rotation
            .get(&ProviderId::CODEX)
            .and_then(|policy| policy.remaining)
        else {
            return;
        };
        let value = self
            .rotation_threshold_input
            .read(cx)
            .value()
            .trim()
            .parse::<u8>()
            .map_or(current, |value| value.clamp(1, 99));
        self.rotation_threshold_input.update(cx, |input, cx| {
            input.set_value(value.to_string(), window, cx)
        });
        if value != current {
            self.edit_rotation(cx, |policy| policy.remaining = Some(value));
        }
    }

    pub(super) fn rotation_settings(&self, cx: &Context<Self>) -> Div {
        use gpui_kit::component::switch::Switch;

        let lang = Language::resolve(self.layout.language);
        let policy = self
            .layout
            .account_rotation
            .get(&ProviderId::CODEX)
            .cloned()
            .unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .rounded_md()
            .border_1()
            .border_color(rgb(colors(cx).border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .p_3()
                    .child(
                        div()
                            .min_w_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(message!(lang, "rotationTitle"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(colors(cx).muted))
                                    .child(message!(lang, "rotationShortWindow")),
                            ),
                    )
                    .child(
                        Switch::new("rotation-toggle")
                            .accessibility_label(message!(lang, "rotationTitle"))
                            .checked(policy.enabled)
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                this.edit_rotation(cx, |policy| policy.enabled = *checked);
                            })),
                    ),
            )
            .when(policy.enabled, |panel| {
                panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .border_t_1()
                        .border_color(rgb(colors(cx).border))
                        .p_3()
                        .child(div().flex().flex_wrap().gap_3().child(rotation_field(
                            cx,
                            message!(lang, "rotationStrategyLabel"),
                            rotation_select(
                                self,
                                cx,
                                lang,
                                "rotation-strategy",
                                policy.criterion,
                                STRATEGIES,
                                |policy, value| policy.criterion = value,
                            ),
                        )))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_3()
                                .items_end()
                                .child(rotation_field(
                                    cx,
                                    message!(lang, "rotationTriggerLabel"),
                                    rotation_select(
                                        self,
                                        cx,
                                        lang,
                                        "rotation-trigger",
                                        policy.remaining.is_some(),
                                        [
                                            (false, "rotationExhaustion"),
                                            (true, "rotationPercentage"),
                                        ],
                                        |policy, percent| policy.remaining = percent.then_some(25),
                                    ),
                                ))
                                .when(policy.remaining.is_some(), |row| {
                                    row.child(rotation_field(
                                        cx,
                                        message!(lang, "rotationQuotaLabel"),
                                        rotation_select(
                                            self,
                                            cx,
                                            lang,
                                            "rotation-basis",
                                            policy.threshold_is_used,
                                            [(false, "remainingQuota"), (true, "usedQuota")],
                                            |policy, used| policy.threshold_is_used = used,
                                        ),
                                    ))
                                    .child(
                                        div().w(px(120.)).child(
                                            Input::new(&self.rotation_threshold_input)
                                                .aria_label(message!(lang, "rotationPercentage"))
                                                .suffix(
                                                    div()
                                                        .text_sm()
                                                        .text_color(rgb(colors(cx).muted))
                                                        .child("%"),
                                                ),
                                        ),
                                    )
                                }),
                        ),
                )
            })
    }
}

fn rotation_field(cx: &App, label: impl Into<SharedString>, control: impl IntoElement) -> Div {
    div()
        .flex_1()
        .min_w(px(145.))
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(colors(cx).muted))
                .child(label.into()),
        )
        .child(control)
}

fn rotation_select<T: Copy + Eq + 'static, const N: usize>(
    workspace: &Workspace,
    cx: &Context<Workspace>,
    lang: Language,
    id: &'static str,
    selected: T,
    options: [(T, &'static str); N],
    edit: fn(&mut Policy, T),
) -> impl IntoElement {
    let label = options
        .iter()
        .find(|(value, _)| *value == selected)
        .map(|(_, key)| crate::i18n::translate(lang, key, None))
        .unwrap_or_default();
    let owner = cx.weak_entity();
    let trigger_widths = workspace.rotation_selector_widths.clone();
    let measured_widths = trigger_widths.clone();
    let selector = rotation_button(cx, id)
        .w_full()
        .accessibility_label(label.clone())
        .child(
            div()
                .flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().truncate().text_left().child(label))
                .child(
                    Icon::default()
                        .path(LucideIcon::ChevronDown.asset_path())
                        .size(px(14.))
                        .text_color(rgb(colors(cx).muted)),
                ),
        )
        .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
            let menu = if let Some(width) = trigger_widths.borrow().get(id).copied() {
                menu.min_w(width).max_w(width)
            } else {
                menu
            };
            options.into_iter().fold(menu, |menu, (value, key)| {
                let owner = owner.clone();
                menu.item(
                    PopupMenuItem::new(crate::i18n::translate(lang, key, None))
                        .checked(value == selected)
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.edit_rotation(cx, |policy| edit(policy, value));
                                if id == "rotation-trigger" {
                                    let value = this.layout.account_rotation[&ProviderId::CODEX]
                                        .remaining
                                        .unwrap_or(25);
                                    this.rotation_threshold_input.update(cx, |input, cx| {
                                        input.set_value(value.to_string(), window, cx)
                                    });
                                }
                            });
                        }),
                )
            })
        });
    div().relative().w_full().child(selector).child(
        canvas(
            |_, _, _| (),
            move |bounds, _, _, _| {
                measured_widths.borrow_mut().insert(id, bounds.size.width);
            },
        )
        .absolute()
        .size_full(),
    )
}

fn rotation_button(cx: &App, id: &'static str) -> Button {
    let palette = colors(cx);
    action_button(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(rgb(palette.text).into())
                .hover(rgb(palette.hover).into())
                .active(rgb(palette.selected).into()),
        )
        .small()
        .h(px(34.))
        .px_3()
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
}

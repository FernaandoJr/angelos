use super::*;

impl Workspace {
    pub(super) fn usage_schedule_panel(
        &self,
        account: &Account,
        input: &Entity<gpui_kit::component::input::InputState>,
        cx: &Context<Self>,
    ) -> Div {
        let language = Language::resolve(self.layout.language);
        let id = account.id.clone();
        let enabled = self.layout.automatic_usage_windows.contains_key(&id);
        let use_target =
            self.editing_usage_window_target || self.layout.usage_window_targets.contains_key(&id);
        let toggle_id = id.clone();
        let target_id = id.clone();
        let input = input.clone();
        let form = v_form().small().child(
            field().child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Checkbox::new("usage-window-enabled")
                            .small()
                            .label(message!(language, "enableAutomaticWindow"))
                            .checked(enabled)
                            .cursor_pointer()
                            .on_change(cx.listener(move |this, enabled: &bool, _, cx| {
                                if *enabled {
                                    this.layout
                                        .automatic_usage_windows
                                        .insert(toggle_id.clone(), crate::usage::now());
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
                            })),
                    )
                    .child(info_tooltip(
                        cx,
                        "usage-window-help",
                        message!(language, "automaticWindowHelp"),
                    )),
            ),
        );
        let form = if enabled {
            form.child(
                field().label_indent(false).child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Checkbox::new("usage-window-use-target")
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
                                })),
                        )
                        .child(info_tooltip(
                            cx,
                            "usage-window-target-help",
                            message!(language, "targetTimeHelp"),
                        )),
                ),
            )
            .child(
                field().label_indent(false).visible(use_target).child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div().w(rems(5.)).child(
                                Input::new(&input)
                                    .small()
                                    .aria_label(message!(language, "targetTime")),
                            ),
                        )
                        .child(
                            control("save-usage-window-target", message!(language, "save"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let value = input.read(cx).value();
                                    let value = value.trim();
                                    if let Some(minute) = automatic_window::parse_target(value) {
                                        this.layout.usage_window_targets.insert(id.clone(), minute);
                                        this.layout
                                            .automatic_usage_windows
                                            .insert(id.clone(), crate::usage::now());
                                        this.editing_usage_window_target = false;
                                    } else {
                                        this.usage_schedule_error = Some(
                                            crate::i18n::UiError::message("invalidTargetTime"),
                                        );
                                        cx.notify();
                                        return;
                                    }
                                    this.usage_schedule_error = None;
                                    this.persist(cx);
                                })),
                        ),
                ),
            )
        } else {
            form
        };
        div().flex().flex_col().gap_2().child(form).children(
            self.usage_schedule_error.as_ref().map(|error| {
                div()
                    .text_sm()
                    .text_color(rgb(colors(cx).error))
                    .child(error.localized(language))
            }),
        )
    }
}

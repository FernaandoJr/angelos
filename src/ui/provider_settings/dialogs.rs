use super::*;

impl Workspace {
    pub(crate) fn open_project_accounts_dialog(
        &self,
        project: uuid::Uuid,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.weak_entity();
        let changes = cx.new(|_| std::collections::BTreeMap::<AccountId, bool>::new());
        window.open_dialog(cx, move |dialog, window, cx| {
            let width = px(600.).min(window.viewport_size().width * 0.9);
            let columns = if width >= px(480.) {
                3
            } else if width >= px(340.) {
                2
            } else {
                1
            };
            let body = owner.update(cx, |this, cx| {
                let language = Language::resolve(this.layout.language);
                let session = this
                    .project_sessions
                    .as_ref()
                    .and_then(|state| state.projects.get(&project));
                let choices = div()
                    .id("project-account-choices")
                    .w_full()
                    .p_1()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .when(this.accounts.is_empty(), |choices| {
                        choices.child(message!(language, "noAccounts"))
                    })
                    .children(this.accounts.chunks(columns).map(|accounts| {
                        div()
                            .w_full()
                            .flex()
                            .flex_shrink_0()
                            .gap_4()
                            .children(accounts.iter().map(|account| {
                                let id = account.id.clone();
                                let initial = session
                                    .is_some_and(|session| session.account_fully_enabled(&id));
                                let selected =
                                    changes.read(cx).get(&id).copied().unwrap_or(initial);
                                let draft = changes.clone();
                                action_button(format!("project-account-{id}"))
                                    .outline()
                                    .selected(selected)
                                    .relative()
                                    .focus_ring(false)
                                    .flex_1()
                                    .min_w_0()
                                    .h(rems(5.25))
                                    .p_0()
                                    .rounded_lg()
                                    .when(selected, |card| {
                                        card.border_color(rgb(colors(cx).primary))
                                    })
                                    .accessibility_label(account.name.clone())
                                    .tooltip(account.name.clone())
                                    .child(
                                        div()
                                            .size_full()
                                            .relative()
                                            .px_3()
                                            .py_2()
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .justify_center()
                                            .gap_2()
                                            .when(selected, |card| {
                                                card.child(
                                                    div()
                                                        .absolute()
                                                        .top_2()
                                                        .right_2()
                                                        .size_5()
                                                        .rounded_full()
                                                        .bg(rgb(colors(cx).primary))
                                                        .text_color(rgb(colors(cx).primary_text))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .child(
                                                            Icon::default()
                                                                .path(
                                                                    LucideIcon::Check.asset_path(),
                                                                )
                                                                .size(rems(0.75)),
                                                        ),
                                                )
                                            })
                                            .child(provider_mark(
                                                cx,
                                                Some(&account.provider),
                                                rems(1.5),
                                                LucideIcon::Bot,
                                            ))
                                            .child(
                                                div()
                                                    .w_full()
                                                    .truncate()
                                                    .text_center()
                                                    .text_sm()
                                                    .line_height(rems(1.25))
                                                    .child(account.name.clone()),
                                            ),
                                    )
                                    .on_click(move |_, window, cx| {
                                        draft.update(cx, |changes, _| {
                                            if changes.remove(&id).is_none() {
                                                changes.insert(id.clone(), !initial);
                                            }
                                        });
                                        window.refresh();
                                    })
                            }))
                            .children((accounts.len()..columns).map(|_| div().flex_1().min_w_0()))
                    }));
                (
                    language,
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .pb_4()
                        .child(
                            div()
                                .px_1()
                                .text_sm()
                                .text_color(rgb(colors(cx).muted))
                                .child(message!(language, "agents")),
                        )
                        .child(choices)
                        .children(this.error.iter().map(|error| {
                            div()
                                .text_sm()
                                .text_color(rgb(colors(cx).error))
                                .child(error.localized(language))
                        })),
                )
            });
            let Ok((language, body)) = body else {
                return dialog;
            };
            let owner = owner.clone();
            let draft = changes.clone();
            dialog
                .centered()
                .bg(rgb(colors(cx).surface))
                .w(width)
                .title(name.clone())
                .overlay(true)
                .on_ok(|_, _, _| false)
                .child(body)
                .footer(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap_3()
                        .child(
                            control("cancel-project-accounts", message!(language, "cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            control("save-project-accounts", message!(language, "save"))
                                .primary()
                                .on_click(move |_, window, cx| {
                                    let selected = draft.read(cx).clone();
                                    if owner
                                        .update(cx, |this, cx| {
                                            this.save_project_account_selection(
                                                project, &selected, window, cx,
                                            )
                                        })
                                        .unwrap_or(false)
                                    {
                                        window.close_dialog(cx);
                                    }
                                }),
                        ),
                )
        });
    }

    pub(crate) fn open_add_account_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        let owner = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, cx| {
            let body = owner.update(cx, |this, cx| {
                let language = Language::resolve(this.layout.language);
                (
                    language,
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(this.account_name_form(cx))
                        .children(this.error.iter().map(|error| {
                            div()
                                .text_sm()
                                .text_color(rgb(colors(cx).error))
                                .child(error.localized(language))
                        })),
                )
            });
            let Ok((language, body)) = body else {
                return dialog;
            };
            let close = owner.clone();
            dialog
                .centered()
                .bg(rgb(colors(cx).surface))
                .w(px(400.).min(window.viewport_size().width * 0.9))
                .title(message!(language, "addAccount"))
                .close_button(false)
                .overlay(true)
                .on_ok(|_, _, _| false)
                .on_close(move |_, window, cx| {
                    let _ = close.update(cx, |this, cx| this.clear_account_edit(window, cx));
                })
                .child(body)
        });
        let input = self.account_name.clone();
        window.on_next_frame(move |window, cx| input.read(cx).focus_handle(cx).focus(window, cx));
    }

    fn account_name_form(&self, cx: &Context<Self>) -> Form {
        let language = Language::resolve(self.layout.language);
        v_form()
            .small()
            .child(
                field().label(message!(language, "accountName")).child(
                    Input::new(&self.account_name)
                        .disabled(self.saving_account)
                        .aria_label(crate::i18n::message!(language, "accountName")),
                ),
            )
            .footer(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        control("save-account", message!(language, "add"))
                            .primary()
                            .disabled(self.saving_account)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.save_account(window, cx)),
                            ),
                    )
                    .child(
                        control("cancel-edit", message!(language, "cancel")).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.clear_account_edit(window, cx);
                                window.close_dialog(cx);
                            },
                        )),
                    ),
            )
    }
}

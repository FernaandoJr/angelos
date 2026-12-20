use super::*;

impl Workspace {
    pub(crate) fn accounts_view(&self, cx: &Context<Self>) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
        let registry = crate::provider::registry();
        let orphans: Vec<_> = self
            .accounts
            .iter()
            .filter(|account| registry.resolve(&account.provider).is_err())
            .collect();
        let planned: Vec<_> = crate::provider::catalog::planned(registry).collect();
        div().id("accounts-view").w_full().child(
            div()
                .max_w(crate::theme::ui_rem(660.))
                .flex()
                .flex_col()
                .gap_6()
                .children(
                    registry
                        .adapters()
                        .map(|adapter| self.provider_section(adapter.as_ref(), cx)),
                )
                .when(!orphans.is_empty(), |view| {
                    view.child(self.unavailable_provider_accounts(cx, &orphans))
                })
                .when(!planned.is_empty(), |view| {
                    view.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(message!(language, "plannedIntegrations")),
                            )
                            .child(div().flex().flex_wrap().gap_2().children(
                                planned.into_iter().map(|candidate| {
                                    control(
                                        (
                                            ElementId::from("planned-provider"),
                                            SharedString::from(candidate.id.to_string()),
                                        ),
                                        candidate.name,
                                    )
                                    .icon(
                                        Icon::default().path(LucideIcon::ExternalLink.asset_path()),
                                    )
                                    .tooltip(message!(language, "openDocumentation"))
                                    .on_click(move |_, _, cx| cx.open_url(candidate.documentation))
                                }),
                            )),
                    )
                }),
        )
    }

    fn provider_section(
        &self,
        adapter: &dyn crate::provider::ProviderAdapter,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let language = Language::resolve(self.layout.language);
        use crate::provider::{Capability, Support};
        let provider = adapter.id();
        let accounts: Vec<_> = self
            .accounts
            .iter()
            .filter(|account| account.provider == provider)
            .collect();
        let missing = self.provider_cli.get(&provider).is_some_and(Result::is_err);
        let installing = self.installing_cli.contains(&provider);
        div()
            .id(SharedString::from(format!("provider-{provider}")))
            .flex()
            .flex_col()
            .gap_3()
            .p(spacing::PANEL_INSET)
            .rounded_md()
            .border_1()
            .border_color(rgb(colors(cx).border))
            .bg(rgb(colors(cx).surface))
            .shadow(crate::theme::Shadow::Sm.layers(cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(provider_icon(cx, &provider))
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(adapter.name()),
                    )
                    .when_some(
                        crate::provider::catalog::CANDIDATES
                            .iter()
                            .find(|candidate| candidate.id == provider),
                        |heading, candidate| {
                            heading.child(
                                icon_control(
                                    SharedString::from(format!("provider-docs-{provider}")),
                                    LucideIcon::ExternalLink,
                                    message!(language, "documentation"),
                                )
                                .ml_auto()
                                .tooltip(message!(language, "documentation"))
                                .on_click(move |_, _, cx| cx.open_url(candidate.documentation)),
                            )
                        },
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(colors(cx).muted))
                    .child(crate::i18n::translate(
                        language,
                        adapter.description_key(),
                        None,
                    )),
            )
            .when(missing || installing, |section| {
                let row = div().flex().items_center();
                let id = provider.clone();
                if adapter.installer().is_some() {
                    section.child(
                        row.child(
                            control(
                                SharedString::from(format!("install-cli-{id}")),
                                if installing {
                                    message!(language, "installingCli")
                                } else {
                                    message!(language, "installCli")
                                },
                            )
                            .disabled(installing)
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.install_provider_cli(id.clone(), window, cx);
                                },
                            )),
                        ),
                    )
                } else {
                    section.when_some(
                        crate::provider::catalog::CANDIDATES
                            .iter()
                            .find(|entry| entry.id == id),
                        |section, entry| {
                            section.child(
                                row.child(
                                    control(
                                        SharedString::from(format!("install-guide-{id}")),
                                        message!(language, "installationGuide"),
                                    )
                                    .on_click(move |_, _, cx| cx.open_url(entry.setup)),
                                ),
                            )
                        },
                    )
                }
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(Capability::ALL.chunks(3).map(|row| {
                        div()
                            .flex()
                            .gap_4()
                            .children(row.iter().map(|&capability| {
                                let (icon, color, text) = match adapter.support(capability) {
                                    Support::Supported => (
                                        LucideIcon::Check,
                                        colors(cx).success,
                                        crate::i18n::translate(
                                            language,
                                            capability.label_key(),
                                            None,
                                        ),
                                    ),
                                    Support::Unsupported(reason) => (
                                        LucideIcon::Minus,
                                        colors(cx).muted,
                                        message!(
                                            language,
                                            "providerCapabilityExplanation",
                                            capability = crate::i18n::translate(
                                                language,
                                                capability.label_key(),
                                                None
                                            ),
                                            reason = crate::i18n::translate(language, reason, None),
                                        ),
                                    ),
                                };
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .gap_2()
                                    .text_xs()
                                    .child(
                                        div().flex_shrink_0().child(
                                            Icon::default()
                                                .path(icon.asset_path())
                                                .size(crate::theme::ui_rem(12.))
                                                .text_color(rgb(color)),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_color(rgb(colors(cx).muted))
                                            .child(text),
                                    )
                            }))
                            .children((row.len()..3).map(|_| div().flex_1().min_w_0()))
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(message!(language, "accounts")),
                            )
                            .child(
                                control(
                                    (
                                        ElementId::from("add-account"),
                                        SharedString::from(provider.to_string()),
                                    ),
                                    message!(language, "add"),
                                )
                                .primary()
                                .icon(Icon::default().path(LucideIcon::Plus.asset_path()))
                                .disabled(missing || installing)
                                .on_click({
                                    let provider = provider.clone();
                                    cx.listener(move |this, _, window, cx| {
                                        this.begin_account(provider.clone(), window, cx)
                                    })
                                }),
                            ),
                    )
                    .when(accounts.is_empty(), |card| {
                        card.child(
                            div()
                                .text_sm()
                                .text_color(rgb(colors(cx).muted))
                                .child(message!(language, "noAccounts")),
                        )
                    })
                    .when(!accounts.is_empty(), |card| {
                        card.child(self.provider_accounts(&provider, &accounts, cx))
                    }),
            )
            .when(provider == ProviderId::CODEX, |section| {
                section.child(self.rotation_settings(&accounts, cx))
            })
    }

    fn unavailable_provider_accounts(&self, cx: &App, accounts: &[&Account]) -> Div {
        let language = Language::resolve(self.layout.language);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(message!(language, "unavailableProviders")),
            )
            .children(accounts.iter().map(|account| {
                let reason =
                    crate::provider::Unavailable::UnknownProvider(account.provider.clone());
                div()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(colors(cx).border))
                    .child(message!(
                        language,
                        "accountAndProvider",
                        account = account.name.as_str(),
                        provider = account.provider.to_string()
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(colors(cx).muted))
                            .child(reason.localized(language)),
                    )
            }))
    }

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

    fn provider_accounts(
        &self,
        provider: &ProviderId,
        accounts: &[&Account],
        cx: &Context<Self>,
    ) -> Accordion {
        let language = Language::resolve(self.layout.language);
        let ids: Vec<_> = accounts.iter().map(|account| account.id.clone()).collect();
        let owner = cx.weak_entity();
        let accordion = Accordion::new(SharedString::from(format!("provider-accounts-{provider}")))
            .w_full()
            .h_auto()
            .small()
            .bordered(false)
            .rounded_md()
            .overflow_hidden()
            .on_toggle_click(move |open, window, cx| {
                let id = open.first().and_then(|&index| ids.get(index)).cloned();
                let _ = owner.update(cx, |this, cx| {
                    this.set_expanded_provider_account(id, window, cx);
                });
            });
        accounts
            .iter()
            .enumerate()
            .fold(accordion, |accordion, (index, account)| {
                let open = self.expanded_provider_account.as_ref() == Some(&account.id);
                let first = index == 0;
                let last = index + 1 == accounts.len();
                let status = if self.codex_sign_ins.contains_key(&account.id) {
                    Some((message!(language, "waitingForSignIn"), colors(cx).muted))
                } else {
                    self.browser_logins
                        .get(&account.id)
                        .map(|status| match status {
                            None => (message!(language, "waitingForSignIn"), colors(cx).muted),
                            Some(true) => (message!(language, "connected"), colors(cx).success),
                            Some(false) => {
                                (message!(language, "signInIncomplete"), colors(cx).error)
                            }
                        })
                };
                let id = account.id.clone();
                let email = self
                    .usage
                    .get(&id)
                    .and_then(|usage| usage.identity.as_ref())
                    .map(|identity| identity.email.trim())
                    .filter(|email| !email.is_empty());
                let check = self.profile_checks.get(&id);
                let checking = check.is_some_and(Option::is_none);
                let title = div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(account.name.clone()),
                            )
                            .when_some(email, |labels, email| {
                                labels.child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(colors(cx).muted))
                                        .child(email.to_owned()),
                                )
                            }),
                    )
                    .when_some(status, |row, (status, color)| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(rgb(color))
                                .child(status),
                        )
                    })
                    .child(
                        icon_control(
                            (
                                ElementId::from("check-profile"),
                                SharedString::from(id.clone()),
                            ),
                            LucideIcon::RefreshCw,
                            message!(language, "testProfile"),
                        )
                        .tooltip(check.map_or_else(
                            || message!(language, "testProfile"),
                            |result| match result {
                                None => message!(language, "checkingProfile"),
                                Some(Ok(health)) => health.localized(language),
                                Some(Err(error)) => error.localized(language),
                            },
                        ))
                        .flex_shrink_0()
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                cx.stop_propagation();
                                if !checking {
                                    this.check_profile(id.clone(), window, cx);
                                }
                            },
                        )),
                    )
                    .child(
                        icon_control(
                            (
                                ElementId::from("delete-provider-account"),
                                SharedString::from(account.id.clone()),
                            ),
                            LucideIcon::Trash2,
                            message!(language, "deleteAccount"),
                        )
                        .tooltip(message!(language, "deleteAccount"))
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .foreground(rgb(colors(cx).error).into())
                                .hover(Hsla::from(rgb(colors(cx).error)).opacity(0.15))
                                .active(Hsla::from(rgb(colors(cx).error)).opacity(0.25)),
                        )
                        .flex_shrink_0()
                        .on_click(cx.listener({
                            let id = account.id.clone();
                            move |this, _, window, cx| {
                                cx.stop_propagation();
                                if this.deleting_provider_account.is_none() {
                                    this.confirm_provider_account_deletion(&id, window, cx);
                                }
                            }
                        })),
                    );
                accordion.item(|item| {
                    let mut title_style = StyleRefinement::default().cursor_pointer();
                    if first {
                        title_style = title_style.rounded_t_md();
                    }
                    if last && !open {
                        title_style = title_style.rounded_b_md();
                    }
                    let item = item
                        .title(title)
                        .open(open)
                        .when(first, |item| item.rounded_t_md())
                        .when(last, |item| item.rounded_b_md())
                        .title_style(title_style)
                        .hover(|style| style.bg(rgb(colors(cx).hover)));
                    if open {
                        item.child(self.provider_account_form(account, cx))
                    } else {
                        item
                    }
                })
            })
    }

    fn provider_account_form(&self, account: &Account, cx: &Context<Self>) -> Div {
        let language = Language::resolve(self.layout.language);
        let id = account.id.clone();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .when(
                account.provider == crate::provider::ProviderId::CODEX,
                |panel| panel.child(self.codex_sign_in_controls(account, cx)),
            )
            .when(
                account.provider != crate::provider::ProviderId::CODEX
                    && self.browser_logins.get(&id) == Some(&Some(false)),
                |panel| {
                    let id = id.clone();
                    panel.child(
                        div().flex().child(
                            control("retry-provider-login", message!(language, "retrySignIn"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.login(&id, window, cx)
                                })),
                        ),
                    )
                },
            )
            .child(
                v_form().small().child(
                    field().label(message!(language, "accountName")).child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div().w(crate::theme::ui_rem(180.)).min_w_0().child(
                                    Input::new(&self.rename_account_name)
                                        .aria_label(crate::i18n::message!(language, "accountName"))
                                        .small(),
                                ),
                            )
                            .child(
                                control("save-provider-account-name", message!(language, "save"))
                                    .primary()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.save_account_name(&id, window, cx)
                                    })),
                            ),
                    ),
                ),
            )
            .when_some(self.usage_schedule_input.as_ref(), |panel, input| {
                panel.child(self.usage_schedule_panel(account, input, cx))
            })
    }

    fn codex_sign_in_controls(&self, account: &Account, cx: &Context<Self>) -> Div {
        use crate::workspace::CodexSignIn;

        let language = Language::resolve(self.layout.language);
        let id = account.id.clone();
        if let Some(attempt) = self.codex_sign_ins.get(&id) {
            let cancel_id = id.clone();
            let panel = div().flex().flex_col().gap_2();
            let panel = match attempt {
                CodexSignIn::Confirm(replacement) => {
                    let label = if replacement.changes_account() {
                        message!(
                            language,
                            "codexSignInConfirmChange",
                            previous = replacement.previous_email.as_deref().unwrap_or_default(),
                            account = replacement.email.as_str()
                        )
                    } else {
                        message!(
                            language,
                            "codexSignInConfirm",
                            account = replacement.email.as_str()
                        )
                    };
                    panel.child(div().text_sm().child(label)).child(
                        control(
                            "apply-codex-sign-in",
                            message!(language, "codexSignInApply"),
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.confirm_codex_sign_in(id.clone(), window, cx);
                            },
                        )),
                    )
                }
                CodexSignIn::Browser { url, .. } => panel
                    .child(
                        div()
                            .text_sm()
                            .child(message!(language, "codexSignInAwaitBrowser")),
                    )
                    .when_some(url.clone(), |panel, url| {
                        panel.child(
                            control(
                                "reopen-codex-browser-sign-in",
                                message!(language, "codexSignInBrowser"),
                            )
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                        )
                    }),
                CodexSignIn::Applying => {
                    return panel.child(
                        div()
                            .text_sm()
                            .child(message!(language, "codexSignInApplying")),
                    );
                }
            };
            return panel.child(
                control("cancel-codex-sign-in", message!(language, "cancel")).on_click(
                    cx.listener(move |this, _, _, cx| this.cancel_codex_sign_in(&cancel_id, cx)),
                ),
            );
        }
        let identity = self
            .usage
            .get(&id)
            .and_then(|usage| usage.identity.as_ref());
        let signed_in = identity.is_some() || self.browser_logins.get(&id) == Some(&Some(true));
        div().child(
            control(
                "codex-browser-sign-in",
                if signed_in {
                    message!(language, "codexSignInAgain")
                } else {
                    message!(language, "codexSignInBrowser")
                },
            )
            .on_click(cx.listener(move |this, _, window, cx| this.login(&id, window, cx))),
        )
    }

    fn confirm_provider_account_deletion(
        &mut self,
        id: &AccountId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.agent(id).is_none() {
            return;
        }
        if self.codex_sign_ins.contains_key(id) {
            self.error = Some(crate::i18n::UiError::message("codexSignInInProgress"));
            cx.notify();
            return;
        }
        self.error = None;
        let id = id.clone();
        let owner = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, cx| {
            let Ok((language, deleting, error, account)) = owner.read_with(cx, |this, _| {
                let language = Language::resolve(this.layout.language);
                (
                    language,
                    this.deleting_provider_account.as_ref() == Some(&id),
                    this.error.as_ref().map(|error| error.localized(language)),
                    this.agent(&id).map(|account| account.name.clone()),
                )
            }) else {
                return dialog;
            };
            let exists = account.is_some();
            let message =
                account.map(|name| message!(language, "confirmAccountDeletion", account = name));
            let id = id.clone();
            let owner = owner.clone();
            dialog
                .centered()
                .bg(rgb(colors(cx).surface))
                .w(px(440.).min(window.viewport_size().width * 0.9))
                .title(message!(language, "deleteAccount"))
                .overlay(true)
                .keyboard(!deleting)
                .overlay_closable(!deleting)
                .close_button(false)
                .on_ok(|_, _, _| false)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .children(message.map(|message| div().text_sm().child(message)))
                        .children(error.map(|error| {
                            div()
                                .text_sm()
                                .text_color(rgb(colors(cx).error))
                                .child(error)
                        }))
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(
                                    control(
                                        "cancel-account-deletion",
                                        message!(language, "cancel"),
                                    )
                                    .disabled(deleting)
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    control(
                                        "confirm-account-deletion",
                                        if deleting {
                                            message!(language, "deleting")
                                        } else {
                                            message!(language, "delete")
                                        },
                                    )
                                    .danger()
                                    .loading(deleting)
                                    .disabled(deleting || !exists)
                                    .on_click(
                                        move |_, window, cx| {
                                            let _ = owner.update(cx, |this, cx| {
                                                this.delete_provider_account(
                                                    id.clone(),
                                                    window,
                                                    cx,
                                                );
                                            });
                                        },
                                    ),
                                ),
                        ),
                )
        });
    }

    pub(crate) fn set_expanded_provider_account(
        &mut self,
        id: Option<AccountId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.expanded_provider_account == id {
            return;
        }
        self.expanded_provider_account = id;
        self.usage_schedule_input = None;
        self.editing_usage_window_target = false;
        self.usage_schedule_error = None;
        cx.notify();
        let Some(id) = self.expanded_provider_account.clone() else {
            return;
        };
        let Some(account) = self.agent(&id) else {
            return;
        };
        let name = account.name.clone();
        self.rename_account_name
            .update(cx, |input, cx| input.set_value(name, window, cx));
        if !crate::provider::registry().supports(
            &account.provider,
            crate::provider::Capability::AutomaticUsageWindow,
        ) {
            return;
        }
        let home = account.home.clone();
        let target = self.layout.usage_window_targets.get(&id).copied();
        self.usage_schedule_input = Some(cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("23:00");
            if let Some(target) = target {
                input.set_value(format!("{:02}:{:02}", target / 60, target % 60), window, cx);
            }
            input
        }));
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { automatic_window::history(&home) })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                if let Ok(records) = result {
                    this.usage_schedule_history.entry(id).or_insert(records);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn usage_schedule_panel(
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

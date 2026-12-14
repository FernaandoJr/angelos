use gpui_kit::component::{
    Disableable, Sizable, WindowExt,
    button::ButtonVariants,
    input::{Textarea, TextareaState},
    menu::{DropdownMenu, PopupMenuItem},
    notification::Notification,
    switch::Switch,
};
use gpui_kit::{prelude::FluentBuilder, *};
use uuid::Uuid;

use crate::{
    accounts::{Account, AccountId},
    custom_themes::ThemeFile,
    i18n::{Language, UiError, message, translate},
    provider::{Capability, registry},
    settings::SettingsPage,
    theme::{Appearance, colors},
    theme_ai::{POLL_INTERVAL, Store, ThemeRequest, valid_brief},
    ui::action_button,
    workspace::Workspace,
};

impl Workspace {
    pub(crate) fn watch_theme_inbox(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |owner, cx| {
            loop {
                let latest = cx.background_spawn(async { Store::open()?.inbox() }).await;
                if let Ok(latest) = latest {
                    let updated = owner.update_in(cx, |this, window, cx| {
                        if this.theme_inbox == latest {
                            return;
                        }
                        let arrived = latest.proposals.iter().any(|proposal| {
                            !this
                                .theme_inbox
                                .proposals
                                .iter()
                                .any(|known| known.id == proposal.id)
                        });
                        this.theme_inbox = latest;
                        if arrived {
                            let language = Language::resolve(this.layout.language);
                            let owner = cx.weak_entity();
                            window.push_notification(
                                Notification::success(t(language, "themeAiReady")).action(
                                    move |_, _, cx| {
                                        let owner = owner.clone();
                                        action_button("theme-ai-review-toast")
                                            .small()
                                            .label(t(language, "themeAiReview"))
                                            .on_click(cx.listener(move |note, _, window, cx| {
                                                let _ = owner.update(cx, |this, cx| {
                                                    this.show_settings_page(
                                                        SettingsPage::Appearance,
                                                        window,
                                                        cx,
                                                    );
                                                });
                                                note.dismiss(window, cx);
                                            }))
                                    },
                                ),
                                cx,
                            );
                        }
                        cx.notify();
                    });
                    if updated.is_err() {
                        break;
                    }
                } else if owner.upgrade().is_none() {
                    break;
                }
                cx.background_executor().timer(POLL_INTERVAL).await;
            }
        })
    }

    pub(crate) fn theme_proposals(&self, language: Language, cx: &Context<Self>) -> Div {
        let inbox = &self.theme_inbox;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .when(
                !inbox.proposals.is_empty() || !inbox.pending.is_empty(),
                |panel| {
                    panel.child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t(language, "themeAiInbox")),
                    )
                },
            )
            .children(inbox.pending.iter().map(|request| {
                let id = request.id;
                let agent = self.agent(&request.agent).map_or_else(
                    || t(language, "genericAgent"),
                    |account| account.name.clone(),
                );
                inbox_row(cx)
                    .child(div().flex_1().text_sm().child(message!(
                        language,
                        "themeAiWaiting",
                        agent = agent.as_str()
                    )))
                    .child(
                        action_button(SharedString::from(format!("theme-copy-{id}")))
                            .small()
                            .ghost()
                            .label(t(language, "themeAiCopy"))
                            .on_click({
                                let instruction = request.instruction();
                                move |_, window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        instruction.clone(),
                                    ));
                                    window.push_notification(
                                        Notification::info(t(language, "themeAiCopied")),
                                        cx,
                                    );
                                }
                            }),
                    )
                    .child(
                        action_button(SharedString::from(id.to_string()))
                            .small()
                            .ghost()
                            .label(t(language, "cancel"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.dismiss_theme_request(id, cx)
                            })),
                    )
            }))
            .children(inbox.proposals.iter().map(|proposal| {
                let id = proposal.id;
                let file = proposal.theme.clone();
                inbox_row(cx)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(proposal.theme.name.clone()),
                    )
                    .child(
                        action_button(SharedString::from(format!("theme-review-{id}")))
                            .small()
                            .label(t(language, "themeAiReview"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_ai_theme_proposal(id, file.clone(), window, cx);
                            })),
                    )
                    .child(
                        action_button(SharedString::from(format!("theme-dismiss-{id}")))
                            .small()
                            .ghost()
                            .label(t(language, "themeAiDismiss"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.dismiss_theme_request(id, cx)
                            })),
                    )
            }))
    }

    pub(crate) fn dismiss_theme_request(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if let Err(error) = Store::open().and_then(|store| store.dismiss(id)) {
            self.error = Some(UiError::with_arg(
                "themeAiFailed",
                "detail",
                error.to_string(),
            ));
        } else {
            self.theme_inbox.pending.retain(|request| request.id != id);
            self.theme_inbox
                .proposals
                .retain(|proposal| proposal.id != id);
        }
        cx.notify();
    }

    pub(crate) fn open_theme_request(
        &self,
        seed: Option<ThemeFile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let accounts: Vec<_> = self
            .accounts
            .iter()
            .filter(|account| registry().supports(&account.provider, Capability::McpTools))
            .cloned()
            .collect();
        let language = Language::resolve(self.layout.language);
        let owner = cx.weak_entity();
        let revising = seed.is_some();
        let editor = cx.new(|cx| {
            let brief = cx.new(|cx| {
                TextareaState::new(window, cx).placeholder(t(language, "themeAiExample"))
            });
            cx.observe(&brief, |_, _, cx| cx.notify()).detach();
            ThemeBrief {
                owner,
                language,
                brief,
                base: seed.as_ref().map(|theme| theme.base),
                terminal: seed.as_ref().is_some_and(|theme| theme.terminal.is_some()),
                seed,
                selected: (accounts.len() == 1).then(|| accounts[0].id.clone()),
                accounts,
            }
        });
        window.open_dialog(cx, move |dialog, window, _| {
            dialog
                .centered()
                .w((window.viewport_size().width - px(32.)).min(px(550.)))
                .title(t(
                    language,
                    if revising {
                        "themeAiRefine"
                    } else {
                        "themeAiCreate"
                    },
                ))
                .on_ok(|_, _, _| false)
                .child(editor.clone())
        });
    }

    fn dispatch_theme_request(
        &mut self,
        account: Account,
        request: ThemeRequest,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        self.theme_inbox.pending.push(request.clone());
        cx.notify();
        crate::diagnostics::event(
            "theme.request.created",
            serde_json::json!({"id":request.id,"profile":account.id}),
        );
        let instruction = request.instruction();
        let manual = instruction.clone();
        let account_id = account.id.clone();
        let request_id = request.id;
        cx.spawn_in(window, async move |owner, cx| {
            let outcome = cx
                .background_spawn(async move {
                    let Ok(target) = crate::mcp::capture_target_in(registry(), &account) else {
                        return None;
                    };
                    let thread = target.conversation().to_owned();
                    if let Err(error) = target.check_conversation(Some(&thread)) {
                        return Some(Err(error.to_string()));
                    }
                    Some(
                        target
                            .send("Angelos", &instruction, None)
                            .and_then(|_| {
                                if Store::open()?.has_proposal(request_id) {
                                    Ok(())
                                } else {
                                    Err(std::io::Error::other(
                                        "the agent finished without submitting a theme proposal",
                                    ))
                                }
                            })
                            .map_err(|error| error.to_string()),
                    )
                })
                .await;
            let _ = owner.update_in(cx, |this, window, cx| {
                let language = Language::resolve(this.layout.language);
                if !this
                    .theme_inbox
                    .pending
                    .iter()
                    .any(|pending| pending.id == request.id)
                {
                    return;
                }
                match outcome {
                    None => {
                        cx.write_to_clipboard(ClipboardItem::new_string(manual));
                        this.open_agent(account_id, window, cx);
                        // Keep the current editor available if the request came from a draft.
                        if request.seed.is_none() {
                            this.settings_page = None;
                            cx.notify();
                        }
                        window.push_notification(
                            Notification::info(t(language, "themeAiCopied")),
                            cx,
                        );
                    }
                    Some(Err(error)) => {
                        crate::diagnostics::event(
                            "theme.request.failed",
                            serde_json::json!({"id":request.id,"error":error}),
                        );
                        window.push_notification(
                            Notification::error(message!(
                                language,
                                "themeAiFailed",
                                detail = error.as_str()
                            )),
                            cx,
                        );
                    }
                    Some(Ok(())) => {}
                }
            });
        })
        .detach();
    }
}

fn t(language: Language, key: &str) -> String {
    translate(language, key, None)
}

fn inbox_row(cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .p_2()
        .rounded_md()
        .bg(rgb(colors(cx).surface))
        .border_1()
        .border_color(rgb(colors(cx).border))
}

struct ThemeBrief {
    owner: WeakEntity<Workspace>,
    language: Language,
    brief: Entity<TextareaState>,
    base: Option<Appearance>,
    seed: Option<ThemeFile>,
    terminal: bool,
    selected: Option<AccountId>,
    accounts: Vec<Account>,
}

impl ThemeBrief {
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self
            .accounts
            .iter()
            .find(|account| Some(&account.id) == self.selected.as_ref())
            .cloned()
        else {
            return;
        };
        let brief = self.brief.read(cx).value().trim().to_owned();
        let request = Store::open().and_then(|store| {
            store.create_request(
                account.id.clone(),
                brief,
                self.base,
                self.terminal,
                self.seed.clone(),
            )
        });
        match request {
            Ok(request) => {
                let _ = self.owner.update(cx, |workspace, cx| {
                    workspace.dispatch_theme_request(account, request, window, cx)
                });
                window.close_dialog(cx);
            }
            Err(error) => {
                let detail = error.to_string();
                window.push_notification(
                    Notification::error(message!(
                        self.language,
                        "themeAiFailed",
                        detail = detail.as_str()
                    )),
                    cx,
                );
            }
        }
    }
}

impl Render for ThemeBrief {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = self.language;
        let account_label = |account: &Account| {
            let provider = registry()
                .resolve(&account.provider)
                .map_or("Angelos", |adapter| adapter.name());
            format!("{} · {provider}", account.name)
        };
        let selected = self
            .accounts
            .iter()
            .find(|account| Some(&account.id) == self.selected.as_ref());
        let can_send = selected.is_some() && valid_brief(&self.brief.read(cx).value());
        let account_label_now = selected.map_or_else(|| t(language, "themeAiAgent"), account_label);
        let owner = cx.weak_entity();
        let agent_owner = owner.clone();
        let accounts = self.accounts.clone();
        let selected_id = self.selected.clone();
        let picked_base = self.base;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(colors(cx).muted))
                    .child(t(language, "themeAiHelp")),
            )
            .child(
                Textarea::new(&self.brief)
                    .h_24()
                    .aria_label(t(language, "themeAiBrief")),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        action_button("theme-ai-agent")
                            .small()
                            .label(account_label_now)
                            .disabled(accounts.is_empty())
                            .dropdown_menu(move |menu, _, _| {
                                accounts.iter().fold(menu, |menu, account| {
                                    let id = account.id.clone();
                                    let owner = agent_owner.clone();
                                    menu.item(
                                        PopupMenuItem::new(account_label(account))
                                            .checked(selected_id.as_ref() == Some(&id))
                                            .on_click(move |_, _, cx| {
                                                let _ = owner.update(cx, |this, cx| {
                                                    this.selected = Some(id.clone());
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                })
                            }),
                    )
                    .when(self.seed.is_none(), |row| {
                        row.child(
                            action_button("theme-ai-base")
                                .small()
                                .label(t(
                                    language,
                                    picked_base.map_or("themeAiAutoBase", Appearance::label),
                                ))
                                .dropdown_menu(move |menu, _, _| {
                                    [
                                        None,
                                        Some(Appearance::Light),
                                        Some(Appearance::Dark),
                                        Some(Appearance::HighContrast),
                                    ]
                                    .into_iter()
                                    .fold(
                                        menu,
                                        |menu, choice| {
                                            let owner = owner.clone();
                                            menu.item(
                                                PopupMenuItem::new(t(
                                                    language,
                                                    choice.map_or(
                                                        "themeAiAutoBase",
                                                        Appearance::label,
                                                    ),
                                                ))
                                                .checked(choice == picked_base)
                                                .on_click(move |_, _, cx| {
                                                    let _ = owner.update(cx, |this, cx| {
                                                        this.base = choice;
                                                        cx.notify();
                                                    });
                                                }),
                                            )
                                        },
                                    )
                                }),
                        )
                    }),
            )
            .child(
                Switch::new("theme-ai-terminal")
                    .small()
                    .label(t(language, "themeTerminalColors"))
                    .checked(self.terminal)
                    .on_change(cx.listener(|this, checked: &bool, _, cx| {
                        this.terminal = *checked;
                        cx.notify();
                    })),
            )
            .when(self.accounts.is_empty(), |panel| {
                panel.child(
                    div()
                        .text_sm()
                        .text_color(rgb(colors(cx).muted))
                        .child(t(language, "themeAiNoAgents")),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        action_button("theme-ai-cancel")
                            .small()
                            .label(t(language, "cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        action_button("theme-ai-generate")
                            .small()
                            .primary()
                            .label(t(language, "themeAiGenerate"))
                            .disabled(!can_send)
                            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                    ),
            )
    }
}

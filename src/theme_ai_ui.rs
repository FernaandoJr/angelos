use gpui_kit::component::{
    Disableable, Sizable, WindowExt,
    button::ButtonVariants,
    input::{Textarea, TextareaState},
    menu::{DropdownMenu, PopupMenuItem},
    notification::Notification,
    spinner::Spinner,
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
    theme_ai::{POLL_INTERVAL, Store, valid_brief},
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
                            Some(proposal.id) != this.loading_theme_request
                                && !this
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
        seed: ThemeFile,
        revising: bool,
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
        let base = Some(seed.base);
        let terminal = seed.terminal.is_some();
        let seed = revising.then_some(seed);
        let editor = cx.new(|cx| {
            let brief = cx.new(|cx| {
                TextareaState::new(window, cx).placeholder(t(language, "themeAiExample"))
            });
            cx.observe(&brief, |_, _, cx| cx.notify()).detach();
            ThemeBrief {
                owner,
                language,
                brief,
                base,
                terminal,
                seed,
                selected: (accounts.len() == 1).then(|| accounts[0].id.clone()),
                accounts,
                loading: None,
                error: None,
            }
        });
        window.open_dialog(cx, move |dialog, window, cx| {
            let waiting = editor.read(cx).loading.is_some();
            dialog
                .keyboard(!waiting)
                .close_button(!waiting)
                .overlay_closable(!waiting)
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
    loading: Option<String>,
    error: Option<String>,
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
        let request = match request {
            Ok(request) => request,
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        if self
            .owner
            .update(cx, |workspace, cx| {
                workspace.loading_theme_request = Some(request.id);
                workspace.theme_inbox.pending.push(request.clone());
                cx.notify();
            })
            .is_err()
        {
            let _ = Store::open().and_then(|store| store.dismiss(request.id));
            return;
        }
        self.loading = Some(account.name.clone());
        self.error = None;
        cx.notify();
        window.refresh();

        crate::diagnostics::event(
            "theme.request.created",
            serde_json::json!({
                "id": request.id, "profile": account.id
            }),
        );
        let workspace = self.owner.clone();
        cx.spawn_in(window, async move |editor, cx| {
            let instruction = request.instruction();
            let manual = instruction.clone();
            let account_id = account.id.clone();
            let id = request.id;
            let outcome = cx
                .background_spawn(async move {
                    let Ok(target) = crate::mcp::capture_target_in(registry(), &account) else {
                        return None;
                    };
                    let result = (|| {
                        let store = Store::open()?;
                        let thread = target.conversation().to_owned();
                        target.check_conversation(Some(&thread))?;
                        let sent = target.send("Angelos", &instruction, None);
                        match store.proposal(id) {
                            Ok(proposal) => Ok(proposal),
                            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                                sent?;
                                Err(std::io::Error::other(
                                    "the agent finished without submitting a theme proposal",
                                ))
                            }
                            Err(error) => Err(error),
                        }
                    })();
                    Some(result.map_err(|error| error.to_string()))
                })
                .await;
            let _ = editor.update_in(cx, |this, window, cx| {
                this.loading = None;
                let _ = workspace.update(cx, |workspace, cx| {
                    workspace.loading_theme_request = None;
                    match outcome {
                        Some(Ok(proposal)) => {
                            window.close_dialog(cx);
                            workspace.open_ai_theme_proposal(
                                proposal.id,
                                proposal.theme,
                                window,
                                cx,
                            );
                        }
                        None => {
                            window.close_dialog(cx);
                            cx.write_to_clipboard(ClipboardItem::new_string(manual));
                            workspace.focus_account_chat(&account_id, window, cx);
                            if request.seed.is_none() {
                                window.close_dialog(cx);
                                workspace.settings_page = None;
                            }
                            window.push_notification(
                                Notification::info(t(this.language, "themeAiCopied")),
                                cx,
                            );
                        }
                        Some(Err(error)) => {
                            workspace.dismiss_theme_request(id, cx);
                            crate::diagnostics::event(
                                "theme.request.failed",
                                serde_json::json!({"id":id,"error":error}),
                            );
                            this.error = Some(error);
                        }
                    }
                    cx.notify();
                });
                window.refresh();
                cx.notify();
            });
        })
        .detach();
    }
}

fn theme_agent_label(account: &Account, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(crate::ui::provider_icon(cx, &account.provider))
        .child(account.name.clone())
}

impl Render for ThemeBrief {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = self.language;
        if let Some(agent) = &self.loading {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .py_8()
                .child(Spinner::new())
                .child(div().text_sm().child(message!(
                    language,
                    "themeAiWaiting",
                    agent = agent.as_str()
                )))
                .into_any_element();
        }
        let selected = self
            .accounts
            .iter()
            .find(|account| Some(&account.id) == self.selected.as_ref());
        let can_send = selected.is_some() && valid_brief(&self.brief.read(cx).value());
        let account_label = selected.map_or_else(
            || t(language, "themeAiAgent"),
            |account| account.name.clone().into(),
        );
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
                            .accessibility_label(account_label.to_owned())
                            .when_some(selected, |button, account| {
                                button.child(theme_agent_label(account, cx))
                            })
                            .when(selected.is_none(), |button| button.label(account_label))
                            .disabled(accounts.is_empty())
                            .dropdown_menu(move |menu, _, _| {
                                accounts.iter().fold(menu, |menu, account| {
                                    let id = account.id.clone();
                                    let owner = agent_owner.clone();
                                    let account = account.clone();
                                    let label = account.name.clone();
                                    menu.item(
                                        PopupMenuItem::element(move |_, cx| {
                                            theme_agent_label(&account, cx)
                                        })
                                        .accessibility_label(label)
                                        .checked(selected_id.as_ref() == Some(&id))
                                        .on_click(
                                            move |_, _, cx| {
                                                let _ = owner.update(cx, |this, cx| {
                                                    this.selected = Some(id.clone());
                                                    cx.notify();
                                                });
                                            },
                                        ),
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
                                    [None, Some(Appearance::Light), Some(Appearance::Dark)]
                                        .into_iter()
                                        .fold(menu, |menu, choice| {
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
                                        })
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
            .when_some(self.error.as_ref(), |panel, detail| {
                panel.child(
                    div()
                        .text_sm()
                        .text_color(rgb(colors(cx).error))
                        .child(message!(
                            language,
                            "themeAiFailed",
                            detail = detail.as_str()
                        )),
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
            .into_any_element()
    }
}

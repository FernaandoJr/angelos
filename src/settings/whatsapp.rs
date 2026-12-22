use gpui_kit::component::{
    Disableable,
    button::{Button, ButtonVariants},
};
use gpui_kit::{prelude::FluentBuilder, *};

use crate::{
    i18n::{Language, translate},
    provider::ProviderId,
    theme::colors,
    whatsapp::{Bridge, Command, Link, Notice, Selection},
    workspace::{AgentState, Tab, Workspace},
};

impl Workspace {
    pub(crate) fn start_whatsapp(&mut self, cx: &mut Context<Self>) {
        match crate::platform::data_dir().and_then(Bridge::start) {
            Ok((bridge, mut updates)) => {
                self.whatsapp = Some(bridge);
                cx.spawn(async move |owner, cx| {
                    loop {
                        let snapshot = updates.borrow_and_update().clone();
                        if owner
                            .update(cx, |this, cx| {
                                this.whatsapp_status = snapshot;
                                cx.notify();
                            })
                            .is_err()
                            || updates.changed().await.is_err()
                        {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(_) => self.whatsapp_status.notice = Some(Notice::Storage),
        }
    }

    fn whatsapp_command(&mut self, command: Command, cx: &mut Context<Self>) {
        if !self
            .whatsapp
            .as_ref()
            .is_some_and(|bridge| bridge.command(command))
        {
            self.whatsapp_status.notice = Some(Notice::Busy);
        }
        cx.notify();
    }

    fn whatsapp_selection(&self) -> Option<Selection> {
        let Some(Tab::ProjectChat { project, chat }) = self.active else {
            return None;
        };
        if !matches!(
            self.project_agents.get(&chat),
            Some(AgentState::Ready { .. })
        ) {
            return None;
        }
        let account = self.project_chat_account(project, chat)?;
        if account.provider != ProviderId::CODEX {
            return None;
        }
        let binding = self
            .project_sessions
            .as_ref()?
            .projects
            .get(&project)?
            .chats()
            .get(&chat)?;
        Some(Selection {
            project,
            chat,
            account: account.id.clone(),
            worktree: binding.worktree?,
            thread: binding.thread.clone()?,
        })
    }

    pub(super) fn whatsapp_settings(&self, cx: &Context<Self>) -> AnyElement {
        let language = Language::resolve(self.layout.language);
        let text = |key| translate(language, key, None);
        let status = &self.whatsapp_status;
        let selection = self.whatsapp_selection();
        let phase = match &status.link {
            Some(Link::Connecting) => "whatsappConnecting",
            Some(Link::Qr(..)) => "whatsappScan",
            Some(Link::Ready(..)) if status.running => "whatsappWorking",
            Some(Link::Ready(..)) => "whatsappConnected",
            Some(Link::LoggedOut | Link::PairRequired) => "whatsappPairRequired",
            Some(Link::Failed) => "whatsappConnectFailed",
            None if status.linked => "whatsappPaused",
            None => "whatsappOff",
        };
        let can_pair = !status.changing
            && !matches!(
                status.link,
                Some(Link::Connecting | Link::Qr(..) | Link::Ready(..))
            );
        let resume =
            !status.changing && status.linked && matches!(status.link, None | Some(Link::Failed));
        let binding_label = status.bound.as_ref().map_or_else(
            || text("whatsappUnbound"),
            |binding| {
                let project = self
                    .projects
                    .iter()
                    .find(|project| project.id == binding.project);
                let account = self.agent(&binding.account);
                match (project, account, status.branch.as_deref()) {
                    (Some(project), Some(account), Some(branch)) => {
                        format!("{} · {} · {}", project.name, account.name, branch)
                    }
                    _ => text("whatsappDestinationFailed"),
                }
            },
        );
        let muted = rgb(colors(cx).muted);
        let error_color = rgb(colors(cx).error);
        let mut page = super::section(text("whatsappTitle"))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(text(phase)))
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(text("whatsappCommandHelp")),
            )
            .when_some(status.notice, |page, notice| {
                let key = match notice {
                    Notice::Storage => "whatsappStorageFailed",
                    Notice::Busy => "whatsappBusy",
                    Notice::Destination => "whatsappDestinationFailed",
                    Notice::Delivery => "whatsappDeliveryFailed",
                    Notice::UnlinkOnPhone => "whatsappUnlinkOnPhone",
                };
                page.child(div().text_sm().text_color(error_color).child(text(key)))
            });
        if can_pair && !resume {
            page = page
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text("whatsappDisclosureTitle")),
                )
                .child(div().text_sm().child(text("whatsappDisclosureRisk")))
                .child(div().text_sm().child(text("whatsappDisclosureData")))
                .child(
                    Button::new("whatsappPair")
                        .primary()
                        .label(text("whatsappConsent"))
                        .disabled(self.whatsapp.is_none())
                        .on_click(
                            cx.listener(|this, _, _, cx| this.whatsapp_command(Command::Pair, cx)),
                        ),
                );
        }
        if let Some(Link::Qr(image, expiry)) = &status.link
            && *expiry > std::time::Instant::now()
        {
            page = page.child(img(image.clone()).size(px(240.)));
        }

        page.child(
            div()
                .flex()
                .gap_2()
                .flex_wrap()
                .when(resume, |row| {
                    row.child(
                        Button::new("whatsappResume")
                            .label(text("whatsappResume"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.whatsapp_command(Command::Resume, cx)
                            })),
                    )
                })
                .when(status.enabled, |row| {
                    row.child(
                        Button::new("whatsappPause")
                            .label(text("whatsappPause"))
                            .disabled(status.changing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.whatsapp_command(Command::Pause, cx)
                            })),
                    )
                })
                .when(
                    status.enabled
                        || status.linked
                        || matches!(status.notice, Some(Notice::Storage)),
                    |row| {
                        row.child(
                            Button::new("whatsappUnlink")
                                .label(text("whatsappUnlink"))
                                .disabled(status.changing)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.whatsapp_command(Command::Unlink, cx)
                                })),
                        )
                    },
                ),
        )
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text("whatsappDestination")),
        )
        .child(div().text_sm().text_color(muted).child(binding_label))
        .child(
            div()
                .flex()
                .gap_2()
                .flex_wrap()
                .child(
                    Button::new("whatsappBind")
                        .label(text("whatsappBind"))
                        .disabled(
                            status.changing
                                || selection.is_none()
                                || selection.as_ref() == status.bound.as_ref(),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(selection) = this.whatsapp_selection() {
                                this.whatsapp_command(Command::Bind(selection), cx);
                            }
                        })),
                )
                .when(status.bound.is_some(), |row| {
                    row.child(
                        Button::new("whatsappUnbind")
                            .label(text("whatsappUnbind"))
                            .disabled(status.changing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.whatsapp_command(Command::Unbind, cx)
                            })),
                    )
                }),
        )
        .into_any_element()
    }
}

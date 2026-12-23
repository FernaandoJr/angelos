use gpui_kit::{AppContext, Context, PromptLevel, Window};
use serde_json::json;

use crate::{
    diagnostics,
    settings::SettingsPage,
    updates::{self, UpdateCheck, UpdateCheckSource},
};

use super::{AgentState, Workspace};

enum InstallHandoff {
    Ready(std::process::ChildStdin),
    Retry(updates::install::StagedUpdate, std::io::Error),
}

impl Workspace {
    pub(super) fn installing_update(&self) -> bool {
        matches!(self.update_transfer, updates::Transfer::Installing)
    }

    pub(crate) fn check_updates(
        &mut self,
        source: UpdateCheckSource,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if crate::preview::data().is_some()
            || matches!(self.update_check, UpdateCheck::Checking)
            || !matches!(self.update_transfer, updates::Transfer::Idle)
        {
            return;
        }
        self.update_check = UpdateCheck::Checking;
        diagnostics::event(
            "workspace.updates.check",
            json!({"startup": source == UpdateCheckSource::Startup}),
        );
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (result, target) = cx
                .background_spawn(async {
                    (updates::check(), updates::install::Target::detect().ok())
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                use gpui_kit::component::{WindowExt, notification::Notification};

                let language = crate::i18n::Language::resolve(this.layout.language);
                this.update_target = target;
                this.update_check = match result {
                    Ok(Some(release)) => {
                        diagnostics::event(
                            "workspace.updates.available",
                            json!({"version": release.tag_name}),
                        );
                        if source != UpdateCheckSource::Settings {
                            let workspace = cx.weak_entity();
                            let can_download =
                                target.is_some_and(|target| release.package(target).is_some());
                            window.push_notification(
                                Notification::info(crate::i18n::message!(
                                    language,
                                    "versionAvailable",
                                    version = release.tag_name.as_str()
                                ))
                                .title(crate::i18n::message!(language, "angelosUpdate"))
                                .action(move |_, _, cx| {
                                    let language = workspace
                                        .upgrade()
                                        .map(|entity| {
                                            crate::i18n::Language::resolve(
                                                entity.read(cx).layout.language,
                                            )
                                        })
                                        .unwrap_or(language);
                                    let workspace = workspace.clone();
                                    crate::ui::action_button("view-available-update")
                                        .label(crate::i18n::translate(
                                            language,
                                            if can_download {
                                                "updateDownload"
                                            } else {
                                                "viewUpdate"
                                            },
                                            None,
                                        ))
                                        .on_click(cx.listener(move |toast, _, window, cx| {
                                            let _ = workspace.update(cx, |this, cx| {
                                                this.show_settings_page(
                                                    SettingsPage::Updates,
                                                    window,
                                                    cx,
                                                );
                                                if can_download {
                                                    this.download_update(window, cx);
                                                }
                                            });
                                            toast.dismiss(window, cx);
                                        }))
                                }),
                                cx,
                            );
                        }
                        UpdateCheck::Available(release)
                    }
                    Ok(None) => {
                        diagnostics::event("workspace.updates.current", json!({}));
                        if source == UpdateCheckSource::ProfileMenu {
                            window.push_notification(
                                Notification::success(crate::i18n::message!(language, "upToDate")),
                                cx,
                            );
                        }
                        UpdateCheck::Current
                    }
                    Err(error) => {
                        diagnostics::event("workspace.updates.failed", json!({"reason": error}));
                        if source == UpdateCheckSource::ProfileMenu {
                            window.push_notification(
                                Notification::warning(crate::i18n::translate(
                                    language, error, None,
                                ))
                                .title(crate::i18n::message!(language, "updateCheckFailed")),
                                cx,
                            );
                        }
                        UpdateCheck::Failed(error)
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn download_update(&mut self, window: &Window, cx: &mut Context<Self>) {
        use std::sync::{Arc, atomic::Ordering};

        if !matches!(self.update_transfer, updates::Transfer::Idle) {
            return;
        }
        let (UpdateCheck::Available(release), Some(target)) =
            (&self.update_check, self.update_target)
        else {
            return;
        };
        let Some(asset) = release.package(target) else {
            return;
        };
        let tag = release.tag_name.clone();
        let progress = Arc::new(updates::install::Progress::new(asset.size()));
        self.update_feedback = None;
        self.update_transfer = updates::Transfer::Downloading(progress.clone());
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                if !this
                    .update_in(cx, |this, _, cx| {
                        let active =
                            matches!(this.update_transfer, updates::Transfer::Downloading(_));
                        if active {
                            cx.notify();
                        }
                        active
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();

        cx.spawn_in(window, async move |this, cx| {
            let worker = progress.clone();
            let result = cx
                .background_spawn(async move {
                    updates::install::download(&tag, asset, target, &worker)
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.update_transfer = updates::Transfer::Idle;
                if !progress.cancelled.load(Ordering::Relaxed) {
                    match result {
                        Ok(staged) => this.update_transfer = updates::Transfer::Ready(staged),
                        Err(error) => {
                            diagnostics::event(
                                "workspace.updates.download.failed",
                                json!({"error": error.to_string()}),
                            );
                            this.update_feedback = Some("updateDownloadFailed");
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.update_transfer, updates::Transfer::Ready(_)) {
            return;
        }
        let hosted = self.hosted_update_sessions(cx);
        let local_shell = self.terminals.iter().any(|(id, _, view)| {
            view.as_ref()
                .is_ok_and(|view| view.read(cx).terminal().exit_report().is_none())
                && !hosted.iter().any(|(_, hosted_id)| hosted_id == id)
        });
        let local_split = self.split_terminals.iter().any(|split| {
            split.hosted.is_none() && split.view.read(cx).terminal().exit_report().is_none()
        });
        let local_agent = self.project_agents.values().any(|state| match state {
            AgentState::Starting { .. } => true,
            AgentState::Ready { terminal, live, .. } => {
                !live.is_hosted() && terminal.read(cx).terminal().exit_report().is_none()
            }
            AgentState::Failed(_) => false,
        });
        if local_agent || local_shell || local_split {
            let language = crate::i18n::Language::resolve(self.layout.language);
            let warning = crate::i18n::message!(language, "updateLocalSessions");
            let install = crate::i18n::message!(language, "updateStopAndInstall");
            let postpone = crate::i18n::message!(language, "updatePostpone");
            let answer = window.prompt(
                PromptLevel::Warning,
                &warning,
                None,
                &[install.as_str(), postpone.as_str()],
                cx,
            );
            cx.spawn_in(window, async move |this, cx| {
                if answer.await == Ok(0) {
                    let _ = this.update_in(cx, |this, window, cx| this.begin_update(window, cx));
                }
            })
            .detach();
        } else {
            self.begin_update(window, cx);
        }
    }

    fn begin_update(&mut self, window: &Window, cx: &mut Context<Self>) {
        use std::io::Write;

        let updates::Transfer::Ready(_) = self.update_transfer else {
            return;
        };
        let updates::Transfer::Ready(staged) =
            std::mem::replace(&mut self.update_transfer, updates::Transfer::Installing)
        else {
            unreachable!()
        };
        let args = self.update_restart_args.clone();
        self.update_feedback = None;
        let hosted = self.hosted_update_sessions(cx);
        let agents = self
            .project_sessions
            .iter()
            .flat_map(|state| {
                state.projects.iter().flat_map(|(project, session)| {
                    session
                        .chats()
                        .iter()
                        .filter(|(_, binding)| binding.enabled && binding.host_instance.is_some())
                        .map(|(chat, binding)| {
                            crate::terminal_host::OpenAgent::for_chat(
                                *project,
                                *chat,
                                binding,
                                self.layout.agent_permission_mode,
                            )
                        })
                })
            })
            .collect::<Vec<_>>();
        self.stage_navigation_save(false);
        let writes = self.navigation_writes();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let gate = writes
                        .flush()
                        .and_then(|()| crate::terminal_host::verify_sessions(&hosted))
                        .and_then(|()| {
                            agents.into_iter().try_for_each(|agent| {
                                crate::terminal_host::PreparedAgent::open(agent).map(drop)
                            })
                        })
                        .and_then(|()| staged.start(args));
                    match gate {
                        Ok(gate) => {
                            staged.handoff();
                            InstallHandoff::Ready(gate)
                        }
                        Err(error) => InstallHandoff::Retry(staged, error),
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                let result = match result {
                    InstallHandoff::Ready(mut gate) => gate.write_all(&[1]).map(|()| {
                        this.update_exit_gate = Some(gate);
                    }),
                    InstallHandoff::Retry(staged, error) => {
                        this.update_transfer = updates::Transfer::Ready(staged);
                        Err(error)
                    }
                };
                match result {
                    Ok(()) => cx.quit(),
                    Err(error) => {
                        diagnostics::event(
                            "workspace.updates.handoff.failed",
                            json!({"error": error.to_string()}),
                        );
                        if matches!(this.update_transfer, updates::Transfer::Installing) {
                            this.update_transfer = updates::Transfer::Idle;
                        }
                        this.update_feedback = Some("updateInstallFailed");
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn hosted_update_sessions(&self, cx: &Context<Self>) -> Vec<(Option<uuid::Uuid>, uuid::Uuid)> {
        let running = |id| {
            self.terminals.iter().any(|(terminal, _, view)| {
                *terminal == id
                    && view
                        .as_ref()
                        .is_ok_and(|view| view.read(cx).terminal().exit_report().is_none())
            })
        };
        self.terminal_checkout_guards
            .iter()
            .filter(|(id, _)| running(**id))
            .map(|(id, checkout)| (Some(checkout.project), *id))
            .chain(self.project_sessions.iter().flat_map(|sessions| {
                sessions
                    .standalone
                    .iter()
                    .filter(|record| running(record.id))
                    .map(|record| (None, record.id))
            }))
            .chain(self.split_terminals.iter().filter_map(|split| {
                split
                    .hosted
                    .filter(|_| split.view.read(cx).terminal().exit_report().is_none())
            }))
            .collect()
    }

    pub(crate) fn show_update_result(
        &mut self,
        success: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::{WindowExt, notification::Notification};
        let language = crate::i18n::Language::resolve(self.layout.language);
        let message = crate::i18n::translate(
            language,
            if success {
                "updateInstalled"
            } else {
                "updateInstallFailed"
            },
            None,
        );
        let toast = if success {
            Notification::success(message)
        } else {
            Notification::warning(message)
        };
        window.push_notification(toast, cx);
    }
}

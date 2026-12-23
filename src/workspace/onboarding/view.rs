use crate::{
    i18n::{Language, message, translate},
    onboarding::{Entrance, Step, ease_out},
    theme::{Appearance, colors, ui_rem},
    ui::action_button,
};
use gpui_icons::LucideIcon;
use gpui_kit::{
    component::{
        Disableable, Icon, Selectable,
        button::{Button, ButtonVariants},
    },
    prelude::FluentBuilder,
    *,
};

use super::{Onboarding, SettingsPage, Uuid, Workspace};

const APPEARANCE_CHOICES: [Appearance; 3] =
    [Appearance::System, Appearance::Light, Appearance::Dark];
const ACTION_HEIGHT: f32 = 40.;

impl Workspace {
    pub(crate) fn onboarding_handoff(&mut self, window: &Window) -> Option<AnyElement> {
        let elapsed = self.onboarding_handoff?.elapsed().as_secs_f32();
        if elapsed >= 0.24 || !window.is_window_active() {
            self.onboarding_handoff = None;
            return None;
        }
        window.request_animation_frame();
        Some(
            div()
                .absolute()
                .inset_0()
                .bg(rgb(0x10151b).opacity(0.32 * (1. - ease_out(elapsed, 0., 0.24))))
                .into_any_element(),
        )
    }

    pub(crate) fn onboarding_surface(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let flow = self.onboarding.as_ref()?;
        let language = Language::resolve(self.layout.language);
        let elapsed = flow
            .started
            .filter(|_| self.onboarding_motion_enabled() && window.is_window_active())
            .map_or(std::time::Duration::MAX, |start| start.elapsed());
        let welcome = flow.step == Step::Welcome;
        let motion = Entrance::at(elapsed);
        let step_opacity = if welcome {
            1.
        } else {
            0.76 + 0.24 * ease_out(elapsed.as_secs_f32(), 0., 0.2)
        };
        if (welcome && motion.moving) || (!welcome && step_opacity < 1.) {
            window.request_animation_frame();
        }
        let content = match flow.step {
            Step::Welcome => self.onboarding_welcome(motion, language, cx),
            Step::Appearance => self.onboarding_appearance(flow, window, language, cx),
            Step::Workspace => self.onboarding_workspace(flow, language, cx),
            Step::Agent { project } => self.onboarding_agent(flow, project, language, cx),
            Step::Completed | Step::Skipped => return None,
        };
        let (back, skip) = (
            message!(language, "navigationBack"),
            translate(
                language,
                if flow.replay {
                    "onboardingClose"
                } else {
                    "onboardingSkip"
                },
                None,
            ),
        );
        let palette = colors(cx);
        let decorated = welcome
            && self
                .onboarding_system_preferences
                .is_some_and(|p| !p.high_contrast);
        let title = match flow.step {
            Step::Welcome => "onboardingWelcome",
            Step::Appearance => "onboardingAppearance",
            Step::Workspace => "onboardingWorkspace",
            Step::Agent { .. } => "onboardingAgent",
            Step::Completed | Step::Skipped => return None,
        };
        Some(
            div()
                .id("onboarding")
                .accessibility_id("onboarding")
                .role(Role::Group)
                .aria_label(translate(language, title, None))
                .key_context("Onboarding")
                .track_focus(&flow.focus)
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    let focus = this
                        .onboarding
                        .as_ref()
                        .is_some_and(|flow| flow.focus.is_focused(window));
                    match (event.keystroke.key.as_str(), flow_step(this), focus) {
                        ("escape", _, _) => this.onboarding_back(window, cx),
                        ("enter", Some(Step::Welcome), true) => {
                            this.advance_onboarding(Step::Appearance, window, cx)
                        }
                        ("enter", Some(Step::Appearance), true) => {
                            this.apply_onboarding_appearance(window, cx)
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .bg(rgb(palette.canvas))
                .when(decorated, |stage| {
                    stage.child(welcome_light(
                        motion,
                        crate::theme::appearance(cx) == Appearance::Light,
                    ))
                })
                .child(
                    div()
                        .id("onboarding-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .child(
                            div()
                                .min_h_full()
                                .w_full()
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .px_5()
                                .py_8()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .gap_5()
                                        .w_full()
                                        .max_w(ui_rem(590.))
                                        .opacity(step_opacity)
                                        .child(content)
                                        .children(self.error.as_ref().map(|error| {
                                            div()
                                                .max_w_full()
                                                .text_center()
                                                .text_sm()
                                                .text_color(rgb(palette.error))
                                                .child(Text::new(
                                                    "onboarding-error".into(),
                                                    error.localized(language).into(),
                                                ))
                                        }))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .justify_center()
                                                .gap_2()
                                                .when(!welcome, |row| {
                                                    row.child(
                                                        action_button("onboarding-back")
                                                            .ghost()
                                                            .label(back)
                                                            .on_click(cx.listener(
                                                                |this, _, window, cx| {
                                                                    this.onboarding_back(window, cx)
                                                                },
                                                            )),
                                                    )
                                                })
                                                .child(
                                                    action_button("onboarding-skip")
                                                        .ghost()
                                                        .label(skip)
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.finish_onboarding(
                                                                    Step::Skipped,
                                                                    window,
                                                                    cx,
                                                                )
                                                            },
                                                        )),
                                                ),
                                        ),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    fn onboarding_welcome(&self, motion: Entrance, lang: Language, cx: &Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_6()
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(ui_rem(100.))
                    .child(
                        div()
                            .absolute()
                            .size(ui_rem(40. + motion.aperture * 60.))
                            .rounded_full()
                            .border_1()
                            .border_color(
                                rgb(colors(cx).primary).opacity(0.22 * (1. - motion.aperture)),
                            ),
                    )
                    .child(div().opacity(0.35 + motion.mark * 0.65).child(
                        crate::app_icon::preview(
                            crate::app_icon::selected(self.layout.app_icon),
                            ui_rem(84.),
                        ),
                    )),
            )
            .child(
                div()
                    .w_full()
                    .relative()
                    .top(ui_rem((1. - motion.copy) * 7.))
                    .opacity(0.80 + motion.copy * 0.20)
                    .child(onboarding_heading(
                        "onboardingWelcome",
                        "onboardingWelcomeDetail",
                        lang,
                        cx,
                    )),
            )
            .child(
                primary(
                    "onboarding-start",
                    "onboardingGetStarted",
                    LucideIcon::ArrowRight,
                    lang,
                )
                .opacity(0.85 + motion.action * 0.15)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.advance_onboarding(Step::Appearance, window, cx)
                })),
            )
    }

    fn onboarding_appearance(
        &self,
        flow: &Onboarding,
        window: &Window,
        lang: Language,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_6()
            .child(onboarding_heading(
                "onboardingAppearance",
                "onboardingAppearanceDetail",
                lang,
                cx,
            ))
            .child(appearance_sample(
                lang,
                crate::theme::resolved_terminal_palette(
                    !self.layout.terminal_independent_palette,
                    cx,
                ),
                cx,
            ))
            .child(div().flex().flex_wrap().justify_center().gap_2().children(
                APPEARANCE_CHOICES.map(|appearance| {
                    let base = appearance.resolve(window.appearance());
                    let resolved = self.layout.custom_themes.resolve(base, window.appearance());
                    crate::settings::theme_card(
                        format!("onboarding-theme-{}", appearance.label()),
                        translate(lang, appearance.label(), None),
                        crate::settings::theme_thumbnail(&resolved.colors),
                        flow.appearance == appearance,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(flow) = &mut this.onboarding {
                            flow.appearance = appearance;
                            this.refresh_theme(window, cx);
                            cx.notify();
                        }
                    }))
                }),
            ))
            .child(
                primary(
                    "onboarding-appearance-next",
                    if flow.replay {
                        "onboardingDone"
                    } else {
                        "onboardingContinue"
                    },
                    LucideIcon::ArrowRight,
                    lang,
                )
                .on_click(
                    cx.listener(|this, _, window, cx| this.apply_onboarding_appearance(window, cx)),
                ),
            )
    }

    fn onboarding_workspace(&self, flow: &Onboarding, lang: Language, cx: &Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_6()
            .child(stage_icon(LucideIcon::FolderOpen, cx))
            .child(onboarding_heading(
                "onboardingWorkspace",
                "onboardingWorkspaceDetail",
                lang,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap_2()
                    .child(
                        primary(
                            "onboarding-folder",
                            "onboardingOpenFolder",
                            LucideIcon::FolderOpen,
                            lang,
                        )
                        .loading(flow.folder_request.is_some())
                        .disabled(flow.folder_request.is_some())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.pick_onboarding_folder(window, cx)
                        })),
                    )
                    .child(
                        action_button("onboarding-terminal")
                            .outline()
                            .label(message!(lang, "onboardingOpenTerminal"))
                            .disabled(flow.folder_request.is_some())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.finish_onboarding(Step::Completed, window, cx);
                                this.terminal_tab(window, cx);
                            })),
                    ),
            )
    }

    fn onboarding_agent(
        &self,
        flow: &Onboarding,
        project: Uuid,
        lang: Language,
        cx: &Context<Self>,
    ) -> Div {
        let account = flow.account.as_ref().and_then(|id| self.agent(id));
        let detail = self
            .projects
            .iter()
            .find(|item| item.id == project)
            .map(|item| item.name.as_str());
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_5()
            .child(stage_icon(LucideIcon::Bot, cx))
            .child(onboarding_heading(
                "onboardingAgent",
                "onboardingAgentDetail",
                lang,
                cx,
            ))
            .children(detail.map(|name| {
                div()
                    .max_w_full()
                    .truncate()
                    .text_sm()
                    .child(name.to_owned())
            }))
            .when(self.accounts.is_empty(), |panel| {
                panel.child(div().flex().flex_wrap().justify_center().gap_2().children(
                    crate::provider::registry().adapters().map(|adapter| {
                        let id = adapter.id();
                        let name = adapter.metadata().name;
                        action_button(format!("onboarding-provider-{id}"))
                            .outline()
                            .accessibility_label(name)
                            .child(crate::ui::provider_mark(
                                cx,
                                Some(&id),
                                ui_rem(16.),
                                LucideIcon::Bot,
                            ))
                            .child(name)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let detected = this.provider_cli_detected(&id);
                                this.show_settings_page(SettingsPage::Providers, window, cx);
                                if detected {
                                    this.begin_account(id.clone(), window, cx);
                                }
                            }))
                    }),
                ))
            })
            .when(!self.accounts.is_empty(), |panel| {
                panel.child(div().flex().flex_wrap().justify_center().gap_2().children(
                    self.accounts.iter().map(|account| {
                        let id = account.id.clone();
                        action_button(format!("onboarding-account-{id}"))
                            .outline()
                            .label(account.name.clone())
                            .selected(flow.account.as_ref() == Some(&id))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.check_onboarding_agent(id.clone(), window, cx)
                            }))
                    }),
                ))
            })
            .children(account.map(|account| {
                let id = &account.id;
                let health = self.profile_checks.get(id);
                let status = match health {
                    Some(None) => message!(lang, "onboardingCheckingAgent"),
                    Some(Some(Ok(health))) => health.localized(lang),
                    Some(Some(Err(error))) => error.localized(lang),
                    None => String::new(),
                };
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_center()
                            .text_color(rgb(colors(cx).muted))
                            .child(status),
                    )
                    .when(
                        self.onboarding_agent_ready(id) && self.project_sessions.is_some(),
                        |row| {
                            let id = id.clone();
                            row.child(
                                primary(
                                    "onboarding-chat",
                                    "onboardingStartChat",
                                    LucideIcon::ArrowRight,
                                    lang,
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.start_onboarding_chat(project, id.clone(), window, cx)
                                    },
                                )),
                            )
                        },
                    )
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap_2()
                    .child(
                        action_button("onboarding-providers")
                            .outline()
                            .h(ui_rem(ACTION_HEIGHT))
                            .px_4()
                            .label(message!(lang, "onboardingConnectAgent"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let current = this
                                    .onboarding
                                    .as_ref()
                                    .and_then(|flow| flow.account.clone());
                                this.show_settings_page(SettingsPage::Providers, window, cx);
                                this.set_expanded_provider_account(current, window, cx);
                            })),
                    )
                    .child(
                        primary(
                            "onboarding-open-workspace",
                            "onboardingOpenWorkspace",
                            LucideIcon::ArrowRight,
                            lang,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.finish_onboarding(Step::Completed, window, cx)
                        })),
                    ),
            )
    }
}

fn flow_step(workspace: &Workspace) -> Option<Step> {
    workspace.onboarding.as_ref().map(|flow| flow.step)
}

fn primary(id: &'static str, key: &'static str, icon: LucideIcon, lang: Language) -> Button {
    action_button(id)
        .accessibility_id(id)
        .primary()
        .h(ui_rem(ACTION_HEIGHT))
        .px_4()
        .label(translate(lang, key, None))
        .icon(Icon::default().path(icon.asset_path()))
}

fn stage_icon(icon: LucideIcon, cx: &App) -> Div {
    div()
        .size(ui_rem(58.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_xl()
        .border_1()
        .border_color(rgb(colors(cx).border))
        .bg(rgb(colors(cx).surface))
        .text_color(rgb(colors(cx).primary))
        .child(Icon::default().path(icon.asset_path()).size(ui_rem(27.)))
}

fn onboarding_heading(title: &'static str, detail: &'static str, lang: Language, cx: &App) -> Div {
    let heading: SharedString = translate(lang, title, None).into();
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .text_center()
        .child(
            div()
                .id(title)
                .role(Role::Heading)
                .aria_label(heading.clone())
                .text_size(ui_rem(36.))
                .line_height(ui_rem(41.))
                .font_weight(FontWeight::BOLD)
                .child(heading),
        )
        .child(
            div()
                .max_w(ui_rem(405.))
                .text_size(ui_rem(14.))
                .line_height(ui_rem(21.))
                .text_color(rgb(colors(cx).muted))
                .child(Text::new(
                    detail.into(),
                    translate(lang, detail, None).into(),
                )),
        )
}

fn appearance_sample(lang: Language, terminal: gpui_terminal::TerminalPalette, cx: &App) -> Div {
    let palette = colors(cx);
    div()
        .w_full()
        .max_w(ui_rem(410.))
        .flex()
        .flex_col()
        .rounded_xl()
        .overflow_hidden()
        .border_1()
        .border_color(rgb(palette.border))
        .shadow(crate::theme::Shadow::Sm.layers(cx))
        .child(
            div()
                .h(ui_rem(32.))
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .bg(rgb(palette.chrome))
                .child(
                    Icon::default()
                        .path(LucideIcon::Terminal.asset_path())
                        .size(ui_rem(13.)),
                )
                .child(
                    div()
                        .text_xs()
                        .child(message!(lang, "onboardingTerminalPreview")),
                ),
        )
        .child(
            div()
                .flex()
                .h(ui_rem(87.))
                .child(
                    div()
                        .w(ui_rem(76.))
                        .bg(rgb(palette.surface))
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .w_full()
                                .h_2()
                                .rounded_full()
                                .bg(rgb(palette.primary).opacity(0.6)),
                        )
                        .child(div().w_8().h_2().rounded_full().bg(rgb(palette.border))),
                )
                .child(
                    div()
                        .flex_1()
                        .bg(rgb(terminal.background))
                        .px_4()
                        .py_3()
                        .font_family("monospace")
                        .text_sm()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_color(rgb(terminal.foreground))
                                .child("~/workspace"),
                        )
                        .child(div().text_color(rgb(terminal.ansi[2])).child("❯ ")),
                ),
        )
}

fn welcome_light(motion: Entrance, light_theme: bool) -> Div {
    let strength = if light_theme { 0.58 } else { 1. };
    let ink: Hsla = rgb(0x0b2831).into();
    let teal: Hsla = rgb(0x409f9c).into();
    let violet: Hsla = rgb(0x555396).into();
    let pearl: Hsla = rgb(0xb9dfce).into();
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .child(div().absolute().inset_0().bg(linear_gradient(
            154.,
            linear_color_stop(ink.opacity(0.25 * strength), 0.),
            linear_color_stop(violet.opacity(0.14 * strength), 1.),
        )))
        .child(
            div()
                .absolute()
                .top(relative(0.26 + motion.light * 0.065))
                .left(relative(0.38 - motion.aperture * 0.23))
                .w(relative(0.24 + motion.aperture * 0.35))
                .h(relative(0.18 + motion.aperture * 0.13))
                .rounded_full()
                .shadow(vec![
                    BoxShadow::new(
                        px(-60.),
                        px(35.),
                        teal.opacity(strength * (0.22 + 0.16 * (1. - motion.aperture))),
                    )
                    .blur_radius(px(120.))
                    .spread_radius(px(14. + motion.aperture * 30.)),
                    BoxShadow::new(px(237.), px(85.), violet.opacity(0.24 * strength))
                        .blur_radius(px(148.)),
                    BoxShadow::new(
                        px(78.),
                        px(-100.),
                        pearl.opacity(0.15 * motion.light * strength),
                    )
                    .blur_radius(px(119.)),
                ]),
        )
}

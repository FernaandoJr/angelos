use std::time::Instant;

use crate::{
    onboarding::{Progress, Step},
    theme::Appearance,
};
use gpui_kit::{AppContext, Context, FocusHandle, Window};

use super::{AccountId, SettingsPage, UiError, Uuid, Workspace};

mod view;

pub(super) struct Onboarding {
    step: Step,
    replay: bool,
    appearance: Appearance,
    focus: FocusHandle,
    started: Option<Instant>,
    folder_request: Option<Uuid>,
    account: Option<AccountId>,
}

impl Workspace {
    pub(super) fn start_onboarding(
        &mut self,
        step: Step,
        resumed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Step::Agent { project } = step
            && let Some(project) = self
                .projects
                .iter()
                .find(|item| item.id == project)
                .cloned()
        {
            self.select_project(project, window, cx);
        }
        self.open_onboarding(step, false, !resumed, window, cx);
        self.save_onboarding_step(step, cx);
    }

    pub(crate) fn replay_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.onboarding.is_some() {
            self.return_to_onboarding(window, cx);
            return;
        }
        self.open_onboarding(Step::Welcome, true, true, window, cx);
    }

    fn open_onboarding(
        &mut self,
        step: Step,
        replay: bool,
        animate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let flow = Onboarding {
            step,
            replay,
            appearance: self.layout.appearance,
            focus: cx.focus_handle(),
            started: animate.then(Instant::now),
            folder_request: None,
            account: None,
        };
        self.settings_page = None;
        flow.focus.focus(window, cx);
        self.onboarding = Some(flow);
        self.prepare_onboarding_preferences(window, cx);
        cx.notify();
    }

    fn prepare_onboarding_preferences(&mut self, window: &Window, cx: &mut Context<Self>) {
        #[cfg(not(target_os = "linux"))]
        {
            self.onboarding_system_preferences = Some(crate::onboarding::system_preferences());
            self.refresh_theme(window, cx);
        }
        #[cfg(target_os = "linux")]
        {
            // The first usable frame is static while the desktop preference is read.
            cx.spawn_in(window, async |this, cx| {
                let preferences = cx
                    .background_spawn(async { crate::onboarding::system_preferences() })
                    .await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.onboarding_system_preferences.is_none()
                        && let Some(flow) = &mut this.onboarding
                        && flow
                            .started
                            .is_some_and(|started| started.elapsed().as_millis() > 150)
                    {
                        flow.started = None;
                    }
                    this.onboarding_system_preferences = Some(preferences);
                    this.refresh_theme(window, cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub(super) fn suspend_onboarding(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(flow) = &mut self.onboarding {
            flow.started = None;
            cx.notify();
        }
        if self.settings_page.is_some() && self.onboarding_open() {
            self.refresh_theme(window, cx);
        }
    }

    pub(crate) fn onboarding_open(&self) -> bool {
        self.onboarding.is_some()
    }

    pub(crate) fn return_to_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(flow) = &mut self.onboarding {
            self.settings_page = None;
            flow.started = None;
            flow.focus.focus(window, cx);
            self.refresh_theme(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn displayed_appearance(&self) -> Appearance {
        self.onboarding
            .as_ref()
            .filter(|flow| flow.step == Step::Appearance && self.settings_page.is_none())
            .map_or(self.layout.appearance, |flow| flow.appearance)
    }

    fn save_onboarding_step(&mut self, step: Step, cx: &mut Context<Self>) {
        self.layout.onboarding = Some(Progress::new(step));
        self.persist(cx);
    }

    fn advance_onboarding(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = &mut self.onboarding else {
            return;
        };
        flow.step = step;
        flow.folder_request = None;
        flow.started = Some(Instant::now());
        flow.focus = cx.focus_handle();
        flow.focus.focus(window, cx);
        if !flow.replay {
            self.save_onboarding_step(step, cx);
        }
        self.refresh_theme(window, cx);
        cx.notify();
    }

    fn apply_onboarding_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = &self.onboarding else { return };
        if flow.replay {
            self.finish_onboarding(Step::Completed, window, cx);
        } else {
            self.layout.appearance = flow.appearance;
            self.advance_onboarding(Step::Workspace, window, cx);
        }
    }

    fn finish_onboarding(&mut self, outcome: Step, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = self.onboarding.take() else {
            return;
        };
        self.refresh_theme(window, cx);
        if flow.replay {
            self.show_settings_page(SettingsPage::General, window, cx);
        } else {
            self.save_onboarding_step(outcome, cx);
            if outcome == Step::Completed && self.onboarding_motion_enabled() {
                self.onboarding_handoff = Some(Instant::now());
            }
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn complete_onboarding_for_activation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.onboarding.as_ref().is_some_and(|flow| flow.replay) {
            self.onboarding = None;
            self.refresh_theme(window, cx);
        } else if self.onboarding_open() {
            self.finish_onboarding(Step::Completed, window, cx);
        }
    }

    fn onboarding_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let step = match self.onboarding.as_ref().map(|flow| flow.step) {
            Some(Step::Appearance) => Step::Welcome,
            Some(Step::Workspace) => Step::Appearance,
            Some(Step::Agent { .. }) => Step::Workspace,
            Some(Step::Welcome) => {
                self.finish_onboarding(Step::Skipped, window, cx);
                return;
            }
            _ => return,
        };
        self.advance_onboarding(step, window, cx);
        if let Some(flow) = &mut self.onboarding
            && step == Step::Welcome
        {
            flow.started = None;
        }
    }

    fn pick_onboarding_folder(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(flow) = &mut self.onboarding else {
            return;
        };
        if flow.folder_request.is_some() {
            return;
        }
        let request = Uuid::new_v4();
        flow.folder_request = Some(request);
        self.error = None;
        let picker = self.pick_project_folder("selectProjectFolder", cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let choice = picker.await;
            if !this
                .update_in(cx, |this, _, _| {
                    this.onboarding
                        .as_ref()
                        .is_some_and(|flow| flow.folder_request == Some(request))
                })
                .unwrap_or(false)
            {
                return;
            }
            let result = match choice {
                Ok(Some(path)) => cx
                    .background_spawn(async move { Self::register_project_path(&path, false) })
                    .await
                    .map(Some)
                    .map_err(UiError::from),
                Ok(None) => Ok(None),
                Err(error) => Err(error),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(flow) = &mut this.onboarding else {
                    return;
                };
                if flow.folder_request != Some(request) {
                    return;
                }
                flow.folder_request = None;
                if this.settings_page.is_some() {
                    if let Ok(Some((_, projects))) = result {
                        this.publish_projects(projects, cx);
                    }
                    cx.notify();
                    return;
                }
                match result {
                    Ok(Some((project, projects))) => {
                        let id = project.id;
                        this.publish_projects(projects, cx);
                        this.select_project(project, window, cx);
                        if this.onboarding_open() {
                            this.advance_onboarding(Step::Agent { project: id }, window, cx);
                        }
                    }
                    Ok(None) => {}
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn check_onboarding_agent(&mut self, id: AccountId, window: &Window, cx: &mut Context<Self>) {
        if let Some(flow) = &mut self.onboarding {
            flow.account = Some(id.clone());
            self.error = None;
            self.check_profile(id, window, cx);
            cx.notify();
        }
    }

    fn onboarding_agent_ready(&self, id: &AccountId) -> bool {
        !self.codex_sign_ins.contains_key(id)
            && match self.browser_logins.get(id) {
                Some(Some(ready)) => *ready,
                Some(None) => false,
                None => self
                    .profile_checks
                    .get(id)
                    .and_then(Option::as_ref)
                    .and_then(|result| result.as_ref().ok())
                    .is_some_and(|health| {
                        health.login != Some(crate::provider::LoginState::LoggedOut)
                    }),
            }
    }

    fn start_onboarding_chat(
        &mut self,
        project: Uuid,
        id: AccountId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_project != Some(project)
            || self.agent(&id).is_none()
            || !self.onboarding_agent_ready(&id)
        {
            return;
        }
        let mut chat = None;
        if self.edit_project_sessions(|state| {
            let session = state.projects.entry(project).or_default();
            chat = Some(session.enable_account(id));
        }) && let Some(chat) = chat
        {
            self.open_project_chat(project, chat, window, cx);
        }
        cx.notify();
    }

    fn onboarding_motion_enabled(&self) -> bool {
        self.layout.onboarding_motion.unwrap_or(true)
            && self
                .onboarding_system_preferences
                .is_some_and(|p| !p.reduce_motion && !p.high_contrast)
    }

    pub(crate) fn onboarding_high_contrast(&self) -> bool {
        self.onboarding_open()
            && self.settings_page.is_none()
            && self
                .onboarding_system_preferences
                .is_some_and(|p| p.high_contrast)
    }

    pub(crate) fn set_onboarding_motion(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.layout.onboarding_motion = Some(enabled);
        if !enabled {
            if let Some(flow) = &mut self.onboarding {
                flow.started = None;
            }
            self.onboarding_handoff = None;
        }
        self.persist(cx);
    }
}

use super::*;

impl Workspace {
    pub(super) fn local_profile_settings(&self, cx: &Context<Self>) -> Div {
        let language = Language::resolve(self.layout.language);
        section(crate::i18n::message!(language, "profile"))
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "profileName"),
                    crate::i18n::message!(language, "profileNameHelp"),
                )
                .child(
                    div().w(rems(12.)).child(
                        Input::new(&self.local_profile_name)
                            .aria_label(crate::i18n::message!(language, "profileName")),
                    ),
                ),
            )
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "profileEmail"),
                    crate::i18n::message!(language, "profileEmailHelp"),
                )
                .child(
                    div().w(rems(12.)).child(
                        Input::new(&self.local_profile_email)
                            .aria_label(crate::i18n::message!(language, "profileEmail")),
                    ),
                ),
            )
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "profilePhoto"),
                    crate::i18n::message!(language, "profilePhotoHelp"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(self.local_profile_avatar(cx, rems(2.5)))
                        .child(
                            crate::ui::action_button("choose-local-profile-photo")
                                .small()
                                .label(crate::i18n::message!(language, "choosePhoto"))
                                .disabled(self.local_profile_photo_pending)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.choose_local_profile_photo(window, cx)
                                })),
                        )
                        .when(self.local_profile_photo.is_some(), |row| {
                            row.child(
                                crate::ui::action_button("remove-local-profile-photo")
                                    .small()
                                    .ghost()
                                    .label(crate::i18n::message!(language, "remove"))
                                    .disabled(self.local_profile_photo_pending)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        match crate::local_profile::remove_photo() {
                                            Ok(()) => {
                                                this.local_profile_photo = None;
                                                this.local_profile_error = None;
                                            }
                                            Err(error) => {
                                                this.local_profile_error =
                                                    Some(crate::local_profile::ProfileError::Photo(
                                                        error.into(),
                                                    ))
                                            }
                                        }
                                        cx.notify();
                                    })),
                            )
                        }),
                ),
            )
            .when_some(self.local_profile_error.as_ref(), |section, error| {
                section.child(
                    div()
                        .text_sm()
                        .text_color(rgb(colors(cx).error))
                        .child(error.localized(language)),
                )
            })
    }

    pub(crate) fn save_local_profile(&mut self, cx: &mut Context<Self>) {
        let name = self.local_profile_name.read(cx).value().trim().to_owned();
        let email = self.local_profile_email.read(cx).value().trim().to_owned();
        if !email.is_empty()
            && !email.split_once('@').is_some_and(|(user, domain)| {
                !user.is_empty()
                    && !domain.is_empty()
                    && !domain.contains('@')
                    && !email.chars().any(char::is_whitespace)
            })
        {
            self.local_profile_error = Some(crate::local_profile::ProfileError::InvalidEmail);
            cx.notify();
            return;
        }
        if name == self.layout.local_profile_name && email == self.layout.local_profile_email {
            if matches!(
                self.local_profile_error,
                Some(crate::local_profile::ProfileError::InvalidEmail)
            ) {
                self.local_profile_error = None;
                cx.notify();
            }
            return;
        }
        let previous_name = std::mem::replace(&mut self.layout.local_profile_name, name);
        let previous_email = std::mem::replace(&mut self.layout.local_profile_email, email);
        self.local_profile_error = match self.save_workspace_layout() {
            Ok(()) => None,
            Err(error) => {
                self.layout.local_profile_name = previous_name;
                self.layout.local_profile_email = previous_email;
                Some(crate::local_profile::ProfileError::Save(error))
            }
        };
        cx.notify();
    }

    fn choose_local_profile_photo(&mut self, window: &Window, cx: &mut Context<Self>) {
        let language = Language::resolve(self.layout.language);
        if self.local_profile_photo_pending {
            return;
        }
        self.local_profile_photo_pending = true;
        self.local_profile_error = None;
        cx.notify();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::i18n::message!(language, "chooseProfilePhoto").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = match picker.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => {
                        cx.background_spawn(async move {
                            crate::local_profile::import_photo(&path).map(Some)
                        })
                        .await
                    }
                    None => Ok(None),
                },
                Ok(Ok(None)) => Ok(None),
                Ok(Err(error)) => Err(crate::local_profile::PhotoError::Other(error.to_string())),
                Err(error) => Err(crate::local_profile::PhotoError::Other(error.to_string())),
            };
            let _ = this.update_in(cx, |this, _, cx| {
                this.local_profile_photo_pending = false;
                match result {
                    Ok(Some(photo)) => this.local_profile_photo = Some(photo),
                    Ok(None) => {}
                    Err(error) => {
                        this.local_profile_error =
                            Some(crate::local_profile::ProfileError::Photo(error))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn set_appearance(
        &mut self,
        appearance: Appearance,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.layout.appearance = appearance;
        self.apply_theme_choice(window, cx);
    }

    fn set_app_icon(&mut self, id: Option<u8>, _window: &Window, cx: &mut Context<Self>) {
        if self.layout.app_icon != id {
            self.layout.app_icon = id;
            #[cfg(windows)]
            crate::tray::apply_app_icon(
                crate::app_icon::selected(self.layout.app_icon),
                _window,
                cx,
            );
            self.persist(cx);
        }
    }

    pub(super) fn app_icon_picker(&self, cx: &Context<Self>, language: Language) -> Div {
        let choices: Vec<_> = crate::app_icon::GROUPS
            .into_iter()
            .flat_map(|(style, icons)| icons.iter().map(move |&(id, color)| (id, color, style)))
            .collect();
        let active_icon = crate::app_icon::selected(self.layout.app_icon);
        let current = choices
            .iter()
            .position(|&(id, _, _)| id == active_icon)
            .unwrap_or(0);
        let previous = (current + choices.len() - 1) % choices.len();
        let next = (current + 1) % choices.len();
        let (_, color, style) = choices[current];
        let caption = format!(
            "{} · {}",
            translate(language, color, None),
            translate(language, style, None)
        );
        let arrow = |id, icon: LucideIcon, key, choice| {
            let label = translate(language, key, None);
            crate::ui::icon_control(id, icon, label)
                .ghost()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_app_icon(Some(choice), window, cx);
                }))
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(translate(language, "appIcon", None)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(colors(cx).border))
                    .bg(rgb(colors(cx).surface))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(arrow(
                                "app-icon-previous",
                                LucideIcon::ChevronLeft,
                                "appIconPrevious",
                                choices[previous].0,
                            ))
                            .child(crate::app_icon::preview(active_icon, rems(3.75)))
                            .child(arrow(
                                "app-icon-next",
                                LucideIcon::ChevronRight,
                                "appIconNext",
                                choices[next].0,
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(colors(cx).muted))
                            .child(caption),
                    ),
            )
    }

    pub(super) fn appearance_picker(&self, cx: &Context<Self>, language: Language) -> Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(translate(language, "appTheme", None)),
            )
            .child(
                TabBar::new("appearance-mode")
                    .segmented()
                    .last_empty_space(div())
                    .children(Appearance::MODES.map(|mode| {
                        Tab::new()
                            .label(translate(language, mode.label(), None))
                            .cursor_pointer()
                    }))
                    .selected_index(
                        Appearance::MODES
                            .iter()
                            .position(|mode| *mode == self.layout.appearance)
                            .unwrap_or(1),
                    )
                    .on_click(cx.listener(|this, index: &usize, window, cx| {
                        if let Some(mode) = Appearance::MODES.get(*index) {
                            this.set_appearance(*mode, window, cx);
                        }
                    })),
            )
    }
}

use super::*;

impl Workspace {
    pub(crate) fn refresh_theme(&mut self, window: &Window, cx: &mut Context<Self>) {
        let resolved = if self.onboarding_high_contrast() {
            theme::ResolvedTheme::builtin(Appearance::HighContrast)
        } else {
            self.layout
                .custom_themes
                .resolve(self.displayed_appearance(), window.appearance())
        };
        theme::install(resolved, cx);
        if !self.onboarding_open() || self.settings_page.is_some() {
            self.refresh_terminal_styles(cx);
        }
    }

    pub(crate) fn apply_theme_choice(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.refresh_theme(window, cx);
        self.persist(cx);
    }

    pub(crate) fn custom_theme_settings(&self, cx: &Context<Self>, language: Language) -> Div {
        let theme_list = &self.layout.custom_themes;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t(language, "customThemes")),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                action_button("theme-import")
                                    .label(t(language, "themeImport"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.import_theme(window, cx)
                                    })),
                            )
                            .child(
                                action_button("theme-create")
                                    .label(t(language, "themeCreateAction"))
                                    .icon(Icon::default().path(LucideIcon::Plus.asset_path()))
                                    .primary()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let base =
                                            this.layout.appearance.resolve(window.appearance());
                                        let name =
                                            this.next_theme_name(&t(language, "themeNewName"));
                                        this.open_theme_editor(
                                            ThemeFile::new(name, base),
                                            None,
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            .child(self.theme_proposals(language, cx))
            .when(theme_list.themes.is_empty(), |panel| {
                panel.child(
                    div()
                        .text_sm()
                        .text_color(rgb(colors(cx).muted))
                        .child(t(language, "themeEmpty")),
                )
            })
            .children([Appearance::Light, Appearance::Dark].map(|base| {
                let selected = theme_list.selected(base);
                let label = t(language, base.label());
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                crate::settings::theme_card(
                                    base.label(),
                                    label,
                                    crate::settings::theme_thumbnail(base.colors()),
                                    selected.is_none(),
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.layout.custom_themes.select(base, None);
                                        this.apply_theme_choice(window, cx);
                                    },
                                )),
                            )
                            .children(
                                theme_list
                                    .themes
                                    .iter()
                                    .filter(|entry| {
                                        (entry.file.base == Appearance::Light)
                                            == (base == Appearance::Light)
                                    })
                                    .map(|entry| self.custom_theme_card(entry, language, cx)),
                            ),
                    )
            }))
    }

    fn custom_theme_card(
        &self,
        entry: &CustomTheme,
        language: Language,
        cx: &Context<Self>,
    ) -> Div {
        let owner = cx.weak_entity();
        let id = entry.id;
        let selected = self.layout.custom_themes.selected(entry.file.base) == Some(id);
        let resolved = entry.file.resolve();
        div()
            .relative()
            .child(
                crate::settings::theme_card(
                    SharedString::from(format!("theme-apply-{id}")),
                    entry.file.name.clone(),
                    crate::settings::theme_thumbnail(&resolved.colors),
                    selected,
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| this.activate_theme(id, window, cx)),
                ),
            )
            .child(
                div().absolute().top_2().right_2().child(
                    crate::ui::icon_control(
                        SharedString::from(format!("theme-actions-{id}")),
                        LucideIcon::Ellipsis,
                        t(language, "themeActions"),
                    )
                    .compact()
                    .size(rems(1.25))
                    .p_0()
                    .dropdown_menu(move |menu, _, _| {
                        let duplicate = owner.clone();
                        let export = owner.clone();
                        let delete = owner.clone();
                        let owner = owner.clone();
                        menu.item(
                            PopupMenuItem::new(t(language, "edit"))
                                .icon(Icon::default().path(LucideIcon::Pencil.asset_path()))
                                .on_click(move |_, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        if let Some(file) = this
                                            .layout
                                            .custom_themes
                                            .get(id)
                                            .map(|entry| entry.file.clone())
                                        {
                                            this.open_theme_editor(file, Some(id), window, cx);
                                        }
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new(t(language, "themeDuplicate"))
                                .icon(Icon::default().path(LucideIcon::Copy.asset_path()))
                                .on_click(move |_, window, cx| {
                                    let _ = duplicate.update(cx, |this, cx| {
                                        if let Some(mut file) = this
                                            .layout
                                            .custom_themes
                                            .get(id)
                                            .map(|entry| entry.file.clone())
                                        {
                                            file.name = this.next_theme_name(&file.name);
                                            this.open_theme_editor(file, None, window, cx);
                                        }
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new(t(language, "themeExport"))
                                .icon(Icon::default().path(LucideIcon::Download.asset_path()))
                                .on_click(move |_, window, cx| {
                                    let _ = export
                                        .update(cx, |this, cx| this.export_theme(id, window, cx));
                                }),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new(t(language, "delete"))
                                .icon(Icon::default().path(LucideIcon::Trash2.asset_path()))
                                .on_click(move |_, window, cx| {
                                    let _ = delete.update(cx, |this, cx| {
                                        this.confirm_theme_removal(id, window, cx)
                                    });
                                }),
                        )
                    }),
                ),
            )
    }

    pub(super) fn next_theme_name(&self, name: &str) -> String {
        if self
            .layout
            .custom_themes
            .duplicate_name(name, None)
            .is_none()
        {
            return name.to_owned();
        }
        let stem: String = name.chars().take(68).collect();
        (2..)
            .map(|index| format!("{stem} ({index})"))
            .find(|name| {
                self.layout
                    .custom_themes
                    .duplicate_name(name, None)
                    .is_none()
            })
            .expect("the finite library has an available suffix")
    }

    pub(super) fn activate_theme(&mut self, id: Uuid, window: &Window, cx: &mut Context<Self>) {
        if let Some(theme) = self.layout.custom_themes.get(id) {
            let base = theme.file.base;
            self.layout.custom_themes.select(base, Some(id));
            self.apply_theme_choice(window, cx);
        }
    }

    pub(crate) fn open_theme_editor(
        &self,
        file: ThemeFile,
        id: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_theme_editor_inner(file, id, None, window, cx);
    }

    pub(crate) fn open_ai_theme_proposal(
        &self,
        proposal: Uuid,
        file: ThemeFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_theme_editor_inner(file, None, Some(proposal), window, cx);
    }

    fn open_theme_editor_inner(
        &self,
        file: ThemeFile,
        id: Option<Uuid>,
        proposal: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.weak_entity();
        let language = Language::resolve(self.layout.language);
        let editor =
            cx.new(|cx| ThemeEditor::new(file, id, proposal, language, owner.clone(), window, cx));
        window.open_dialog(cx, move |dialog, window, _| {
            dialog
                .centered()
                .w((window.viewport_size().width - px(32.)).min(px(760.)))
                .title(t(
                    language,
                    if id.is_some() {
                        "themeEdit"
                    } else {
                        "themeCreate"
                    },
                ))
                .on_ok(|_, _, _| false)
                .child(editor.clone())
        });
    }

    fn confirm_theme_removal(&self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(theme) = self.layout.custom_themes.get(id) else {
            return;
        };
        let name = theme.file.name.clone();
        let owner = cx.weak_entity();
        let language = Language::resolve(self.layout.language);
        window.open_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            dialog
                .centered()
                .title(t(language, "delete"))
                .child(message!(
                    language,
                    "themeDeleteConfirm",
                    name = name.as_str()
                ))
                .on_ok(|_, _, _| false)
                .footer(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            control("cancel-theme-delete", language, "cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            control("confirm-theme-delete", language, "delete")
                                .danger()
                                .on_click(move |_, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.layout.custom_themes.remove(id);
                                        this.apply_theme_choice(window, cx);
                                    });
                                    window.close_dialog(cx);
                                }),
                        ),
                )
        });
    }

    fn import_theme(&mut self, window: &Window, cx: &mut Context<Self>) {
        let language = Language::resolve(self.layout.language);
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t(language, "themeImport").into()),
        });
        cx.spawn_in(window, async move |owner, cx| {
            let result = match picker.await {
                Ok(Ok(Some(paths))) => {
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    cx.background_spawn(async move {
                        ThemeFile::read(&path).map_err(|error| error.to_string())
                    })
                    .await
                }
                Ok(Err(error)) => Err(error.to_string()),
                _ => return,
            };
            let _ = owner.update_in(cx, |this, window, cx| match result {
                Ok(file) => {
                    if this.settings_page == Some(crate::settings::SettingsPage::Appearance) {
                        this.error = None;
                        this.open_theme_editor(file, None, window, cx);
                    }
                }
                Err(error) => {
                    this.error = Some(UiError::with_arg("themeFileFailed", "detail", error));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn export_theme(&mut self, id: Uuid, window: &Window, cx: &mut Context<Self>) {
        let Some(file) = self
            .layout
            .custom_themes
            .get(id)
            .map(|theme| theme.file.clone())
        else {
            return;
        };
        let directory = std::env::home_dir().unwrap_or_else(std::env::temp_dir);
        let picker = cx.prompt_for_new_path(&directory, Some("angelos-theme.json"));
        cx.spawn_in(window, async move |owner, cx| {
            let result = match picker.await {
                Ok(Ok(Some(path))) => {
                    cx.background_spawn(async move {
                        let bytes =
                            serde_json::to_vec_pretty(&file).map_err(|error| error.to_string())?;
                        crate::accounts::write_atomic(&path, &bytes)
                            .map_err(|error| error.to_string())
                    })
                    .await
                }
                Ok(Err(error)) => Err(error.to_string()),
                _ => return,
            };
            let _ = owner.update_in(cx, |this, _, cx| {
                this.error = result
                    .err()
                    .map(|error| UiError::with_arg("themeFileFailed", "detail", error));
                cx.notify();
            });
        })
        .detach();
    }
}

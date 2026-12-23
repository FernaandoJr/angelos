use super::*;

impl Workspace {
    pub(super) fn title_bar(&self, window: &Window, compact: bool, cx: &Context<Self>) -> Div {
        let language = Language::resolve(self.layout.language);
        let sidebar_width = crate::theme::ui_rem(self.layout.sidebar_width.unwrap_or(248.));
        let tab_start = if compact || self.settings_page.is_some() || self.onboarding_open() {
            RAIL_WIDTH
        } else {
            rems(RAIL_WIDTH.0 + sidebar_width.0) + crate::theme::ui_rem(4.)
        };
        let title_bar = TitleBar::new()
            .on_close_window(|_, window, _cx| {
                #[cfg(windows)]
                if crate::tray::hide_on_close(window, _cx) {
                    return;
                }
                window.remove_window();
            })
            .flex_shrink_0()
            .when(!cfg!(target_os = "macos"), |bar| bar.pl_0())
            .bg(rgb(colors(cx).chrome))
            .border_b_0()
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .flex_1()
                    .w(px(0.))
                    .min_w_0()
                    .h_full()
                    .child(
                        div()
                            .w(RAIL_WIDTH)
                            .h_full()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .border_r_1()
                            .border_color(rgb(colors(cx).border))
                            .child(crate::app_icon::preview(
                                crate::app_icon::selected(self.layout.app_icon),
                                crate::theme::ui_rem(24.),
                            )),
                    )
                    .when(
                        self.settings_page.is_none() && !self.onboarding_open(),
                        |bar| {
                            bar.when(!compact, |bar| {
                                bar.child(
                                    div()
                                        .w(sidebar_width)
                                        .h_full()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_end()
                                        .border_r_1()
                                        .border_color(rgb(colors(cx).border))
                                        .px_2()
                                        .children(
                                            [
                                                (
                                                    false,
                                                    LucideIcon::ArrowLeft,
                                                    message!(language, "navigationBack"),
                                                ),
                                                (
                                                    true,
                                                    LucideIcon::ArrowRight,
                                                    message!(language, "navigationForward"),
                                                ),
                                            ]
                                            .into_iter()
                                            .map(
                                                |(forward, icon, label)| {
                                                    div().occlude().child(
                                                        icon_control(
                                                            ("tab-history", usize::from(forward)),
                                                            icon,
                                                            label.clone(),
                                                        )
                                                        .tooltip(label)
                                                        .disabled(
                                                            self.tab_history_index(forward)
                                                                .is_none(),
                                                        )
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.navigate_tab_history(
                                                                    forward, window, cx,
                                                                );
                                                            },
                                                        )),
                                                    )
                                                },
                                            ),
                                        ),
                                )
                                .child(div().w(crate::theme::ui_rem(4.)).flex_shrink_0())
                            })
                            .child(self.tab_bar(window, cx))
                            .child(div().w(crate::theme::ui_rem(32.)).h_full().flex_shrink_0())
                            .when(
                                self.selected_project_has_git(),
                                |bar| {
                                    bar.child(
                                        div().flex_shrink_0().occlude().child(self.git_toggle(cx)),
                                    )
                                },
                            )
                        },
                    )
                    .when(crate::preview::data().is_some(), |bar| {
                        bar.child(
                            div()
                                .flex_shrink_0()
                                .px_2()
                                .text_xs()
                                .text_color(rgb(colors(cx).muted))
                                .child(message!(language, "previewWindow")),
                        )
                    }),
            );
        div().relative().flex_shrink_0().child(title_bar).child(
            div()
                .absolute()
                .left(tab_start)
                .right_0()
                .bottom_0()
                .h(px(1.))
                .bg(rgb(colors(cx).border)),
        )
    }

    pub(crate) fn local_profile_avatar(&self, cx: &App, size: Rems) -> Div {
        profile_avatar(
            cx,
            &self.layout.local_profile_name,
            self.local_profile_photo.clone(),
            size,
        )
    }

    pub(super) fn app_rail(&self, collapsed: bool, cx: &Context<Self>) -> impl IntoElement {
        let name = self.layout.local_profile_name.clone();
        let email = self.layout.local_profile_email.clone();
        let checking_updates = matches!(self.update_check, UpdateCheck::Checking);
        let updates_enabled = crate::preview::data().is_none();
        let language = crate::i18n::Language::resolve(self.layout.language);
        let photo = self.local_profile_photo.clone();
        let target = cx.weak_entity();
        let profiles = action_button("rail-profiles")
            .custom(ButtonCustomVariant::new(cx))
            .small()
            .compact()
            .p_0()
            .size(rems(1.5))
            .rounded_full()
            .items_center()
            .justify_center()
            .accessibility_label(crate::i18n::message!(language, "profile"))
            .child(self.local_profile_avatar(cx, rems(1.5)))
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, window, _| {
                let name = name.clone();
                let email = email.clone();
                let photo = photo.clone();
                let mut menu = menu
                    .max_w(rems(17.).to_pixels(window.rem_size()))
                    .item(
                        PopupMenuItem::element(move |_, cx| {
                            div()
                                .flex()
                                .items_center()
                                .gap(PROFILE_MENU_INSET)
                                // The header starts in the icon column reserved by PopupMenu.
                                .ml(-MENU_ICON_COLUMN)
                                .py_1()
                                .child(profile_avatar(cx, &name, photo.clone(), rems(1.75)))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(if name.is_empty() {
                                                    "Angelos".to_owned()
                                                } else {
                                                    name.clone()
                                                }),
                                        )
                                        .when(!email.is_empty(), |header| {
                                            header.child(
                                                div()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(rgb(colors(cx).muted))
                                                    .child(email.clone()),
                                            )
                                        }),
                                )
                        })
                        .disabled(true),
                    )
                    .separator();
                for (label, icon, page) in [
                    (
                        crate::i18n::message!(language, "settings"),
                        LucideIcon::Settings,
                        SettingsPage::General,
                    ),
                    (
                        crate::i18n::message!(language, "keyboardShortcuts"),
                        LucideIcon::Keyboard,
                        SettingsPage::Shortcuts,
                    ),
                ] {
                    let target = target.clone();
                    menu = menu.item(profile_menu_action(label, icon, true, false).on_click(
                        move |_, window, cx| {
                            let _ = target
                                .update(cx, |this, cx| this.show_settings_page(page, window, cx));
                        },
                    ));
                    if page == SettingsPage::General {
                        menu = menu.separator();
                    }
                }
                let updates = target.clone();
                let restart = target.clone();
                let stop_terminals = target.clone();
                let onboarding = target.clone();
                let menu = menu.item(
                    PopupMenuItem::new(crate::i18n::message!(language, "onboarding"))
                        .icon(Icon::default().path(LucideIcon::Map.asset_path()))
                        .on_click(move |_, window, cx| {
                            let _ = onboarding
                                .update(cx, |this, cx| this.replay_onboarding(window, cx));
                        }),
                );
                let menu = [
                    (
                        crate::i18n::message!(language, "changelog"),
                        LucideIcon::ScrollText,
                        "https://github.com/FernaandoJr/angelos/releases",
                    ),
                    (
                        crate::i18n::message!(language, "documentation"),
                        LucideIcon::BookOpen,
                        "https://github.com/FernaandoJr/angelos/tree/main/docs",
                    ),
                    (
                        "GitHub".to_owned(),
                        LucideIcon::GitBranch,
                        "https://github.com/FernaandoJr/angelos",
                    ),
                ]
                .into_iter()
                .fold(menu, |menu, (label, icon, url)| {
                    menu.item(
                        profile_menu_action(label, icon, true, true)
                            .on_click(move |_, _, cx| cx.open_url(url)),
                    )
                });
                menu.separator()
                    .item(
                        profile_menu_action(
                            crate::i18n::translate(
                                language,
                                if checking_updates {
                                    "checkingForUpdates"
                                } else {
                                    "checkForUpdates"
                                },
                                None,
                            ),
                            LucideIcon::RefreshCw,
                            updates_enabled && !checking_updates,
                            false,
                        )
                        .on_click(move |_, window, cx| {
                            let _ = updates.update(cx, |this, cx| {
                                this.check_updates(UpdateCheckSource::ProfileMenu, window, cx);
                            });
                        }),
                    )
                    .item(
                        profile_menu_action(
                            crate::i18n::message!(language, "restartApp"),
                            LucideIcon::RotateCw,
                            true,
                            false,
                        )
                        .on_click(move |_, window, cx| {
                            let _ = restart.update(cx, |this, cx| {
                                this.persist(cx);
                                crate::diagnostics::event(
                                    "workspace.restart",
                                    serde_json::json!({}),
                                );
                            });
                            window.defer(cx, |_, cx| cx.restart());
                        }),
                    )
                    .item(
                        profile_menu_action(
                            crate::i18n::message!(language, "stopBackgroundTerminals"),
                            LucideIcon::Square,
                            true,
                            false,
                        )
                        .on_click(move |_, window, cx| {
                            let _ = stop_terminals.update(cx, |this, cx| {
                                this.confirm_terminal_host_stop(window, cx);
                            });
                        }),
                    )
            });
        navigation_rail(cx, "app-rail")
            .justify_between()
            .border_r_1()
            .child(
                rail_button(
                    "rail-workspaces",
                    LucideIcon::Layers,
                    crate::i18n::message!(language, "workspaces"),
                )
                .selected(!collapsed && self.settings_page.is_none())
                .tooltip(crate::i18n::message!(language, "workspaces"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.settings_page.is_some() {
                        this.settings(window, cx);
                        if collapsed {
                            this.toggle_sidebar(window, cx);
                        }
                    } else {
                        this.toggle_sidebar(window, cx);
                    }
                })),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(
                        self.language_menu(
                            action_button("rail-language")
                                .ghost()
                                .small()
                                .size(rems(2.))
                                .p_0()
                                .items_center()
                                .justify_center()
                                .child(crate::assets::language_flag(language)),
                            cx,
                        ),
                    )
                    .child(profiles),
            )
    }

    fn git_toggle(&self, cx: &Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        icon_control(
            "toggle-git-panel",
            if self.git_panel.preview.is_some() {
                LucideIcon::PanelRightClose
            } else {
                LucideIcon::PanelRightOpen
            },
            message!(language, "sourceControl"),
        )
        .selected(self.git_panel.preview.is_some())
        .tooltip(if self.selected_project.is_some() {
            crate::i18n::message!(language, "sourceControl")
        } else {
            crate::i18n::message!(language, "selectProjectForGit")
        })
        .on_click(cx.listener(|this, _, window, cx| {
            if this.git_panel.preview.is_some() {
                this.close_git_sidebar(cx);
            } else if let Some(project) = this
                .projects
                .iter()
                .find(|project| Some(project.id) == this.selected_project)
                .cloned()
            {
                let path = this
                    .layout
                    .selected_checkout
                    .as_deref()
                    .unwrap_or(&project.primary_checkout);
                let path = project.current_checkout(path).to_owned();
                this.inspect_checkout(project, path, window, cx);
            }
        }))
    }
}

use super::*;

impl Workspace {
    fn project_emoji_picker(&self, project: &Project, cx: &Context<Self>) -> impl IntoElement {
        const COLUMNS: usize = 8;
        let language = Language::resolve(self.layout.language);
        let query = self.project_identity_inputs[2].read(cx).value();
        let matches = search_emojis(query.as_ref());
        let empty = matches.is_empty();
        let selected = match &project.identity.icon {
            Some(ProjectIcon::Emoji(value)) => Some(value.clone()),
            _ => None,
        };
        let checked = selected.clone();
        let project_id = project.id;
        let busy = self.project_identity.busy;
        let workspace = cx.entity().downgrade();
        let theme = colors(cx);
        let hover = rgb(theme.border);
        let grid = uniform_list(
            "project-emoji-grid",
            matches.len().div_ceil(COLUMNS),
            move |range, _, _| {
                range
                    .map(|row| {
                        let start = row * COLUMNS;
                        let end = (start + COLUMNS).min(matches.len());
                        div()
                            .flex()
                            .w_full()
                            .h_9()
                            .children(matches[start..end].iter().map(|&(emoji, name)| {
                                let workspace = workspace.clone();
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .flex()
                                    .justify_center()
                                    .items_center()
                                    .child(
                                        action_button(SharedString::from(emoji))
                                            .ghost()
                                            .w_full()
                                            .h_full()
                                            .px_0()
                                            .cursor_pointer()
                                            .when(checked.as_deref() == Some(emoji), |button| {
                                                button.bg(hover)
                                            })
                                            .disabled(busy)
                                            .child(emoji_glyph(emoji).text_lg())
                                            .tooltip(name)
                                            .on_click(move |_, window, cx| {
                                                let _ = workspace.update(cx, |this, cx| {
                                                    this.change_project_identity(
                                                        project_id,
                                                        Change::Icon(Some(ProjectIcon::Emoji(
                                                            emoji.into(),
                                                        ))),
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }),
                                    )
                            }))
                            .children((end..start + COLUMNS).map(|_| div().flex_1().min_w_0()))
                    })
                    .collect()
            },
        )
        .track_scroll(&self.project_identity.emoji_scroll)
        .h(rems(15.75))
        .w_full();
        let selected_name = selected.as_deref().and_then(|value| {
            emoji_catalog().find_map(|(emoji, name)| (emoji == value).then_some(name))
        });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .overflow_hidden()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme.border))
            .child(
                div().p_2().child(
                    Input::new(&self.project_identity_inputs[2])
                        .aria_label(message!(language, "projectSearchEmoji"))
                        .prefix(
                            Icon::default()
                                .path(LucideIcon::Search.asset_path())
                                .small(),
                        ),
                ),
            )
            .when_else(
                empty,
                |picker| {
                    picker.child(
                        div()
                            .h(rems(15.75))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .text_color(rgb(theme.muted))
                            .child(message!(language, "projectNoEmojis")),
                    )
                },
                |picker| {
                    picker.child(
                        div()
                            .relative()
                            .w_full()
                            .pr(Scrollbar::width())
                            // The grid handles the wheel first. Keep the settings page still at either edge.
                            .on_scroll(|_, _, cx| cx.stop_propagation())
                            .child(grid)
                            .child(
                                div()
                                    .absolute()
                                    .right_0()
                                    .top_0()
                                    .bottom_0()
                                    .w(Scrollbar::width())
                                    .child(Scrollbar::vertical(
                                        &self.project_identity.emoji_scroll,
                                    )),
                            ),
                    )
                },
            )
            .children(selected.map(|emoji| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .child(emoji_glyph(emoji))
                    .children(selected_name.map(|name| div().text_sm().child(name)))
            }))
    }

    pub(super) fn project_identity_form(
        &self,
        project: &Project,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let l = Language::resolve(self.layout.language);
        let id = project.id;
        let busy = self.project_identity.busy;
        let mode = self.project_identity.mode;
        let card = || {
            div()
                .rounded_lg()
                .border_1()
                .border_color(rgb(colors(cx).border))
                .bg(rgb(colors(cx).surface))
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
        };
        let save = |button_id, label: String, change: Change| {
            action_button(button_id)
                .outline()
                .disabled(busy)
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.change_project_identity(id, change.clone(), window, cx);
                }))
        };
        let tabs = [
            (Mode::Letters, "projectIconLetters"),
            (Mode::Avatar, "projectIconAvatar"),
            (Mode::Icon, "projectIconGlyph"),
            (Mode::Emoji, "projectIconEmoji"),
        ];
        let colors_row = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(save(
                "project-default-color",
                message!(l, "projectDefaultColor"),
                Change::Color(None),
            ))
            .children(PALETTE.into_iter().map(|color| {
                let label = format!("#{color:06X}");
                div()
                    .id(SharedString::from(label.clone()))
                    .size_6()
                    .rounded_md()
                    .bg(rgb(color))
                    .border_1()
                    .border_color(rgb(if project.identity.color == Some(color) {
                        colors(cx).text
                    } else {
                        color
                    }))
                    .cursor_pointer()
                    .child(div().size_full())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.change_project_identity(id, Change::Color(Some(color)), window, cx);
                    }))
            }));
        let icon_options = match mode {
            Mode::Letters => save(
                "project-use-letters",
                message!(l, "projectIconLetters"),
                Change::Icon(Some(ProjectIcon::Letters)),
            )
            .into_any_element(),
            Mode::Avatar => {
                let github = project.clone();
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                action_button("project-use-github-avatar")
                                    .outline()
                                    .disabled(
                                        busy || self.project_identity.github != Some((id, true)),
                                    )
                                    .label(message!(l, "projectUseGithubAvatar"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let project = github.clone();
                                        let job = cx.background_spawn(async move {
                                            fetch_avatar(&project)
                                                .map(|image| Some(Change::Photo(image)))
                                        });
                                        this.run_project_identity_change(id, job, window, cx);
                                    })),
                            )
                            .child(
                                action_button("project-upload-photo")
                                    .outline()
                                    .disabled(busy)
                                    .icon(Icon::default().path(LucideIcon::Image.asset_path()))
                                    .label(message!(l, "projectChooseImage"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.import_project_photo(id, window, cx)
                                    })),
                            ),
                    )
                    .when(self.project_identity.github == Some((id, false)), |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(rgb(colors(cx).muted))
                                .child(message!(l, "projectAvatarRequiresGithub")),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.project_identity_inputs[1])
                                        .aria_label(message!(l, "projectFavicon")),
                                ),
                            )
                            .child(
                                action_button("project-fetch-favicon")
                                    .outline()
                                    .disabled(busy)
                                    .icon(Icon::default().path(LucideIcon::Link.asset_path()))
                                    .label(message!(l, "projectFavicon"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let value = this.project_identity_inputs[1]
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        let job = cx.background_spawn(async move {
                                            fetch_favicon(&value)
                                                .map(|image| Some(Change::Photo(image)))
                                        });
                                        this.run_project_identity_change(id, job, window, cx);
                                    })),
                            ),
                    )
                    .into_any_element()
            }
            Mode::Icon => div()
                .flex()
                .flex_col()
                .w_full()
                .gap_1()
                .children(GLYPH_ROWS.into_iter().map(|row| {
                    div().flex().w_full().children(row.into_iter().map(|index| {
                        let selected =
                            project.identity.icon == Some(ProjectIcon::Glyph(index as u8));
                        div().flex_1().min_w_0().flex().justify_center().child(
                            action_button(("project-glyph", index))
                                .ghost()
                                .when(selected, |button| button.outline())
                                .disabled(busy)
                                .icon(Icon::default().path(GLYPHS[index].asset_path()))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.change_project_identity(
                                        id,
                                        Change::Icon(Some(ProjectIcon::Glyph(index as u8))),
                                        window,
                                        cx,
                                    );
                                })),
                        )
                    }))
                }))
                .into_any_element(),
            Mode::Emoji => self.project_emoji_picker(project, cx).into_any_element(),
        };
        let hidden = project.hidden;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                action_button("project-back")
                    .ghost()
                    .self_start()
                    .label(project.name.clone())
                    .icon(Icon::default().path(LucideIcon::ChevronLeft.asset_path()))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.project_identity.target = None;
                        this.show_settings_page(SettingsPage::General, window, cx);
                    })),
            )
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(message!(l, "projectIdentity")),
            )
            .child(
                card()
                    .child(div().child(message!(l, "projectDisplayName")))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div().flex_1().child(
                                    Input::new(&self.project_identity_inputs[0])
                                        .aria_label(message!(l, "projectDisplayName")),
                                ),
                            )
                            .child(
                                action_button("project-save-name")
                                    .outline()
                                    .disabled(busy)
                                    .label(message!(l, "save"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let name = this.project_identity_inputs[0]
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .to_owned();
                                        this.change_project_identity(
                                            id,
                                            Change::Name(name),
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(badge(project, rems(2.5), cx))
                            .child(div().flex_1().child(message!(l, "projectIcon")))
                            .child(save(
                                "project-reset-icon",
                                message!(l, "projectResetIcon"),
                                Change::Icon(None),
                            )),
                    )
                    .child(div().child(message!(l, "projectIconColor")))
                    .child(colors_row)
                    .child(
                        TabBar::new("project-icon-tabs")
                            .underline()
                            .small()
                            .last_empty_space(div())
                            .children(tabs.map(|(_, label)| {
                                Tab::new()
                                    .label(crate::i18n::translate(l, label, None))
                                    .cursor_pointer()
                            }))
                            .selected_index(
                                tabs.iter()
                                    .position(|(tab, _)| *tab == mode)
                                    .unwrap_or_default(),
                            )
                            .on_click(cx.listener(move |this, index: &usize, _, cx| {
                                if let Some((tab, _)) = tabs.get(*index) {
                                    this.project_identity.mode = *tab;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(icon_options),
            )
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(message!(l, "projectSidebar")),
            )
            .child(
                card().child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(message!(l, "hideFromSidebar"))
                        .child(
                            gpui_kit::component::switch::Switch::new("project-hide-switch")
                                .checked(hidden)
                                .disabled(busy)
                                .on_change(cx.listener(move |this, checked: &bool, window, cx| {
                                    this.change_project_identity(
                                        id,
                                        Change::Hidden(*checked),
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                ),
            )
    }
}

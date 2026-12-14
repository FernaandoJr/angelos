use gpui_icons::LucideIcon;
use gpui_kit::component::{
    Disableable, Icon, Selectable, Sizable, WindowExt,
    accordion::Accordion,
    button::{Button, ButtonVariants},
    color_picker::{ColorPicker, ColorPickerState},
    input::{Input, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    scroll::ScrollableElement,
    switch::Switch,
};
use gpui_kit::{prelude::FluentBuilder, *};
use gpui_terminal::TerminalPalette;
use uuid::Uuid;

use crate::{
    custom_themes::{ColorToken, CustomTheme, HexColor, TerminalColors, ThemeFile, contrast},
    i18n::{Language, UiError, message, translate},
    theme::{self, Appearance, ResolvedTheme, colors},
    ui::action_button,
    workspace::Workspace,
};

impl Workspace {
    pub(crate) fn refresh_theme(&mut self, window: &Window, cx: &mut Context<Self>) {
        let resolved = self.theme_preview.as_ref().map_or_else(
            || {
                self.layout
                    .custom_themes
                    .resolve(self.layout.appearance, window.appearance())
            },
            ThemeFile::resolve,
        );
        theme::install(resolved, cx);
        self.refresh_terminal_styles(cx);
    }

    pub(crate) fn apply_theme_choice(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.theme_preview = None;
        self.refresh_theme(window, cx);
        self.persist(cx);
    }

    pub(crate) fn custom_theme_settings(&self, cx: &Context<Self>, language: Language) -> Div {
        let owner = cx.weak_entity();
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
                                    .dropdown_menu(move |menu, window, _| {
                                        [Appearance::Light, Appearance::Dark].into_iter().fold(
                                            menu.min_w(rems(5.).to_pixels(window.rem_size())),
                                            |menu, base| {
                                                let owner = owner.clone();
                                                let label = t(language, base.label());
                                                menu.item(
                                                    PopupMenuItem::element({
                                                        let label = label.clone();
                                                        move |_, _| {
                                                            div()
                                                                .child(
                                                                    div()
                                                                        .absolute()
                                                                        .inset_0()
                                                                        .cursor_pointer(),
                                                                )
                                                                .child(label.clone())
                                                        }
                                                    })
                                                    .accessibility_label(label)
                                                    .icon(Icon::default().path(
                                                        if base == Appearance::Light {
                                                            LucideIcon::Sun.asset_path()
                                                        } else {
                                                            LucideIcon::Moon.asset_path()
                                                        },
                                                    ))
                                                    .on_click(move |_, window, cx| {
                                                        let _ = owner.update(cx, |this, cx| {
                                                            let name = this.next_theme_name(&t(
                                                                language,
                                                                "themeNewName",
                                                            ));
                                                            this.open_theme_editor(
                                                                ThemeFile::new(name, base),
                                                                None,
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                    }),
                                                )
                                            },
                                        )
                                    }),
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
                        menu.item(PopupMenuItem::new(t(language, "edit")).on_click(
                            move |_, window, cx| {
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
                            },
                        ))
                        .item(PopupMenuItem::new(t(language, "themeDuplicate")).on_click(
                            move |_, window, cx| {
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
                            },
                        ))
                        .item(PopupMenuItem::new(t(language, "themeExport")).on_click(
                            move |_, window, cx| {
                                let _ =
                                    export.update(cx, |this, cx| this.export_theme(id, window, cx));
                            },
                        ))
                        .separator()
                        .item(
                            PopupMenuItem::new(t(language, "delete")).on_click(
                                move |_, window, cx| {
                                    let _ = delete.update(cx, |this, cx| {
                                        this.confirm_theme_removal(id, window, cx)
                                    });
                                },
                            ),
                        )
                    }),
                ),
            )
    }

    fn next_theme_name(&self, name: &str) -> String {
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

    fn activate_theme(&mut self, id: Uuid, window: &Window, cx: &mut Context<Self>) {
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
            let owner = owner.clone();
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
                .on_close(move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        if this.theme_preview.take().is_some() {
                            this.refresh_theme(window, cx);
                        }
                    });
                })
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

fn t(language: Language, key: &str) -> String {
    translate(language, key, None)
}

fn control(id: impl Into<ElementId>, language: Language, label: &str) -> Button {
    action_button(id).small().label(t(language, label))
}

struct ThemeEditor {
    owner: WeakEntity<Workspace>,
    id: Option<Uuid>,
    proposal: Option<Uuid>,
    language: Language,
    original: ThemeFile,
    name: Entity<InputState>,
    colors: Vec<(ColorToken, Entity<ColorPickerState>)>,
    terminal: Vec<Entity<ColorPickerState>>,
    terminal_base: [u32; 20],
    terminal_enabled: bool,
    show_advanced: bool,
    show_terminal: bool,
    live: bool,
}

impl ThemeEditor {
    fn new(
        original: ThemeFile,
        id: Option<Uuid>,
        proposal: Option<Uuid>,
        language: Language,
        owner: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(original.name.clone(), window, cx);
            input
        });
        cx.observe(&name, |_, _, cx| cx.notify()).detach();
        let resolved = original.resolve();
        let mut picker = |value| {
            let picker = cx.new(|cx| ColorPickerState::new(window, cx).default_value(rgb(value)));
            cx.observe_in(&picker, window, |this: &mut Self, _, window, cx| {
                if this.live {
                    this.update_live_preview(window, cx);
                }
                cx.notify();
            })
            .detach();
            picker
        };
        let colors = ColorToken::ALL
            .into_iter()
            .map(|token| (token, picker(token.get(&resolved.colors))))
            .collect();
        let terminal = terminal_values(resolved.terminal)
            .into_iter()
            .map(picker)
            .collect();
        let mut base = original.clone();
        base.terminal = None;
        let terminal_base = terminal_values(base.resolve().terminal);
        Self {
            owner,
            id,
            proposal,
            language,
            name,
            colors,
            terminal,
            terminal_base,
            terminal_enabled: original.terminal.is_some(),
            original,
            show_advanced: false,
            show_terminal: false,
            live: false,
        }
    }

    fn file(&self, cx: &App, preview: bool) -> ThemeFile {
        let mut file = ThemeFile::new(
            self.name.read(cx).value().trim().to_owned(),
            self.original.base,
        );
        for (token, picker) in &self.colors {
            let inherited = token.get(self.original.base.colors());
            let value = picker_value(picker, inherited, preview, cx);
            if value != inherited {
                file.colors.insert(*token, HexColor(value));
            }
        }
        if self.terminal_enabled {
            let inherited = terminal_values(file.resolve().terminal);
            let values: [u32; 20] = std::array::from_fn(|i| {
                let value = picker_value(&self.terminal[i], self.terminal_base[i], preview, cx);
                if value == self.terminal_base[i] {
                    inherited[i]
                } else {
                    value
                }
            });
            let override_at = |i: usize| (values[i] != inherited[i]).then_some(HexColor(values[i]));
            file.terminal = Some(TerminalColors {
                background: override_at(0),
                foreground: override_at(1),
                cursor: override_at(2),
                selection: override_at(3),
                ansi: (values[4..] != inherited[4..])
                    .then(|| std::array::from_fn(|i| HexColor(values[i + 4]))),
            });
        }
        file
    }

    fn update_live_preview(&self, window: &Window, cx: &mut Context<Self>) {
        let file = self.live.then(|| self.file(cx, true));
        let _ = self.owner.update(cx, |workspace, cx| {
            workspace.theme_preview = file;
            workspace.refresh_theme(window, cx);
        });
    }

    fn save(&mut self, copy: bool, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut file = self.file(cx, false);
        if !ThemeFile::valid_name(&file.name) {
            return;
        }
        let Ok(saved) = self.owner.update(cx, |workspace, cx| {
            let duplicate = workspace
                .layout
                .custom_themes
                .duplicate_name(&file.name, self.id);
            if duplicate.is_some() && !copy && !replace {
                return false;
            }
            if copy {
                file.name = workspace.next_theme_name(&file.name);
            }
            let id = match (copy, replace) {
                (true, _) => Uuid::new_v4(),
                (false, true) => duplicate.unwrap_or_else(Uuid::new_v4),
                _ => self.id.unwrap_or_else(Uuid::new_v4),
            };
            if let Some(theme) = workspace
                .layout
                .custom_themes
                .themes
                .iter_mut()
                .find(|theme| theme.id == id)
            {
                theme.file = file;
            } else {
                workspace
                    .layout
                    .custom_themes
                    .themes
                    .push(CustomTheme { id, file });
            }
            workspace.error = None;
            workspace.activate_theme(id, window, cx);
            if workspace.error.is_none()
                && let Some(proposal) = self.proposal
            {
                workspace.dismiss_theme_request(proposal, cx);
            }
            true
        }) else {
            return;
        };
        if saved {
            self.live = false;
            window.close_dialog(cx);
        }
    }

    fn color_row(
        &self,
        token: ColorToken,
        picker: &Entity<ColorPickerState>,
        cx: &Context<Self>,
    ) -> Div {
        let picker_to_reset = picker.clone();
        let inherited = token.get(self.original.base.colors());
        let customized = picker_value(picker, inherited, true, cx) != inherited;
        let label = t(self.language, token.label());
        field_row(label.clone(), cx)
            .child(
                crate::ui::icon_control(
                    ("reset-theme-color", token as usize),
                    LucideIcon::RotateCcw,
                    t(self.language, "themeResetColor"),
                )
                .disabled(!customized)
                .on_click(move |_, window, cx| {
                    picker_to_reset.update(cx, |picker, cx| {
                        picker.set_value(rgb(inherited), window, cx)
                    });
                }),
            )
            .child(ColorPicker::new(picker).small().accessibility_label(label))
    }

    fn terminal_fields(&self, cx: &Context<Self>) -> Div {
        let inherited = self.terminal_base;
        let language = self.language;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                // Leave room for the switch focus ring inside the accordion clip.
                div().p_1().child(
                    Switch::new("theme-terminal-toggle")
                        .small()
                        .checked(self.terminal_enabled)
                        .label(t(language, "themeTerminalColors"))
                        .on_change(cx.listener(|this, checked: &bool, window, cx| {
                            this.terminal_enabled = *checked;
                            if this.live {
                                this.update_live_preview(window, cx);
                            }
                            cx.notify();
                        })),
                ),
            )
            .when(self.terminal_enabled, |panel| {
                panel
                    .children(
                        [
                            "themeColorCanvas",
                            "themeColorText",
                            "themeColorCursor",
                            "themeColorSelected",
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(index, key)| {
                            let label = t(language, key);
                            let picker = self.terminal[index].clone();
                            field_row(label.clone(), cx)
                                .child(
                                    crate::ui::icon_control(
                                        ("reset-terminal-color", index),
                                        LucideIcon::RotateCcw,
                                        t(language, "themeResetColor"),
                                    )
                                    .on_click({
                                        let picker = picker.clone();
                                        move |_, window, cx| {
                                            picker.update(cx, |state, cx| {
                                                state.set_value(rgb(inherited[index]), window, cx)
                                            })
                                        }
                                    }),
                                )
                                .child(ColorPicker::new(&picker).small().accessibility_label(label))
                        }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(colors(cx).muted))
                            .child(t(language, "themeAnsi")),
                    )
                    .child(div().flex().flex_wrap().gap_1().children(
                        self.terminal[4..].iter().enumerate().map(|(i, state)| {
                            ColorPicker::new(state)
                                .small()
                                .accessibility_label(format!("ANSI {i}"))
                        }),
                    ))
                    .child(
                        control("theme-reset-ansi", language, "themeResetAnsi").on_click(
                            cx.listener(move |this, _, window, cx| {
                                for (picker, value) in
                                    this.terminal[4..].iter().zip(&inherited[4..])
                                {
                                    picker.update(cx, |state, cx| {
                                        state.set_value(rgb(*value), window, cx)
                                    });
                                }
                            }),
                        ),
                    )
            })
    }
}

impl Render for ThemeEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = self.language;
        let file = self.file(cx, true);
        let resolved = file.resolve();
        let duplicate = self
            .owner
            .read_with(cx, |workspace, _| {
                workspace
                    .layout
                    .custom_themes
                    .duplicate_name(&file.name, self.id)
                    .is_some()
            })
            .unwrap_or(false);
        let valid = ThemeFile::valid_name(&file.name);
        let contrast_warning = [
            resolved.colors.canvas,
            resolved.colors.chrome,
            resolved.colors.surface,
            resolved.colors.selected,
        ]
        .into_iter()
        .any(|surface| contrast(resolved.colors.text, surface) < 4.5)
            || contrast(resolved.colors.focus, resolved.colors.surface) < 3.
            || contrast(resolved.terminal.foreground, resolved.terminal.background) < 4.5;
        let basic = |token| {
            matches!(
                token,
                ColorToken::Canvas
                    | ColorToken::Chrome
                    | ColorToken::Surface
                    | ColorToken::Text
                    | ColorToken::Border
                    | ColorToken::Selected
                    | ColorToken::Focus
                    | ColorToken::Muted
            )
        };
        let preview = div()
            .flex()
            .flex_col()
            .gap_2()
            .min_w_0()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t(language, "themePreview")),
            )
            .child(workspace_preview(resolved, language))
            .when(contrast_warning, |panel| {
                panel.child(
                    div()
                        .text_sm()
                        .text_color(rgb(colors(cx).warning))
                        .child(t(language, "themeContrastWarning")),
                )
            });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(preview)
            .child(
                div()
                    .max_h((window.viewport_size().height * 0.40).max(px(84.)))
                    .overflow_y_scrollbar()
                    .id("theme-editor-scroll")
                    .pl_1()
                    .pr_3()
                    .pb_1()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(t(language, "themeName")),
                            )
                            .child(
                                Input::new(&self.name)
                                    .small()
                                    .aria_label(t(language, "themeName")),
                            ),
                    )
                    .child(
                        div().flex().flex_col().gap_1().children(
                            self.colors
                                .iter()
                                .filter(|(token, _)| basic(*token))
                                .map(|(token, state)| self.color_row(*token, state, cx)),
                        ),
                    )
                    .child(
                        Accordion::new("theme-extra-colors")
                            .small()
                            .h_auto()
                            .multiple(true)
                            .item(|item| {
                                item.title(t(language, "themeAdvanced"))
                                    .open(self.show_advanced)
                                    .child(div().flex().flex_col().gap_1().children(
                                        self.colors.iter().filter(|(token, _)| !basic(*token)).map(
                                            |(token, state)| self.color_row(*token, state, cx),
                                        ),
                                    ))
                            })
                            .item(|item| {
                                item.title(t(language, "terminal"))
                                    .open(self.show_terminal)
                                    .child(self.terminal_fields(cx))
                            })
                            .on_toggle_click(cx.listener(|this, open: &[usize], _, cx| {
                                this.show_advanced = open.contains(&0);
                                this.show_terminal = open.contains(&1);
                                cx.notify();
                            })),
                    ),
            )
            .when(duplicate, |panel| {
                panel.child(div().text_sm().child(t(language, "themeDuplicateName")))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        control(
                            "theme-preview-live",
                            language,
                            if self.live {
                                "themeStopPreview"
                            } else {
                                "themeTry"
                            },
                        )
                        .selected(self.live)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.live = !this.live;
                            this.update_live_preview(window, cx);
                            cx.notify();
                        })),
                    )
                    .child(
                        control(
                            "theme-editor-ai",
                            language,
                            if self.id.is_some() || self.proposal.is_some() {
                                "themeAiRefine"
                            } else {
                                "themeAiCreate"
                            },
                        )
                        .icon(Icon::default().path(LucideIcon::Sparkles.asset_path()))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let mut seed = this.file(cx, false);
                            if !ThemeFile::valid_name(&seed.name) {
                                seed.name = this.original.name.clone();
                            }
                            let _ = this.owner.update(cx, |workspace, cx| {
                                let revising = this.id.is_some()
                                    || this.proposal.is_some()
                                    || !seed.colors.is_empty()
                                    || seed.terminal.is_some();
                                workspace.open_theme_request(seed, revising, window, cx);
                            });
                        })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(control("theme-cancel", language, "cancel").on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.live = false;
                                    this.update_live_preview(window, cx);
                                    window.close_dialog(cx);
                                }),
                            ))
                            .when(duplicate, |row| {
                                row.child(
                                    control("theme-replace", language, "themeReplace")
                                        .danger()
                                        .disabled(!valid)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.save(false, true, window, cx)
                                        })),
                                )
                                .child(
                                    control("theme-copy", language, "themeSaveCopy")
                                        .primary()
                                        .disabled(!valid)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.save(true, false, window, cx)
                                        })),
                                )
                            })
                            .when(!duplicate, |row| {
                                row.child(
                                    control("theme-save", language, "themeSaveApply")
                                        .primary()
                                        .disabled(!valid)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.save(false, false, window, cx)
                                        })),
                                )
                            }),
                    ),
            )
    }
}

fn field_row(label: String, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(rgb(colors(cx).surface))
        .child(div().flex_1().text_sm().child(label))
}

fn picker_value(picker: &Entity<ColorPickerState>, fallback: u32, preview: bool, cx: &App) -> u32 {
    let picker = picker.read(cx);
    let value = if preview {
        picker.displayed_color()
    } else {
        picker.value()
    };
    value.map_or(fallback, TerminalPalette::rgb)
}

fn terminal_values(palette: TerminalPalette) -> [u32; 20] {
    std::array::from_fn(|index| match index {
        0 => palette.background,
        1 => palette.foreground,
        2 => palette.cursor.unwrap_or(palette.foreground),
        3 => palette.selection.unwrap_or(palette.background),
        _ => palette.ansi[index - 4],
    })
}

fn workspace_preview(theme: ResolvedTheme, language: Language) -> Div {
    let palette = theme.terminal;
    let colors = theme.colors;
    div()
        .flex()
        .rounded_md()
        .overflow_hidden()
        .border_1()
        .border_color(rgb(colors.border))
        .bg(rgb(colors.canvas))
        .text_color(rgb(colors.text))
        .child(
            div()
                .w_24()
                .flex_shrink_0()
                .p_2()
                .flex()
                .flex_col()
                .gap_2()
                .bg(rgb(colors.chrome))
                .border_r_1()
                .border_color(rgb(colors.border))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Angelos"),
                )
                .child(
                    div()
                        .px_1()
                        .py_1()
                        .rounded_sm()
                        .bg(rgb(colors.selected))
                        .text_xs()
                        .truncate()
                        .child(t(language, "workspaces")),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .bg(rgb(colors.surface))
                                .text_xs()
                                .child(t(language, "terminal")),
                        )
                        .child(div().text_xs().text_color(rgb(colors.muted)).child("main")),
                )
                .child(
                    div()
                        .p_2()
                        .rounded_sm()
                        .text_xs()
                        .font_family("monospace")
                        .bg(rgb(palette.background))
                        .text_color(rgb(palette.foreground))
                        .child(div().child("$ git status"))
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(div().text_color(rgb(palette.ansi[2])).child("+ README.md"))
                                .child(div().text_color(rgb(palette.ansi[1])).child("- old.txt")),
                        )
                        .child(
                            div()
                                .bg(rgb(palette.selection.unwrap_or(palette.background)))
                                .child("main"),
                        ),
                ),
        )
}

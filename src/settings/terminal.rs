use super::{
    Input, Language, Textarea, Workspace, choice, section, setting_row, zoom_number_input,
};
use crate::{i18n::translate, theme::colors};
use gpui_kit::component::{
    IndexPath, Selectable, Sizable,
    button::ButtonVariants,
    select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState},
};
use gpui_kit::{prelude::FluentBuilder, *};

#[derive(Clone)]
pub(crate) struct TerminalFontOption(SharedString);

impl TerminalFontOption {
    fn preview_label(&self) -> Div {
        div()
            .min_w_0()
            .truncate()
            .font_family(self.0.clone())
            .child(self.title())
    }
}

impl SelectItem for TerminalFontOption {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.0.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.0
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.preview_label()
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(self.preview_label().into_any_element())
    }
}

type TerminalFontOptions = SearchableVec<TerminalFontOption>;
pub(crate) type TerminalFontPicker = SelectState<TerminalFontOptions>;

impl Workspace {
    pub(super) fn terminal_settings(&self, cx: &Context<Self>) -> AnyElement {
        let language = Language::resolve(self.layout.language);
        section(crate::i18n::message!(language, "terminal"))
            .child(
                setting_row(
                    cx,
                    translate(language, "terminalFollowTheme", None),
                    translate(language, "terminalFollowThemeHelp", None),
                )
                .child(
                    choice(
                        language,
                        "terminal-follow-theme",
                        !self.layout.terminal_independent_palette,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.layout.terminal_independent_palette =
                            !this.layout.terminal_independent_palette;
                        this.apply_terminal_preferences(cx);
                    })),
                ),
            )
            .when(cfg!(windows), |section| {
                section.child(
                    setting_row(
                        cx,
                        crate::i18n::message!(language, "defaultShell"),
                        crate::i18n::message!(language, "defaultShellHelp"),
                    )
                    .child(
                        div().flex().gap_1().children(
                            [("PowerShell", false), ("CMD", true)].into_iter().map(
                                |(label, cmd)| {
                                    crate::ui::action_button(label)
                                        .label(label)
                                        .small()
                                        .ghost()
                                        .selected(self.layout.terminal_cmd == cmd)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.layout.terminal_cmd = cmd;
                                            this.persist(cx);
                                        }))
                                },
                            ),
                        ),
                    ),
                )
            })
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "terminalFont"),
                    crate::i18n::message!(language, "terminalFontHelp"),
                )
                .children(self.terminal_font_picker.iter().map(|picker| {
                    div().w(crate::theme::ui_rem(225.)).child(
                        Select::new(picker)
                            .id("terminal-font-family")
                            .accessibility_label(crate::i18n::message!(language, "terminalFont"))
                            .placeholder(self.terminal_view_style(cx).font_family)
                            .search_placeholder(crate::i18n::message!(
                                language,
                                "searchInstalledFonts"
                            )),
                    )
                })),
            )
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "terminalZoom"),
                    crate::i18n::message!(language, "terminalZoomHelp"),
                )
                .child(zoom_number_input(
                    cx,
                    &self.terminal_zoom_input,
                    language,
                    "terminalZoom",
                )),
            )
            .child({
                let style = self.terminal_view_style(cx);
                let palette = style.palette;
                div()
                    .mt_3()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(colors(cx).border))
                    .font_family(style.font_family)
                    .text_size(style.font_size)
                    .bg(rgb(palette.background))
                    .text_color(rgb(palette.foreground))
                    .child(div().child("$ cargo test  |  0123456789"))
                    .child(
                        div()
                            .text_color(rgb(palette.ansi[2]))
                            .child(crate::i18n::message!(language, "terminalPreviewSuccess")),
                    )
                    .child(
                        div().mt_2().flex().gap_1().children(
                            palette
                                .ansi
                                .into_iter()
                                .map(|color| div().size(px(14.)).rounded_sm().bg(rgb(color))),
                        ),
                    )
            })
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "terminalLinkClick"),
                    crate::i18n::message!(language, "terminalLinkClickHelp"),
                )
                .child(
                    div().flex().flex_wrap().gap_1().children(
                        [
                            (
                                crate::i18n::message!(language, "showLinkOptions"),
                                crate::accounts::TerminalLinkClick::Menu,
                            ),
                            (
                                crate::i18n::message!(language, "openLinkDirectly"),
                                crate::accounts::TerminalLinkClick::Open,
                            ),
                            (
                                crate::i18n::message!(language, "requireCtrl"),
                                crate::accounts::TerminalLinkClick::Modifier,
                            ),
                        ]
                        .into_iter()
                        .map(|(label, mode)| {
                            crate::ui::action_button((
                                "settings-terminal-link-click",
                                mode as usize,
                            ))
                            .small()
                            .ghost()
                            .label(label)
                            .selected(self.layout.terminal_link_click == mode)
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.layout.terminal_link_click = mode;
                                    this.apply_terminal_preferences(cx);
                                },
                            ))
                        }),
                    ),
                ),
            )
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "terminalClipboard"),
                    crate::i18n::message!(language, "terminalClipboardHelp"),
                )
                .child(
                    choice(
                        language,
                        "terminal-osc52",
                        self.layout.terminal_clipboard_writes,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.layout.terminal_clipboard_writes =
                            !this.layout.terminal_clipboard_writes;
                        this.apply_terminal_preferences(cx);
                    })),
                ),
            )
            .child(self.terminal_snippets(cx))
            .into_any_element()
    }

    pub(crate) fn prepare_terminal_font_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.terminal_font_picker.is_some() {
            return;
        }

        let mut fonts = cx.text_system().all_font_names();
        fonts.sort_by_cached_key(|name| name.to_lowercase());
        fonts.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        let mut installed_fonts = fontdb::Database::new();
        installed_fonts.load_system_fonts();
        fonts.retain(|name| {
            installed_fonts
                .query(&fontdb::Query {
                    families: &[fontdb::Family::Name(name)],
                    ..Default::default()
                })
                .and_then(|id| installed_fonts.face(id))
                .is_some_and(|face| face.monospaced)
        });
        let active_family = self.terminal_view_style(cx).font_family;
        let selected = fonts
            .iter()
            .position(|name| name == active_family.as_str())
            .map(IndexPath::new);
        let options: Vec<_> = fonts
            .into_iter()
            .map(|name| TerminalFontOption(name.into()))
            .collect();
        let picker = cx.new(|cx| {
            SelectState::new(SearchableVec::new(options), selected, window, cx).searchable(true)
        });
        cx.subscribe(&picker, |this, _, event, cx| {
            let SelectEvent::Confirm(Some(name)) = event else {
                return;
            };
            this.layout.terminal_font_family = Some(name.to_string());
            this.apply_terminal_preferences(cx);
        })
        .detach();
        self.terminal_font_picker = Some(picker);
    }

    fn terminal_snippets(&self, cx: &Context<Self>) -> Div {
        let language = Language::resolve(self.layout.language);
        section(crate::i18n::message!(language, "terminalSnippets"))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(colors(cx).muted))
                    .child(crate::i18n::message!(language, "terminalSnippetsHelp")),
            )
            .child(
                Input::new(&self.snippet_name)
                    .aria_label(crate::i18n::message!(language, "snippetName")),
            )
            .child(Textarea::new(&self.snippet_text).aria_label(translate(
                language,
                "commandOrPrompt",
                None,
            )))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .when(self.selected_project.is_some(), |row| {
                        row.child(
                            crate::ui::action_button("snippet-scope")
                                .label(if self.snippet_project_only {
                                    crate::i18n::message!(language, "thisProject")
                                } else {
                                    crate::i18n::message!(language, "globalScope")
                                })
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.snippet_project_only = !this.snippet_project_only;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        crate::ui::action_button("save-terminal-snippet")
                            .label(crate::i18n::message!(language, "add"))
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| {
                                let label = this.snippet_name.read(cx).value().trim().to_owned();
                                let text = this.snippet_text.read(cx).value().to_string();
                                if label.is_empty() || text.trim().is_empty() {
                                    return;
                                }
                                this.layout.terminal_snippets.push(
                                    crate::accounts::TerminalSnippet {
                                        id: uuid::Uuid::new_v4(),
                                        label,
                                        text,
                                        project: this
                                            .selected_project
                                            .filter(|_| this.snippet_project_only),
                                    },
                                );
                                this.snippet_name
                                    .update(cx, |input, cx| input.set_value("", window, cx));
                                this.snippet_text
                                    .update(cx, |input, cx| input.set_value("", window, cx));
                                this.persist(cx);
                            })),
                    ),
            )
            .children(self.layout.terminal_snippets.iter().map(|item| {
                let id = item.id;
                let scope = item.project.map_or_else(
                    || crate::i18n::message!(language, "globalScope"),
                    |project| {
                        self.projects
                            .iter()
                            .find(|item| item.id == project)
                            .map_or_else(
                                || crate::i18n::message!(language, "projectUnavailable"),
                                |item| item.name.clone(),
                            )
                    },
                );
                setting_row(cx, item.label.clone(), scope).child(
                    crate::ui::action_button((
                        ElementId::from("remove-snippet"),
                        SharedString::from(id.to_string()),
                    ))
                    .label(crate::i18n::message!(language, "remove"))
                    .small()
                    .ghost()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.layout.terminal_snippets.retain(|item| item.id != id);
                        this.persist(cx);
                    })),
                )
            }))
    }
}

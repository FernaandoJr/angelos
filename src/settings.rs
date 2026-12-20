mod appearance;
mod general;
mod history;
mod terminal;
mod update_ui;

pub(crate) use terminal::TerminalFontPicker;
mod projects;
use gpui_icons::LucideIcon;
use gpui_kit::component::{
    Disableable, Icon, Selectable, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputState, Textarea},
    menu::{DropdownMenu, PopupMenuItem},
    tab::{Tab, TabBar},
};
use gpui_kit::{prelude::FluentBuilder, *};

use crate::{
    accounts::UsageDisplay,
    i18n::{Language, fold_search as fold, translate},
    theme::{Appearance, colors, spacing},
    workspace::{ShowAccounts, Workspace},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsPage {
    LocalProfile,
    General,
    Projects,
    Providers,
    Permissions,
    Appearance,
    Shortcuts,
    Terminal,
    History,
    Notifications,
    Updates,
    Diagnostics,
}

impl SettingsPage {
    fn title(self) -> &'static str {
        match self {
            Self::LocalProfile => "profile",
            Self::General => "general",
            Self::Projects => "projectSettings",
            Self::Providers => "providers",
            Self::Permissions => "permissions",
            Self::Appearance => "appearance",
            Self::Shortcuts => "shortcuts",
            Self::Terminal => "terminal",
            Self::History => "conversations",
            Self::Notifications => "notifications",
            Self::Updates => "updates",
            Self::Diagnostics => "diagnostics",
        }
    }
}

type SettingsEntry = (SettingsPage, LucideIcon, &'static str);

const GROUPS: &[(&str, &[SettingsEntry])] = &[
    (
        "agents",
        &[
            (SettingsPage::Providers, LucideIcon::Plug, "providerSearch"),
            (
                SettingsPage::Permissions,
                LucideIcon::Shield,
                "permissionsSearch",
            ),
        ],
    ),
    (
        "application",
        &[
            (
                SettingsPage::LocalProfile,
                LucideIcon::UserRound,
                "profileSearch",
            ),
            (
                SettingsPage::General,
                LucideIcon::SlidersHorizontal,
                "generalSearch",
            ),
            (
                SettingsPage::Appearance,
                LucideIcon::Palette,
                "appearanceSearch",
            ),
            (
                SettingsPage::Shortcuts,
                LucideIcon::Keyboard,
                "shortcutSearch",
            ),
            (SettingsPage::History, LucideIcon::Search, "historySearch"),
            (
                SettingsPage::Terminal,
                LucideIcon::Terminal,
                "terminalSearchTerms",
            ),
            (
                SettingsPage::Notifications,
                LucideIcon::Bell,
                "notificationSearch",
            ),
            (SettingsPage::Updates, LucideIcon::RefreshCw, "updateSearch"),
            (
                SettingsPage::Diagnostics,
                LucideIcon::Activity,
                "diagnosticSearch",
            ),
        ],
    ),
];

fn matches_settings_search(
    language: Language,
    page: SettingsPage,
    keywords_key: &str,
    provider_names: &str,
    query: &str,
) -> bool {
    let title = translate(language, page.title(), None);
    let keywords = translate(language, keywords_key, None);
    let haystack = fold(&format!("{title} {keywords} {provider_names}"));
    query.split_whitespace().all(|word| haystack.contains(word))
}

impl Workspace {
    pub(crate) fn update_input_placeholders(&self, window: &mut Window, cx: &mut Context<Self>) {
        let language = Language::resolve(self.layout.language);
        gpui_kit::component::set_locale(language.code());
        for (input, placeholder) in [
            (&self.account_name, translate(language, "accountName", None)),
            (
                &self.local_profile_name,
                translate(language, "profileName", None),
            ),
            (
                &self.local_profile_email,
                translate(language, "profileEmail", None),
            ),
            (
                &self.rename_account_name,
                translate(language, "accountName", None),
            ),
            (
                &self.git_panel.commit_message,
                translate(language, "gitCommitMessage", None),
            ),
            (
                &self.clone_inputs[0],
                translate(language, "repositoryUrl", None),
            ),
            (
                &self.clone_inputs[1],
                translate(language, "folderName", None),
            ),
            (
                &self.project_preferences_inputs[0],
                translate(language, "projectName", None),
            ),
            (&self.project_preferences_inputs[1], "HEAD".to_owned()),
            (
                &self.project_preferences_inputs[2],
                translate(language, "angelosFolder", None),
            ),
            (
                &self.project_preferences_inputs[3],
                translate(language, "noPrefix", None),
            ),
            (&self.default_inputs[0], "HEAD".to_owned()),
            (
                &self.default_inputs[1],
                translate(language, "angelosFolder", None),
            ),
            (
                &self.default_inputs[2],
                translate(language, "noPrefix", None),
            ),
            (
                &self.worktree_branch,
                translate(language, "newBranch", None),
            ),
            (
                &self.worktree_name,
                translate(language, "optionalWorkspaceName", None),
            ),
            (
                &self.worktree_base,
                translate(language, "baseBranchOrCommit", None),
            ),
            (&self.search, translate(language, "searchAgents", None)),
            (
                &self.history_search,
                translate(language, "searchConversationOrProfile", None),
            ),
            (
                &self.settings_search,
                translate(language, "searchSettings", None),
            ),
            (
                &self.terminal_find,
                translate(language, "searchTerminal", None),
            ),
            (&self.snippet_name, translate(language, "snippetName", None)),
        ] {
            input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx)
            });
        }
        self.snippet_text.update(cx, |input, cx| {
            input.set_placeholder(translate(language, "commandOrPrompt", None), window, cx);
        });
    }

    pub(crate) fn language_menu(&self, button: Button, cx: &Context<Self>) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
        let label = self.layout.language.map_or_else(
            || translate(language, "systemDefault", None),
            |language| translate(language, "languageName", None),
        );
        button
            .accessibility_label(crate::i18n::message!(
                language,
                "languageSelection",
                selection = label.as_str()
            ))
            .tooltip(translate(language, "language", None))
            .dropdown_menu_with_anchor(Anchor::BottomLeft, {
                let owner = cx.weak_entity();
                let selected = self.layout.language;
                move |menu, _, _| {
                    std::iter::once(None).chain(Language::ALL.map(Some)).fold(
                        menu,
                        |menu, choice| {
                            let label = choice.map_or_else(
                                || translate(language, "systemDefault", None),
                                |language| translate(language, "languageName", None),
                            );
                            let owner = owner.clone();
                            menu.item(
                                PopupMenuItem::element({
                                    let label = label.clone();
                                    move |_, cx| language_option(cx, choice, label.clone())
                                })
                                .accessibility_label(label)
                                .checked(choice == selected)
                                .on_click(move |_, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.layout.language = choice;
                                        this.update_input_placeholders(window, cx);
                                        this.apply_terminal_preferences(cx);
                                    });
                                }),
                            )
                        },
                    )
                }
            })
    }

    pub(crate) fn settings_view(&self, page: SettingsPage, cx: &Context<Self>) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
        let query = fold(self.settings_search.read(cx).value().trim());
        let provider_names = crate::provider::registry()
            .adapters()
            .map(|adapter| adapter.name())
            .collect::<Vec<_>>()
            .join(" ");
        let groups = GROUPS
            .iter()
            .filter_map(|(heading, entries)| {
                let rows: Vec<_> = entries
                    .iter()
                    .filter(|(item, _, keywords)| {
                        let names = if *item == SettingsPage::Providers {
                            provider_names.as_str()
                        } else {
                            ""
                        };
                        matches_settings_search(language, *item, keywords, names, &query)
                    })
                    .map(|(item, icon, _)| {
                        let item = *item;
                        navigation_button(
                            cx,
                            item.title(),
                            *icon,
                            translate(language, item.title(), None),
                        )
                        .selected(item == page)
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                if item == SettingsPage::History {
                                    this.load_history(window, cx);
                                }
                                this.settings_page = Some(item);
                                if item == SettingsPage::Terminal {
                                    this.prepare_terminal_font_picker(window, cx);
                                } else if item == SettingsPage::Providers && item != page {
                                    this.refresh_provider_cli(window, cx);
                                }
                                crate::diagnostics::event(
                                    "workspace.settings.page",
                                    serde_json::json!({"page": item.title()}),
                                );
                                cx.notify();
                            },
                        ))
                    })
                    .collect();
                (!rows.is_empty()).then(|| {
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .p(spacing::SIDEBAR_INSET)
                                .text_xs()
                                .text_color(rgb(colors(cx).muted))
                                .child(translate(language, heading, None)),
                        )
                        .children(rows)
                })
            })
            .collect::<Vec<_>>();
        let projects: Vec<_> = self
            .project_identity
            .projects
            .iter()
            .filter(|project| fold(&project.name).contains(&query))
            .map(|project| {
                let selected = page == SettingsPage::Projects
                    && self.project_identity.target == Some(project.id);
                let label = if project.hidden {
                    format!(
                        "{} ({})",
                        project.name,
                        translate(language, "projectHiddenMarker", None)
                    )
                } else {
                    project.name.clone()
                };
                let icon = crate::project_identity::badge(project, rems(0.875), cx);
                let project = project.clone();
                crate::ui::action_button(format!("settings-project-{}", project.id))
                    .ghost()
                    .small()
                    .w_full()
                    .selected(selected)
                    .accessibility_label(label.clone())
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon)
                            .child(div().min_w_0().truncate().child(label)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_project_settings(&project, false, window, cx);
                    }))
            })
            .collect();
        let no_results = groups.is_empty() && projects.is_empty();
        div()
            .key_context("AngelosSettings")
            .on_action(cx.listener(|this, _: &ShowAccounts, window, cx| this.settings(window, cx)))
            .flex()
            .size_full()
            .bg(rgb(colors(cx).canvas))
            .child(
                div()
                    .w(relative(0.27))
                    .min_w(crate::theme::ui_rem(140.))
                    .max_w(crate::theme::ui_rem(224.))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .p(spacing::SIDEBAR_INSET)
                    .gap_2()
                    .bg(rgb(colors(cx).chrome))
                    .border_r_1()
                    .border_color(rgb(colors(cx).border))
                    .child(
                        navigation_button(
                            cx,
                            "settings-back",
                            LucideIcon::ArrowLeft,
                            translate(language, "backToApp", None),
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.settings(window, cx))),
                    )
                    .child(
                        Input::new(&self.settings_search)
                            .aria_label(crate::i18n::message!(language, "searchSettings")),
                    )
                    .child(
                        div()
                            .id("settings-nav")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .when(no_results, |nav| {
                                nav.child(
                                    div()
                                        .px_2()
                                        .text_sm()
                                        .text_color(rgb(colors(cx).muted))
                                        .child(translate(language, "noSettingsResults", None)),
                                )
                            })
                            .children(groups)
                            .when(!projects.is_empty(), |nav| {
                                nav.child(
                                    div()
                                        .mt_2()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .p(spacing::SIDEBAR_INSET)
                                                .text_xs()
                                                .text_color(rgb(colors(cx).muted))
                                                .child(
                                                    translate(language, "projects", None)
                                                        .to_uppercase(),
                                                ),
                                        )
                                        .children(projects),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .p(spacing::SIDEBAR_INSET)
                            .min_h(crate::theme::ui_rem(42.))
                            .border_b_1()
                            .border_color(rgb(colors(cx).border))
                            .child(div().text_sm().text_color(rgb(colors(cx).muted)).child({
                                let path = format!(
                                    "{}  /  {}",
                                    translate(language, "settings", None),
                                    translate(language, page.title(), None)
                                );
                                if page == SettingsPage::Projects
                                    && let Some(name) = self.project_settings_name()
                                {
                                    format!(
                                        "{path}  /  {name}  /  {}",
                                        translate(language, "general", None)
                                    )
                                } else {
                                    path
                                }
                            }))
                            .child(
                                crate::ui::icon_control(
                                    "settings-close",
                                    LucideIcon::X,
                                    crate::i18n::message!(language, "closeSettings"),
                                )
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.settings(window, cx)),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .id(page.title())
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(
                                div()
                                    .w_full()
                                    .max_w(crate::theme::ui_rem(700.))
                                    .mx_auto()
                                    .p_4()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .children(self.error.iter().map(|error| {
                                        div()
                                            .text_color(rgb(colors(cx).error))
                                            .child(error.localized(language))
                                    }))
                                    .child(self.settings_content(page, cx)),
                            ),
                    ),
            )
    }

    fn settings_content(&self, page: SettingsPage, cx: &Context<Self>) -> AnyElement {
        let language = Language::resolve(self.layout.language);
        match page {
            SettingsPage::Projects => self.project_identity_settings(cx).into_any_element(),
            SettingsPage::Providers => self.accounts_view(cx).into_any_element(),
            SettingsPage::Permissions => self.permissions_settings(cx),
            SettingsPage::History => self.history_view(cx).into_any_element(),
            SettingsPage::Notifications => self.notification_settings(cx),
            SettingsPage::LocalProfile => self.local_profile_settings(cx).into_any_element(),
            SettingsPage::General => self.general_settings(cx),
            SettingsPage::Appearance => section(translate(
                Language::resolve(self.layout.language),
                "appearance",
                None,
            ))
            .child(self.appearance_picker(cx, language))
            .child(self.custom_theme_settings(cx, language))
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "interfaceZoom"),
                    crate::i18n::message!(language, "interfaceZoomHelp"),
                )
                .child(zoom_number_input(
                    cx,
                    &self.ui_zoom_input,
                    language,
                    "interfaceZoom",
                )),
            )
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "usageIndicator"),
                    crate::i18n::message!(language, "usageIndicatorHelp"),
                )
                .child(
                    choice(language, "toggle-status-usage", !self.layout.hide_usage_bar).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.layout.hide_usage_bar = !this.layout.hide_usage_bar;
                            this.persist(cx);
                        }),
                    ),
                ),
            )
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "usagePercentage"),
                    crate::i18n::message!(language, "usagePercentageHelp"),
                )
                .child(
                    TabBar::new("settings-usage-display")
                        .segmented()
                        .small()
                        .last_empty_space(div())
                        .child(
                            Tab::new()
                                .label(crate::i18n::message!(language, "remainingQuota"))
                                .cursor_pointer(),
                        )
                        .child(
                            Tab::new()
                                .label(crate::i18n::message!(language, "usedQuota"))
                                .cursor_pointer(),
                        )
                        .selected_index(usize::from(
                            self.layout.usage_display == UsageDisplay::Used,
                        ))
                        .on_click(cx.listener(|this, index: &usize, _, cx| {
                            this.layout.usage_display =
                                [UsageDisplay::Remaining, UsageDisplay::Used][*index];
                            this.persist(cx);
                        })),
                ),
            )
            .child(self.app_icon_picker(cx, language))
            .into_any_element(),
            SettingsPage::Terminal => self.terminal_settings(cx),
            SettingsPage::Shortcuts => self.shortcuts_settings(cx),
            SettingsPage::Updates => self.updates_view(cx).into_any_element(),
            SettingsPage::Diagnostics => section(crate::i18n::message!(language, "environment"))
                .child(setting_row(
                    cx,
                    crate::i18n::message!(language, "angelosVersion"),
                    env!("CARGO_PKG_VERSION"),
                ))
                .child(setting_row(
                    cx,
                    crate::i18n::message!(language, "angelosMcp"),
                    crate::i18n::message!(language, "angelosMcpHelp"),
                ))
                .child(setting_row(
                    cx,
                    crate::i18n::message!(language, "localLogs"),
                    if cfg!(windows) {
                        "%LOCALAPPDATA% / Angelos / logs".to_owned()
                    } else {
                        crate::i18n::message!(
                            language,
                            "xdgLogLocation",
                            path = "$XDG_DATA_HOME/angelos/logs",
                            fallback = "~/.local/share/angelos/logs"
                        )
                    },
                ))
                .into_any_element(),
        }
    }
}

pub(crate) fn theme_card(
    id: impl Into<ElementId>,
    name: String,
    preview: Div,
    selected: bool,
) -> Button {
    crate::ui::action_button(id)
        .ghost()
        .selected(selected)
        .h_auto()
        .p_2()
        .accessibility_label(name.clone())
        .tooltip(name.clone())
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .w_24()
                .child(preview)
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .truncate()
                        .text_sm()
                        .child(name),
                ),
        )
}

pub(crate) fn theme_thumbnail(colors: &crate::theme::Colors) -> Div {
    div()
        .w_24()
        .h_12()
        .flex()
        .rounded_md()
        .overflow_hidden()
        .border_1()
        .border_color(rgb(colors.border))
        .bg(rgb(colors.canvas))
        .child(
            div()
                .w_6()
                .h_full()
                .border_r_1()
                .border_color(rgb(colors.border))
                .bg(rgb(colors.chrome)),
        )
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap_1()
                .p_1()
                .child(div().w_8().h_2().rounded_sm().bg(rgb(colors.selected)))
                .child(
                    div()
                        .flex_1()
                        .rounded_sm()
                        .bg(rgb(colors.surface))
                        .p_1()
                        .child(div().w_6().h(px(2.)).rounded_full().bg(rgb(colors.text))),
                ),
        )
}

fn language_option(cx: &App, language: Option<Language>, label: String) -> Div {
    div()
        .w_full()
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2()
        .when_some(language, |row, language| {
            row.child(crate::assets::language_flag(language))
        })
        .when(language.is_none(), |row| {
            row.child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(rems(1.))
                    .child(
                        Icon::default()
                            .path(LucideIcon::Globe.asset_path())
                            .size(px(14.))
                            .text_color(rgb(colors(cx).muted)),
                    ),
            )
        })
        .child(label)
}

fn section(title: impl Into<SharedString>) -> Div {
    div().flex().flex_col().gap_1().child(
        div()
            .mb_2()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child(title.into()),
    )
}

fn zoom_number_input(cx: &App, input: &Entity<InputState>, language: Language, label: &str) -> Div {
    let colors = colors(cx);
    let step_down = crate::i18n::message!(language, "zoomDecrease");
    let step_up = crate::i18n::message!(language, "zoomIncrease");
    div()
        .w(crate::theme::ui_rem(112.))
        .h(crate::theme::ui_rem(28.))
        .flex_shrink_0()
        .rounded_md()
        .border_1()
        .border_color(rgb(colors.border))
        .child(
            gpui_kit::base::NumberInput::new(input)
                .size_full()
                .accessibility_label(translate(language, label, None))
                .decrement_button(move |button| {
                    button
                        .accessibility_label(step_down)
                        .flex()
                        .items_center()
                        .justify_center()
                        .min_w_6()
                        .h_full()
                        .cursor_pointer()
                        .hover(|button| button.bg(rgb(colors.border)))
                        .child(
                            gpui_icons::lucide(LucideIcon::Minus)
                                .size(px(12.))
                                .text_color(rgb(colors.text)),
                        )
                })
                .input(
                    Input::new(input)
                        .small()
                        .appearance(false)
                        .h_full()
                        .text_align(TextAlign::Center)
                        .suffix(div().text_xs().text_color(rgb(colors.muted)).child("%")),
                )
                .increment_button(move |button| {
                    button
                        .accessibility_label(step_up)
                        .flex()
                        .items_center()
                        .justify_center()
                        .min_w_6()
                        .h_full()
                        .cursor_pointer()
                        .hover(|button| button.bg(rgb(colors.border)))
                        .child(
                            gpui_icons::lucide(LucideIcon::Plus)
                                .size(px(12.))
                                .text_color(rgb(colors.text)),
                        )
                }),
        )
}

fn setting_row(cx: &App, title: impl Into<SharedString>, help: impl Into<SharedString>) -> Div {
    let title = title.into();
    let help = help.into();
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .p(spacing::PANEL_INSET)
        .rounded_md()
        .border_1()
        .border_color(rgb(colors(cx).border))
        .bg(rgb(colors(cx).surface))
        .text_color(rgb(colors(cx).text))
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().child(title))
                .when(!help.is_empty(), |row| {
                    row.child(
                        div()
                            .text_xs()
                            .text_color(rgb(colors(cx).muted))
                            .child(help),
                    )
                }),
        )
}

fn choice(language: Language, id: &'static str, enabled: bool) -> Button {
    crate::ui::action_button(id)
        .label(translate(
            language,
            if enabled { "enabled" } else { "disabled" },
            None,
        ))
        .small()
        .ghost()
        .selected(enabled)
}

fn navigation_button(
    cx: &App,
    id: &'static str,
    icon: LucideIcon,
    label: impl Into<SharedString>,
) -> Button {
    let label = label.into();
    crate::ui::action_button(id)
        .ghost()
        .small()
        .w_full()
        .accessibility_label(label.clone())
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    gpui_icons::lucide(icon)
                        .size(px(14.))
                        .flex_shrink_0()
                        .text_color(rgb(colors(cx).muted)),
                )
                .child(div().min_w_0().truncate().child(label)),
        )
}

#[cfg(test)]
mod tests {
    use super::{GROUPS, SettingsPage, fold, matches_settings_search};
    use crate::i18n::{Language, translate};

    #[test]
    fn settings_navigation_and_search_resolve_in_each_locale() {
        for language in Language::ALL {
            for (heading, entries) in GROUPS {
                assert_ne!(translate(language, heading, None), *heading);
                for (page, _, keywords) in *entries {
                    let title = translate(language, page.title(), None);
                    let terms = translate(language, keywords, None);
                    assert_ne!(title, page.title());
                    assert_ne!(terms, *keywords);
                    assert!(matches_settings_search(
                        language,
                        *page,
                        keywords,
                        "",
                        &fold(&title)
                    ));
                    assert!(matches_settings_search(
                        language,
                        *page,
                        keywords,
                        "",
                        &fold(&terms)
                    ));
                }
            }
        }
        assert!(matches_settings_search(
            Language::French,
            SettingsPage::Diagnostics,
            "diagnosticSearch",
            "",
            "journaux",
        ));
        assert!(matches_settings_search(
            Language::Spanish,
            SettingsPage::Appearance,
            "appearanceSearch",
            "",
            "idioma",
        ));
    }

    #[test]
    fn accent_free_search_matches_supported_languages() {
        for (original, expected) in [
            ("Configurações e Aparência", "configuracoes e aparencia"),
            ("Fenêtre et accès", "fenetre et acces"),
            ("Priorità e più", "priorita e piu"),
            ("Configuración en español", "configuracion en espanol"),
            ("Re\u{301}glages", "reglages"),
        ] {
            assert_eq!(super::fold(original), expected);
        }
    }
}

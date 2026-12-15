use gpui_icons::LucideIcon;
use gpui_kit::component::{
    Disableable, Icon, IndexPath, Selectable, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputState, Textarea},
    menu::{DropdownMenu, PopupMenuItem},
    select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState},
    tab::{Tab, TabBar},
};
use gpui_kit::{prelude::FluentBuilder, *};

use crate::{
    accounts::{AgentPermissionMode, UsageDisplay},
    i18n::{Language, UiError, translate},
    theme::{Appearance, colors, spacing},
    updates::{self, UpdateCheck, UpdateCheckSource},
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

const GROUPS: &[(&str, &[(SettingsPage, LucideIcon, &str)])] = &[
    (
        "agents",
        &[
            (SettingsPage::Providers, LucideIcon::Plug, "providerSearch"),
            (SettingsPage::Permissions, LucideIcon::Shield, "permissionsSearch"),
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
            (
                SettingsPage::History,
                LucideIcon::Search,
                "historySearch",
            ),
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
            (
                SettingsPage::Updates,
                LucideIcon::RefreshCw,
                "updateSearch",
            ),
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

fn fold(text: &str) -> String {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

    text.nfd()
        .filter(|character| !is_combining_mark(*character))
        .flat_map(char::to_lowercase)
        .collect()
}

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
    pub(crate) fn update_input_placeholders(&self, window: &mut Window, cx: &mut Context<Self>) {
        let language = Language::resolve(self.layout.language);
        gpui_kit::component::set_locale(language.code());
        for (input, placeholder) in [
            (&self.account_name, translate(language, "accountName", None)),
            (&self.local_profile_name, translate(language, "profileName", None)),
            (&self.local_profile_email, translate(language, "profileEmail", None)),
            (&self.rename_account_name, translate(language, "accountName", None)),
            (&self.git_commit_message, translate(language, "gitCommitMessage", None)),
            (&self.clone_inputs[0], translate(language, "repositoryUrl", None)),
            (&self.clone_inputs[1], translate(language, "folderName", None)),
            (&self.project_preferences_inputs[0], translate(language, "projectName", None)),
            (&self.project_preferences_inputs[1], "HEAD".to_owned()),
            (&self.project_preferences_inputs[2], translate(language, "angelosFolder", None)),
            (&self.project_preferences_inputs[3], translate(language, "noPrefix", None)),
            (&self.default_inputs[0], "HEAD".to_owned()),
            (&self.default_inputs[1], translate(language, "angelosFolder", None)),
            (&self.default_inputs[2], translate(language, "noPrefix", None)),
            (&self.worktree_branch, translate(language, "newBranch", None)),
            (&self.worktree_name, translate(language, "optionalWorkspaceName", None)),
            (&self.worktree_base, translate(language, "baseBranchOrCommit", None)),
            (&self.search, translate(language, "searchAgents", None)),
            (&self.history_search, translate(language, "searchConversationOrProfile", None)),
            (&self.settings_search, translate(language, "searchSettings", None)),
            (&self.terminal_find, translate(language, "searchTerminal", None)),
            (&self.snippet_name, translate(language, "snippetName", None)),
        ] {
            input.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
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
                language, "languageSelection", selection = label.as_str()
            ))
            .tooltip(translate(language, "language", None))
            .dropdown_menu_with_anchor(Anchor::BottomLeft, {
                let owner = cx.weak_entity();
                let selected = self.layout.language;
                move |menu, _, _| {
                    std::iter::once(None).chain(Language::ALL.map(Some)).fold(menu, |menu, choice| {
                        let label = choice.map_or_else(
                            || translate(language, "systemDefault", None),
                            |language| translate(language, "languageName", None),
                        );
                        let owner = owner.clone();
                        menu.item(PopupMenuItem::element({
                            let label = label.clone();
                            move |_, cx| language_option(cx, choice, label.clone())
                        }).accessibility_label(label).checked(choice == selected)
                            .on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.layout.language = choice;
                                    this.update_input_placeholders(window, cx);
                                    this.apply_terminal_preferences(cx);
                                });
                            }))
                    })
                }
            })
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
        let options: Vec<_> = fonts.into_iter().map(|name| TerminalFontOption(name.into())).collect();
        let picker = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(options),
                selected,
                window,
                cx,
            )
            .searchable(true)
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
                        navigation_button(cx, item.title(), *icon, translate(language, item.title(), None))
                            .selected(item == page)
                            .on_click(cx.listener(move |this, _, window, cx| {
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
                            }))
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
        let projects: Vec<_> = self.project_identity.projects.iter()
            .filter(|project| fold(&project.name).contains(&query))
            .map(|project| {
                let selected = page == SettingsPage::Projects
                    && self.project_identity.target == Some(project.id);
                let label = if project.hidden {
                    format!("{} ({})", project.name, translate(language, "projectHiddenMarker", None))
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
                    .child(div().w_full().flex().items_center().gap_2()
                        .child(icon)
                        .child(div().min_w_0().truncate().child(label)))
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
                        navigation_button(cx, "settings-back", LucideIcon::ArrowLeft, translate(language, "backToApp", None))
                            .on_click(cx.listener(|this, _, window, cx| this.settings(window, cx))),
                    )
                    .child(Input::new(&self.settings_search).aria_label(crate::i18n::message!(language, "searchSettings")))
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
                                nav.child(div().mt_2().flex().flex_col().gap_1()
                                    .child(div().p(spacing::SIDEBAR_INSET).text_xs()
                                        .text_color(rgb(colors(cx).muted))
                                        .child(translate(language, "projects", None).to_uppercase()))
                                    .children(projects))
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
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(colors(cx).muted))
                                    .child({
                                        let path = format!("{}  /  {}", translate(language, "settings", None), translate(language, page.title(), None));
                                        if page == SettingsPage::Projects && let Some(name) = self.project_settings_name() {
                                            format!("{path}  /  {name}  /  {}", translate(language, "general", None))
                                        } else {
                                            path
                                        }
                                    }),
                            )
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

    fn history_view(&self, cx: &Context<Self>) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
        let query = fold(self.history_search.read(cx).value().trim());
        let mut matches = 0;
        let rows = self
            .history_rows
            .iter()
            .filter_map(|(id, result)| {
                let account = self.agent(id)?;
                Some(match result {
                    Ok(entries) => {
                        let entries: Vec<_> = entries
                            .iter()
                            .filter(|entry| {
                                let text =
                                    fold(&format!("{} {} {}", account.name, entry.title, entry.id));
                                query.split_whitespace().all(|term| text.contains(term))
                            })
                            .take(100)
                            .collect();
                        if entries.is_empty() {
                            return None;
                        }
                        matches += entries.len();
                        section(crate::i18n::message!(language, "profile"))
                            .child(div().text_sm().child(account.name.clone()))
                            .children(entries.into_iter().map(|entry| {
                                let id = id.clone();
                                let thread = entry.id.clone();
                                crate::ui::action_button(SharedString::from(format!(
                                    "history:{id}:{thread}"
                                )))
                                .disabled(self.history_chat(&id, &thread).is_none())
                                .label(entry.title.clone())
                                .ghost()
                                .small()
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.open_history(id.clone(), thread.clone(), window, cx)
                                    },
                                ))
                            }))
                            .into_any_element()
                    }
                    Err(error) => div()
                        .text_sm()
                        .text_color(rgb(colors(cx).error))
                        .child(format!("{} · {}", account.name, error.localized(language)))
                        .into_any_element(),
                })
            })
            .collect::<Vec<_>>();
        section(crate::i18n::message!(language, "localHistory"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.history_search).aria_label(crate::i18n::message!(language, "searchConversationOrProfile"))),
                    )
                    .child(
                        crate::ui::action_button("history-reload")
                            .label(crate::i18n::message!(language, "refresh"))
                            .ghost()
                            .small()
                            .on_click(
                                cx.listener(|this, _, window, cx| this.load_history(window, cx)),
                            ),
                    ),
            )
            .when(self.history_loading, |body| {
                body.child(div().text_sm().child(crate::i18n::message!(language, "readingConversations")))
            })
            .when(!self.history_loading && matches == 0, |body| {
                body.child(
                    div()
                        .text_sm()
                        .text_color(rgb(colors(cx).muted))
                        .child(crate::i18n::message!(language, "noConversations")),
                )
            })
            .children(rows)
    }

    pub(crate) fn projects_view(
        &self,
        selected_id: Option<uuid::Uuid>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
        let worktree_folder = self.layout.project_defaults.worktree_root.as_deref()
            .and_then(|path| path.to_str()).map(str::to_owned)
            .unwrap_or_else(|| crate::i18n::message!(language, "angelosFolder"));
        let branch_prefix = self.layout.project_defaults.branch_prefix.clone()
            .unwrap_or_else(|| crate::i18n::message!(language, "noPrefix"));
        div()
            .children(
                self.projects
                    .iter()
                    .filter(|project| selected_id.is_none_or(|id| project.id == id))
                    .map(|project| {
                        let project_id = project.id;
                        div().py_2()
                            .when(self.editing_project == Some(project_id), |row| {
                                row.child(
                                    div().flex().flex_col().gap_1()
                                        .children(
                                            [
                                                (crate::i18n::message!(language, "projectName"), String::new()),
                                                (crate::i18n::message!(language, "baseRef"), crate::i18n::message!(language, "defaultValue", value = self.layout.project_defaults.base.as_deref().unwrap_or("HEAD"))),
                                                (crate::i18n::message!(language, "worktreeFolder"), crate::i18n::message!(language, "defaultValue", value = worktree_folder.as_str())),
                                                (crate::i18n::message!(language, "branchPrefix"), crate::i18n::message!(language, "defaultValue", value = branch_prefix.as_str())),
                                            ]
                                            .into_iter()
                                            .zip(self.project_preferences_inputs.iter())
                                            .map(
                                                |((label, help), input)| {
                                                    setting_row(cx, label.clone(), help).child(
                                                        div().w(crate::theme::ui_rem(240.)).child(Input::new(input).aria_label(label)),
                                                    )
                                                },
                                            ),
                                        )
                                    .child(div().px_3().text_xs().text_color(rgb(colors(cx).muted)).child(crate::i18n::message!(language, "optionalProjectFields")))
                                    .child(self.project_agent_setting(cx))
                                    .child(setting_row(cx, crate::i18n::message!(language, "scanWorkspaces"), crate::i18n::message!(language, "scanWorkspacesHelp"))
                                        .child(div().flex().gap_1().children([
                                            (None, if self.layout.scan_workspaces { crate::i18n::message!(language, "inheritYes") } else { crate::i18n::message!(language, "inheritNo") }),
                                            (Some(true), crate::i18n::message!(language, "yes")), (Some(false), crate::i18n::message!(language, "no"))
                                        ].into_iter().enumerate().map(|(index, (value, label))| {
                                            crate::ui::action_button(("project-scan", index)).small().ghost().selected(self.project_scan == value).label(label)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.project_scan = value;
                                                    cx.notify();
                                                }))
                                        }))))
                                    .child(setting_row(cx, crate::i18n::message!(language, "externalWorktrees"), crate::i18n::message!(language, "externalWorktreesHelp"))
                                        .child(div().flex().gap_1().children([
                                            (None, if self.layout.project_defaults.hide_external.unwrap_or(false) { crate::i18n::message!(language, "inheritHidden") } else { crate::i18n::message!(language, "inheritVisible") }),
                                            (Some(true), crate::i18n::message!(language, "hidden")), (Some(false), crate::i18n::message!(language, "visible"))
                                        ].into_iter().enumerate().map(|(index, (value, label))| {
                                            crate::ui::action_button(("project-hide-external", index)).small().ghost().selected(self.hide_external_worktrees == value).label(label)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.hide_external_worktrees = value;
                                                    cx.notify();
                                                }))
                                        }))))
                                    .child(
                                        crate::ui::action_button("save-project-preferences")
                                                .label(crate::i18n::message!(language, "savePreferences"))
                                                .disabled(self.saving_project)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.save_project_preferences(window, cx)
                                                })),
                                        ),
                                )
                            })
                            .when(selected_id.is_some(), |row| {
                                let archive = project.clone();
                                row.child(self.archive_batch_view(project, cx))
                                .child(div().children(self.archive_confirmation.as_ref()
                                    .filter(|(id, _)| *id == project_id)
                                    .map(|(_, preview)| {
                                        div().p_2().child(crate::i18n::message!(language, "confirmArchivePath", path = preview.path.to_string_lossy().into_owned()))
                                            .child(crate::ui::action_button("confirm-archive")
                                                .label(crate::i18n::message!(language, "confirmArchive"))
                                                .disabled(self.archive_busy)
                                                .on_click(cx.listener(move |this, _, window, cx| this.apply_archive(archive.clone(), None, window, cx))))
                                            .child(crate::ui::action_button("cancel-archive").label(crate::i18n::message!(language, "cancel")).disabled(self.archive_busy)
                                                .on_click(cx.listener(|this, _, _, cx| { this.archive_confirmation = None; cx.notify(); })))
                                    }))
                                    .children(self.archived_checkouts.iter().filter(|_| self.show_archived).map(|record| {
                                        let removal = project.clone();
                                        let project = project.clone();
                                        let id = record.id;
                                        let branch = record.branch.trim_start_matches("refs/heads/");
                                        let confirming = self.branch_removal == Some((project_id, id));
                                        let preview = record.clone();
                                        let missing = record.phase == crate::projects::CheckoutPhase::Ready;
                                        let description = if missing {
                                            let tip = record.head.as_deref().and_then(|head| head.get(..8)).map(str::to_owned).unwrap_or_else(|| crate::i18n::message!(language, "branchUnavailable"));
                                            crate::i18n::message!(language, "missingWorkspaceInfo", branch = branch, commit = tip, path = record.path.to_string_lossy().into_owned())
                                        } else if confirming {
                                            let base = project.preferences.base.as_deref().or(self.layout.project_defaults.base.as_deref()).unwrap_or("HEAD");
                                            crate::i18n::message!(language, "confirmMergedBranchRemoval", branch = branch, base = base)
                                        } else {
                                            branch.to_owned()
                                        };
                                        setting_row(cx, record.name.as_deref().unwrap_or(branch).to_owned(), description)
                                            .when(!missing, |row| row.child(crate::ui::action_button(SharedString::from(format!("remove-branch-{id}")))
                                                .label(if confirming { crate::i18n::message!(language, "confirmDeletion") } else { crate::i18n::message!(language, "deleteMergedBranch") })
                                                .small().disabled(self.archive_busy)
                                                .on_click(cx.listener(move |this, _, window, cx| this.remove_archived_branch(removal.clone(), id, window, cx)))))
                                            .child(crate::ui::action_button(SharedString::from(format!("restore-{id}")))
                                                .label(if missing { crate::i18n::message!(language, "recreateFolder") } else { crate::i18n::message!(language, "restoreWorkspace") }).disabled(self.archive_busy || record.head.is_none())
                                                .on_click(cx.listener(move |this, _, window, cx| this.apply_archive(project.clone(), Some(preview.clone()), window, cx))))
                                    }))
                                    .when(self.show_archived && self.archived_checkouts.is_empty(), |panel| {
                                        panel.child(div().text_sm().text_color(rgb(colors(cx).muted)).child(crate::i18n::message!(language, "noArchivedWorkspaces")))
                                    }))

                            })
                    }),
            )
    }

    fn archive_batch_view(
        &self,
        project: &crate::projects::Project,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
        use crate::projects::ArchiveStatus;
        let project_id = project.id;
        let review = project.clone();
        let confirm = project.clone();
        div().children(
            self.archive_batch
                .as_ref()
                .filter(|(id, _)| *id == project_id)
                .map(|(_, rows)| {
                    let eligible = rows
                        .iter()
                        .filter(|row| matches!(row.status, ArchiveStatus::Ready(_)))
                        .count();
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .p(spacing::PANEL_INSET)
                                .text_sm()
                                .text_color(rgb(colors(cx).muted))
                                .child(crate::i18n::message!(language, "archivePreservation")),
                        )
                        .when(self.archive_busy, |panel| {
                            panel.child(div().p(spacing::PANEL_INSET).child(crate::i18n::message!(language, "pleaseWait")))
                        })
                        .children(rows.iter().map(|row| {
                            let status = match &row.status {
                                ArchiveStatus::Ready(_) => crate::i18n::message!(language, "readyToArchive"),
                                ArchiveStatus::Blocked(reason) => reason.localized(language),
                                ArchiveStatus::Archived => crate::i18n::message!(language, "archived"),
                            };
                            setting_row(cx, row.title.clone(), row.path.display().to_string()).child(
                                div()
                                    .text_xs()
                                    .max_w(crate::theme::ui_rem(200.))
                                    .text_color(rgb(colors(cx).muted))
                                    .child(status),
                            )
                        }))
                        .child(
                            div()
                                .p(spacing::PANEL_INSET)
                                .flex()
                                .gap_2()
                                .child(
                                    crate::ui::action_button("rescan-archive-batch")
                                        .label(crate::i18n::message!(language, "reviewAgain"))
                                        .small()
                                        .disabled(self.archive_busy)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.review_archive_batch(review.clone(), window, cx)
                                        })),
                                )
                                .child(
                                    crate::ui::action_button("confirm-archive-batch")
                                        .label(crate::i18n::message!(language, "archiveSelection", count = eligible as f64))
                                        .small()
                                        .disabled(self.archive_busy || eligible == 0)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.confirm_archive_batch(confirm.clone(), window, cx)
                                        })),
                                ),
                        )
                }),
        )
    }

    fn project_agent_setting(&self, cx: &Context<Self>) -> Div {
        let language = Language::resolve(self.layout.language);
        let target = cx.weak_entity();
        let label = match self.project_agent.as_ref() {
            Some(id) => self
                .agent(id)
                .map(|agent| agent.name.clone())
                .unwrap_or_else(|| crate::i18n::message!(language, "accountUnavailable")),
            None => crate::i18n::message!(language, "noDefaultAgent"),
        };
        let options = std::iter::once((None, crate::i18n::message!(language, "noDefaultAgent")))
            .chain(
                self.accounts
                    .iter()
                    .map(|agent| (Some(agent.id.clone()), agent.name.clone())),
            )
            .collect::<Vec<_>>();
        setting_row(
            cx,
            crate::i18n::message!(language, "defaultAgent"),
            crate::i18n::message!(language, "defaultAgentHelp"),
        )
        .child(
            crate::ui::action_button("project-default-agent")
                .small()
                .label(label)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                    options.iter().fold(menu, |menu, (id, name)| {
                        let id = id.clone();
                        let target = target.clone();
                        menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, _, cx| {
                            let _ = target.update(cx, |this, cx| {
                                this.project_agent.clone_from(&id);
                                cx.notify();
                            });
                        }))
                    })
                }),
        )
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
            .child(Input::new(&self.snippet_name).aria_label(crate::i18n::message!(language, "snippetName")))
            .child(Textarea::new(&self.snippet_text).aria_label(translate(language, "commandOrPrompt", None)))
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

    fn open_in_settings(&self, cx: &Context<Self>) -> Div {
        let language = Language::resolve(self.layout.language);
        let owner = cx.weak_entity();
        let installed = self.layout.open_in_apps.clone();
        let presets = [
            ("VS Code", if cfg!(windows) { "code.cmd" } else { "code" }),
            (
                "Cursor",
                if cfg!(windows) {
                    "cursor.cmd"
                } else {
                    "cursor"
                },
            ),
            ("Zed", "zed"),
        ];
        section(crate::i18n::message!(language, "openIn")).mt_4().child(
            div()
                .rounded_lg()
                .border_1()
                .border_color(rgb(colors(cx).border))
                .bg(rgb(colors(cx).surface))
                .p_3()
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_start()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(crate::i18n::message!(language, "apps")))
                                .child(div().text_xs().text_color(rgb(colors(cx).muted)).child(
                                    crate::i18n::message!(language, "openInHelp"),
                                )),
                        )
                        .child(
                            crate::ui::action_button("add-editor-app")
                                .small()
                                .label(crate::i18n::message!(language, "addApp"))
                                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                                    let menu =
                                        presets.into_iter().fold(menu, |menu, (name, command)| {
                                            let owner = owner.clone();
                                            let added = installed.iter().any(|app| {
                                                app.command == std::path::Path::new(command)
                                            });
                                            menu.item(
                                                PopupMenuItem::new(name).disabled(added).on_click(
                                                    move |_, _, cx| {
                                                        let _ = owner.update(cx, |this, cx| {
                                                            this.add_editor_app(
                                                                name.into(),
                                                                command.into(),
                                                                cx,
                                                            )
                                                        });
                                                    },
                                                ),
                                            )
                                        });
                                    let owner = owner.clone();
                                    menu.item(
                                        PopupMenuItem::new(crate::i18n::message!(language, "customApp")).on_click(
                                            move |_, window, cx| {
                                                let _ = owner.update(cx, |this, cx| {
                                                    this.pick_editor_app(window, cx)
                                                });
                                            },
                                        ),
                                    )
                                }),
                        ),
                )
                .children(
                    self.layout
                        .open_in_apps
                        .iter()
                        .enumerate()
                        .map(|(index, app)| {
                            let command = app.command.clone();
                            setting_row(cx, app.name.clone(), app.command.display().to_string()).child(
                                crate::ui::action_button(("remove-editor-app", index))
                                    .small()
                                    .ghost()
                                    .label(crate::i18n::message!(language, "remove"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.layout
                                            .open_in_apps
                                            .retain(|app| app.command != command);
                                        this.persist(cx);
                                    })),
                            )
                        }),
                ),
        )
    }

    fn add_editor_app(
        &mut self,
        name: String,
        command: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) {
        if !self
            .layout
            .open_in_apps
            .iter()
            .any(|app| app.command == command)
        {
            self.layout
                .open_in_apps
                .push(crate::accounts::EditorApp { name, command });
            self.persist(cx);
        }
    }

    fn pick_editor_app(&mut self, window: &Window, cx: &mut Context<Self>) {
        let language = Language::resolve(self.layout.language);
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::i18n::message!(language, "chooseAppExecutable").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match picker.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let _ = this.update_in(cx, |this, _, cx| {
                        this.error = Some(UiError::with_arg(
                            "editorPickerFailed",
                            "detail",
                            error.to_string(),
                        ));
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(command) = paths.into_iter().next() else {
                return;
            };
            let name = command
                .file_stem()
                .unwrap_or(command.as_os_str())
                .to_string_lossy()
                .into_owned();
            let _ = this.update_in(cx, |this, _, cx| {
                this.error = None;
                this.add_editor_app(name, command, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn git_panel_content(&self, cx: &Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        div().children(self.git_preview.as_ref().map(|(_, _, path, result)| {
            div()
                .p(spacing::PANEL_INSET)
                .child(
                    div()
                        .text_xs()
                        .truncate()
                        .text_color(rgb(colors(cx).muted))
                        .child(path.display().to_string()),
                )
                .child(match result {
                    None => div().child(crate::i18n::message!(language, "loadingCheckout")),
                    Some(Err(error)) => div().text_color(rgb(colors(cx).error)).child(error.localized(language))
                        .child(crate::ui::action_button("retry-git").label(crate::i18n::message!(language, "refresh")).small()
                            .on_click(cx.listener(|this, _, window, cx| this.reload_git_preview(window, cx)))),
                    Some(Ok(changes)) => div()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .flex_wrap()
                                .text_sm()
                                .child(if changes.branch.detached {
                                    crate::i18n::message!(language, "detachedHead", branch = changes.branch.name.as_str())
                                } else if changes.branch.unborn {
                                    crate::i18n::message!(language, "unbornBranch", branch = changes.branch.name.as_str())
                                } else {
                                    changes.branch.name.clone()
                                })
                                .children(changes.branch.upstream.iter().map(|upstream| {
                                    div().text_color(rgb(colors(cx).muted)).child(upstream.clone())
                                }))
                                .children(changes.branch.divergence.map(|(ahead, behind)| {
                                    div()
                                        .text_color(rgb(colors(cx).muted))
                                        .child(crate::i18n::message!(language, "gitDivergence", ahead = ahead, behind = behind))
                                }))
                                .child(
                                    crate::ui::action_button("refresh-worktree")
                                        .label(crate::i18n::message!(language, "refresh"))
                                        .small()
                                        .disabled(self.git_mutating)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.reload_git_preview(window, cx);
                                        })),
                                ),
                        )
                        .children(changes.operation.map(|operation| {
                            let operation = match operation {
                                "rebase-apply" => crate::i18n::message!(language, "gitRebaseApply"),
                                "sequencer" => crate::i18n::message!(language, "gitSequencer"),
                                name => name.to_owned(),
                            };
                            div().pt_2().text_sm().child(crate::i18n::message!(language, "gitOperationInProgress", operation = operation.as_str()))
                        }))
                        .when(changes.branch.divergence.is_some_and(|(ahead, behind)| ahead > 0 && behind > 0), |row| {
                            row.child(div().pt_2().text_sm().child(crate::i18n::message!(language, "divergedHistory")))
                        })
                        .child(div().pt_2().child(Input::new(&self.git_commit_message).aria_label(crate::i18n::message!(language, "gitCommitMessage"))))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .py_2()
                                .flex_wrap()
                                .child(
                                    crate::ui::action_button("stage-all")
                                        .label(crate::i18n::message!(language, "stageAll"))
                                        .small()
                                        .disabled(
                                            self.git_mutating
                                                || !changes.files.iter().any(|file| file.unstaged),
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.change_git_index(
                                                crate::git::ChangeAction::StageAll,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    crate::ui::action_button("commit-index")
                                        .label(crate::i18n::message!(language, "commitChanges"))
                                        .small()
                                        .disabled(
                                            self.git_mutating
                                                || !changes.files.iter().any(|file| file.staged)
                                                || changes.files.iter().any(|file| file.conflicted),
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            let message = this
                                                .git_commit_message
                                                .read(cx)
                                                .value()
                                                .to_string();
                                            this.change_git_index(
                                                crate::git::ChangeAction::Commit(message),
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    crate::ui::action_button("fetch-worktree")
                                        .label(crate::i18n::message!(language, "gitFetch"))
                                        .small()
                                        .disabled(self.git_mutating)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.change_git_index(
                                                crate::git::ChangeAction::Fetch,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    crate::ui::action_button("push-worktree")
                                        .label(crate::i18n::message!(language, "gitPush"))
                                        .small()
                                        .disabled(
                                            self.git_mutating || changes.branch.upstream.is_none(),
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.change_git_index(
                                                crate::git::ChangeAction::Push,
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .p(spacing::CONTROL_INSET)
                                .border_t_1()
                                .border_color(rgb(colors(cx).border))
                                .text_xs()
                                .text_color(rgb(colors(cx).muted))
                                .child(crate::i18n::message!(language, "changedFiles", count = changes.files.len() as f64)),
                        )
                        .children(changes.files.iter().enumerate().map(|(index, file)| {
                            let stage = file.path.clone();
                            let unstage = stage.clone();
                            let diff = stage.clone();
                            div()
                                .flex()
                                .gap_1().p(spacing::CONTROL_INSET)
                                .items_center()
                                .child(Icon::default().path(LucideIcon::FileText.asset_path()).size(px(13.)))
                                .child(div().id(("diff-file", index)).flex_1().min_w_0().flex().items_center().gap_1()
                                    .text_xs().cursor_pointer().rounded_md().p(spacing::CONTROL_INSET)
                                    .when(self.git_diff_file.as_ref() == Some(&file.path), |row| row.bg(rgb(colors(cx).surface)))
                                    .hover(|row| row.bg(rgb(colors(cx).surface)))
                                    .child(div().truncate().child(file.path.file_name().unwrap_or_default().to_string_lossy().into_owned()))
                                    .when_some(file.previous.as_deref().or_else(|| file.path.parent()).filter(|path| !path.as_os_str().is_empty()), |row, path| {
                                        let location = if file.previous.is_some() { format!("← {}", path.display()) } else { path.display().to_string() };
                                        row.child(div().truncate().text_color(rgb(colors(cx).muted)).child(location))
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.filter_git_diff(Some(diff.clone()), window, cx);
                                    })))
                                .when_some(file.stats, |row, stats| match stats {
                                    crate::git::LineStats::Binary => row.child(div().text_xs().text_color(rgb(colors(cx).muted)).child(crate::i18n::message!(language, "binaryFile"))),
                                    crate::git::LineStats::Text(added, removed) => row
                                        .when(added > 0, |row| row.child(div().text_xs().text_color(rgb(colors(cx).success)).child(crate::i18n::message!(language, "gitLinesAdded", count = added))))
                                        .when(removed > 0, |row| row.child(div().text_xs().text_color(rgb(colors(cx).error)).child(crate::i18n::message!(language, "gitLinesRemoved", count = removed)))),
                                })
                                .when(file.untracked, |row| {
                                    row.child(div().text_xs().text_color(rgb(colors(cx).muted)).child(crate::i18n::message!(language, "newFile")))
                                })
                                .when(file.conflicted, |row| {
                                    row.child(
                                        div().text_xs().text_color(rgb(colors(cx).error)).child(crate::i18n::message!(language, "gitConflict")),
                                    )
                                })
                                .when(file.unstaged, |row| {
                                    row.child(
                                        crate::ui::icon_control(("stage-file", index), LucideIcon::Plus, crate::i18n::message!(language, "stageFile")).tooltip(crate::i18n::message!(language, "stageFile"))
                                            .small()
                                            .disabled(self.git_mutating)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.change_git_index(
                                                    crate::git::ChangeAction::Stage(stage.clone()),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                })
                                .when(file.staged, |row| {
                                    row.child(
                                        crate::ui::icon_control(("unstage-file", index), LucideIcon::Minus, crate::i18n::message!(language, "unstageFile")).tooltip(crate::i18n::message!(language, "unstageFile"))
                                            .small()
                                            .disabled(self.git_mutating)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.change_git_index(
                                                    crate::git::ChangeAction::Unstage(
                                                        unstage.clone(),
                                                    ),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                })
                        }))
                        .children(self.git_diff_file.iter().map(|path| {
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .py_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(crate::i18n::message!(language, "fileDiff", path = path.to_string_lossy().into_owned())),
                                )
                                .child(
                                    crate::ui::action_button("show-all-git-diffs")
                                        .label(crate::i18n::message!(language, "allFiles"))
                                        .small()
                                        .disabled(self.git_mutating)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.filter_git_diff(None, window, cx)
                                        })),
                                )
                        }))
                        .children(
                            [
                                (crate::i18n::message!(language, "stagedFiles"), changes.staged.as_str(), changes.staged_truncated),
                                (crate::i18n::message!(language, "unstagedFiles"), changes.unstaged.as_str(), changes.unstaged_truncated),
                            ]
                            .into_iter()
                            .map(|(label, text, truncated)| {
                                div().py_2().child(div().child(label)).child(
                                    div().text_sm().font_family("monospace").child(
                                        if text.is_empty() {
                                            crate::i18n::message!(language, "noChanges")
                                        } else {
                                            text.to_owned()
                                        },
                                    ),
                                ).when(truncated, |preview| {
                                    preview.child(
                                        div().text_xs().text_color(rgb(colors(cx).muted))
                                            .child(crate::i18n::message!(language, "gitPreviewTruncated")),
                                    )
                                })
                            }),
                        ),
                })
        }))
    }

    fn local_profile_settings(&self, cx: &Context<Self>) -> Div {
        let language = Language::resolve(self.layout.language);
        section(crate::i18n::message!(language, "profile"))
            .child(
                setting_row(cx, crate::i18n::message!(language, "profileName"), crate::i18n::message!(language, "profileNameHelp")).child(
                    div().w(rems(12.)).child(Input::new(&self.local_profile_name).aria_label(crate::i18n::message!(language, "profileName"))),
                ),
            )
            .child(
                setting_row(cx, crate::i18n::message!(language, "profileEmail"), crate::i18n::message!(language, "profileEmailHelp")).child(
                    div().w(rems(12.)).child(Input::new(&self.local_profile_email).aria_label(crate::i18n::message!(language, "profileEmail"))),
                ),
            )
            .child(
                setting_row(cx, crate::i18n::message!(language, "profilePhoto"), crate::i18n::message!(language, "profilePhotoHelp")).child(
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
                                                this.local_profile_error = Some(crate::local_profile::ProfileError::Photo(error.into()))
                                            }
                                        }
                                        cx.notify();
                                    })),
                            )
                        }),
                ),
            )
            .when_some(self.local_profile_error.as_ref(), |section, error| {
                section.child(div().text_sm().text_color(rgb(colors(cx).error)).child(error.localized(language)))
            })
    }

    pub(crate) fn save_local_profile(&mut self, cx: &mut Context<Self>) {
        let name = self.local_profile_name.read(cx).value().trim().to_owned();
        let email = self.local_profile_email.read(cx).value().trim().to_owned();
        if !email.is_empty()
            && !email.split_once('@').is_some_and(|(user, domain)| {
                !user.is_empty() && !domain.is_empty() && !domain.contains('@')
                    && !email.chars().any(char::is_whitespace)
            })
        {
            self.local_profile_error = Some(crate::local_profile::ProfileError::InvalidEmail);
            cx.notify();
            return;
        }
        if name == self.layout.local_profile_name && email == self.layout.local_profile_email {
            if matches!(self.local_profile_error, Some(crate::local_profile::ProfileError::InvalidEmail)) {
                self.local_profile_error = None;
                cx.notify();
            }
            return;
        }
        let previous_name = std::mem::replace(&mut self.layout.local_profile_name, name);
        let previous_email = std::mem::replace(&mut self.layout.local_profile_email, email);
        self.local_profile_error = match crate::accounts::save_workspace(&self.layout) {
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
                            crate::local_profile::import_photo(&path)
                                .map(Some)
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
                    Err(error) => this.local_profile_error = Some(crate::local_profile::ProfileError::Photo(error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn set_appearance(&mut self, appearance: Appearance, window: &Window, cx: &mut Context<Self>) {
        self.layout.appearance = appearance;
        self.apply_theme_choice(window, cx);
    }

    fn set_app_icon(&mut self, id: Option<u8>, _window: &Window, cx: &mut Context<Self>) {
        if self.layout.app_icon != id {
            self.layout.app_icon = id;
            #[cfg(windows)]
            crate::tray::apply_app_icon(crate::app_icon::selected(self.layout.app_icon), _window, cx);
            self.persist(cx);
        }
    }

    fn app_icon_picker(&self, cx: &Context<Self>, language: Language) -> Div {
        let choices: Vec<_> = crate::app_icon::GROUPS
            .into_iter()
            .flat_map(|(style, icons)| icons.iter().map(move |&(id, color)| (id, color, style)))
            .collect();
        let active_icon = crate::app_icon::selected(self.layout.app_icon);
        let current = choices.iter().position(|&(id, _, _)| id == active_icon).unwrap_or(0);
        let previous = (current + choices.len() - 1) % choices.len();
        let next = (current + 1) % choices.len();
        let (_, color, style) = choices[current];
        let caption = format!("{} · {}", translate(language, color, None), translate(language, style, None));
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
            .child(div().font_weight(FontWeight::SEMIBOLD).child(translate(language, "appIcon", None)))
            .child(div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(rgb(colors(cx).border))
                .bg(rgb(colors(cx).surface))
                .child(div().flex().items_center().gap_3()
                    .child(arrow("app-icon-previous", LucideIcon::ChevronLeft, "appIconPrevious", choices[previous].0))
                    .child(crate::app_icon::preview(active_icon, rems(3.75)))
                    .child(arrow("app-icon-next", LucideIcon::ChevronRight, "appIconNext", choices[next].0)))
                .child(div().text_xs().text_color(rgb(colors(cx).muted)).child(caption)))
    }

    fn appearance_picker(&self, cx: &Context<Self>, language: Language) -> Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(translate(language, "appTheme", None)))
            .child(
                TabBar::new("appearance-mode")
                    .segmented()
                    .last_empty_space(div())
                    .children(Appearance::MODES.map(|mode| {
                        Tab::new().label(translate(language, mode.label(), None)).cursor_pointer()
                    }))
                    .selected_index(Appearance::MODES.iter().position(|mode| *mode == self.layout.appearance).unwrap_or(1))
                    .on_click(cx.listener(|this, index: &usize, window, cx| {
                        if let Some(mode) = Appearance::MODES.get(*index) {
                            this.set_appearance(*mode, window, cx);
                        }
                    })),
            )
    }

    fn settings_content(&self, page: SettingsPage, cx: &Context<Self>) -> AnyElement {
        let language = Language::resolve(self.layout.language);
        match page {
            SettingsPage::Projects => self.project_identity_settings(cx).into_any_element(),
            SettingsPage::Providers => self.accounts_view(cx).into_any_element(),
            SettingsPage::Permissions => section(translate(language, "permissions", None))
                .child(
                    setting_row(
                        cx,
                        translate(language, "agentPermissionMode", None),
                        translate(language, "agentPermissionModeHelp", None),
                    )
                    .child(
                        TabBar::new("agent-permission-mode")
                            .segmented()
                            .last_empty_space(div())
                            .children(["agentPermissionAsk", "agentPermissionYolo"].map(|label| {
                                Tab::new()
                                    .label(translate(language, label, None))
                                    .cursor_pointer()
                            }))
                            .selected_index(usize::from(
                                self.layout.agent_permission_mode == AgentPermissionMode::Yolo,
                            ))
                            .on_click(cx.listener(|this, index: &usize, _, cx| {
                                let modes = [AgentPermissionMode::Ask, AgentPermissionMode::Yolo];
                                if let Some(&mode) = modes.get(*index)
                                    && this.layout.agent_permission_mode != mode
                                {
                                    this.layout.agent_permission_mode = mode;
                                    this.persist(cx);
                                    crate::diagnostics::event(
                                        "workspace.permissions.changed",
                                        serde_json::json!({"mode": mode}),
                                    );
                                }
                            })),
                    ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(colors(cx).muted))
                        .child(translate(language, "agentPermissionYoloHelp", None)),
                )
                .into_any_element(),
            SettingsPage::History => self.history_view(cx).into_any_element(),
            SettingsPage::Notifications => section(crate::i18n::message!(language, "delegations"))
                .child(
                    setting_row(
                        cx,
                        crate::i18n::message!(language, "notifyDelegationDone"),
                        crate::i18n::message!(language, "notifyDelegationDoneHelp"),
                    )
                    .child(
                        choice(
                            language,
                            "notify-delegation-success",
                            self.layout.notify_delegation_success,
                        )
                        .accessibility_label(crate::i18n::message!(language, "notifyDelegationDone"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.layout.notify_delegation_success =
                                !this.layout.notify_delegation_success;
                            this.persist(cx);
                        })),
                    ),
                )
                .child(
                    setting_row(
                        cx,
                        crate::i18n::message!(language, "notifyDelegationFailed"),
                        crate::i18n::message!(language, "notifyDelegationFailedHelp"),
                    )
                    .child(
                        choice(
                            language,
                            "notify-delegation-failure",
                            self.layout.notify_delegation_failure,
                        )
                        .accessibility_label(crate::i18n::message!(language, "notifyDelegationFailed"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.layout.notify_delegation_failure =
                                !this.layout.notify_delegation_failure;
                            this.persist(cx);
                        })),
                    ),
                )
                .child(
                    setting_row(
                        cx,
                        crate::i18n::message!(language, "notifyApprovalPending"),
                        crate::i18n::message!(language, "notifyApprovalHelp"),
                    )
                    .child(
                        choice(language, "notify-approval", self.layout.notify_approval_pending)
                            .accessibility_label(crate::i18n::message!(language, "notifyApprovalPending"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.layout.notify_approval_pending =
                                    !this.layout.notify_approval_pending;
                                this.persist(cx);
                            })),
                    ),
                )
                .into_any_element(),
            SettingsPage::LocalProfile => self.local_profile_settings(cx).into_any_element(),
            SettingsPage::General => section(crate::i18n::message!(language, "startupAndProjects"))
                .when(cfg!(windows), |page| {
                    page.child(
                        setting_row(
                            cx,
                            translate(language, "trayKeepRunning", None),
                            translate(language, "trayKeepRunningHelp", None),
                        )
                        .child(
                            gpui_kit::component::switch::Switch::new("keep-running-in-tray")
                                .small()
                                .accessibility_label(translate(language, "trayKeepRunning", None))
                                .checked(!self.layout.quit_on_close)
                                .on_change(cx.listener(|this, enabled: &bool, _, cx| {
                                    this.layout.quit_on_close = !enabled;
                                    this.persist(cx);
                                })),
                        ),
                    )
                })
                .child(
                    setting_row(
                        cx,
                        crate::i18n::message!(language, "restoreTabs"),
                        crate::i18n::message!(language, "restoreTabsHelp"),
                    )
                    .child(
                        choice(language, "resume-tabs", !self.layout.start_without_unpinned_tabs).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.layout.start_without_unpinned_tabs =
                                    !this.layout.start_without_unpinned_tabs;
                                this.persist(cx);
                            }),
                        ),
                    ),
                )
                .children([crate::i18n::message!(language, "baseRef"), crate::i18n::message!(language, "worktreeFolder"), crate::i18n::message!(language, "branchPrefix")]
                    .into_iter().zip(&self.default_inputs).map(|(label, input)| {
                        setting_row(cx, label.clone(), crate::i18n::message!(language, "newWorkspaceDefault"))
                            .child(div().w(crate::theme::ui_rem(245.)).child(Input::new(input).aria_label(label)))
                    }))
                .child(div().flex().justify_end().child(crate::ui::action_button("save-project-defaults")
                    .label(crate::i18n::message!(language, "saveDefaults")).small().on_click(cx.listener(|this, _, window, cx| {
                        this.save_project_defaults(window, cx);
                    }))))
                .child(setting_row(cx, crate::i18n::message!(language, "hideExternalWorktrees"), crate::i18n::message!(language, "projectOverrideHelp"))
                    .child(choice(language, "global-hide-external", self.layout.project_defaults.hide_external.unwrap_or(false))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.layout.project_defaults.hide_external = Some(!this.layout.project_defaults.hide_external.unwrap_or(false));
                            this.persist(cx);
                            for project in this.projects.clone() {
                                if this.expanded_projects.contains(&project.id) {
                                    this.refresh_project(project, window, cx);
                                }
                            }
                        }))))
                .child(setting_row(cx, crate::i18n::message!(language, "scanWorkspaces"), crate::i18n::message!(language, "scanWorkspacesDefaultHelp"))
                    .child(choice(language, "scan-workspaces", self.layout.scan_workspaces)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.layout.scan_workspaces = !this.layout.scan_workspaces;
                            this.schedule_workspace_scans(cx);
                            this.persist(cx);
                        }))))
                .child(self.open_in_settings(cx))
                .into_any_element(),
            SettingsPage::Appearance => section(translate(
                Language::resolve(self.layout.language), "appearance", None,
            ))
                .child(self.appearance_picker(cx, language))
                .child(self.custom_theme_settings(cx, language))
                .child(setting_row(cx, crate::i18n::message!(language, "interfaceZoom"), crate::i18n::message!(language, "interfaceZoomHelp"))
                    .child(zoom_number_input(cx, &self.ui_zoom_input, language, "interfaceZoom")))
                .child(
                    setting_row(cx, crate::i18n::message!(language, "usageIndicator"), crate::i18n::message!(language, "usageIndicatorHelp"))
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
                            .child(Tab::new().label(crate::i18n::message!(language, "remainingQuota")).cursor_pointer())
                            .child(Tab::new().label(crate::i18n::message!(language, "usedQuota")).cursor_pointer())
                            .selected_index(usize::from(self.layout.usage_display == UsageDisplay::Used))
                            .on_click(cx.listener(|this, index: &usize, _, cx| {
                                this.layout.usage_display = [UsageDisplay::Remaining, UsageDisplay::Used][*index];
                                this.persist(cx);
                            })),
                    ),
                )
                .child(self.app_icon_picker(cx, language))
                .into_any_element(),
            SettingsPage::Terminal => section(crate::i18n::message!(language, "terminal"))
                .child(setting_row(
                    cx,
                    translate(language, "terminalFollowTheme", None),
                    translate(language, "terminalFollowThemeHelp", None),
                ).child(
                    choice(language, "terminal-follow-theme", !self.layout.terminal_independent_palette)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.layout.terminal_independent_palette = !this.layout.terminal_independent_palette;
                            this.apply_terminal_preferences(cx);
                        })),
                ))
                .when(cfg!(windows), |section| {
                    section.child(
                        setting_row(cx, crate::i18n::message!(language, "defaultShell"), crate::i18n::message!(language, "defaultShellHelp")).child(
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
                                .search_placeholder(crate::i18n::message!(language, "searchInstalledFonts")),
                        )
                    })),
                )
                .child(
                    setting_row(
                        cx,
                        crate::i18n::message!(language, "terminalZoom"),
                        crate::i18n::message!(language, "terminalZoomHelp"),
                    )
                    .child(zoom_number_input(cx, &self.terminal_zoom_input, language, "terminalZoom")),
                )
                .child({
                    let style = self.terminal_view_style(cx);
                    let palette = style.palette;
                    div().mt_3().p_3().rounded_md().border_1().border_color(rgb(colors(cx).border))
                        .font_family(style.font_family).text_size(style.font_size)
                        .bg(rgb(palette.background)).text_color(rgb(palette.foreground))
                        .child(div().child("$ cargo test  |  0123456789"))
                        .child(div().text_color(rgb(palette.ansi[2])).child(crate::i18n::message!(language, "terminalPreviewSuccess")))
                        .child(div().mt_2().flex().gap_1().children(palette.ansi.into_iter().map(|color| {
                            div().size(px(14.)).rounded_sm().bg(rgb(color))
                        })))
                })
                .child(setting_row(cx, crate::i18n::message!(language, "terminalLinkClick"), crate::i18n::message!(language, "terminalLinkClickHelp"))
                    .child(div().flex().flex_wrap().gap_1().children([
                        (crate::i18n::message!(language, "showLinkOptions"), crate::accounts::TerminalLinkClick::Menu),
                        (crate::i18n::message!(language, "openLinkDirectly"), crate::accounts::TerminalLinkClick::Open),
                        (crate::i18n::message!(language, "requireCtrl"), crate::accounts::TerminalLinkClick::Modifier),
                    ].into_iter().map(|(label, mode)| {
                        crate::ui::action_button(("settings-terminal-link-click", mode as usize)).small().ghost().label(label)
                            .selected(self.layout.terminal_link_click == mode)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.layout.terminal_link_click = mode;
                                this.apply_terminal_preferences(cx);
                            }))
                    }))))
                .child(setting_row(cx, crate::i18n::message!(language, "terminalClipboard"), crate::i18n::message!(language, "terminalClipboardHelp"))
                    .child(choice(language, "terminal-osc52", self.layout.terminal_clipboard_writes)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.layout.terminal_clipboard_writes = !this.layout.terminal_clipboard_writes;
                            this.apply_terminal_preferences(cx);
                        }))))
                .child(self.terminal_snippets(cx))
                .into_any_element(),
            SettingsPage::Shortcuts => section(translate(language, "keyboard", None))
                .children(
                    [
                        ("toggleSettings", "Ctrl + ,"),
                        ("searchAgents", "Ctrl + K"),
                        ("toggleSidebar", "Ctrl + B"),
                        ("closeTab", "Ctrl + Shift + W"),
                        ("searchTerminal", "Ctrl + F"),
                        ("splitTerminalRight", "Ctrl + Shift + D"),
                        ("splitTerminalBelow", "Alt + Shift + D"),
                        ("switchTerminalFocus", "Ctrl + Shift + J"),
                        ("toggleTerminalExpansion", "Ctrl + Shift + M"),
                        ("createWorkspace", "Ctrl + N"),
                        ("previousWorkspace", "Ctrl + Shift + ↑"),
                        ("nextWorkspace", "Ctrl + Shift + ↓"),
                    ]
                    .into_iter()
                    .map(|(label, binding)| {
                        let binding = binding.split(" + ").map(|key| match key {
                            "Shift" => translate(language, "keyboardShift", None),
                            _ => key.to_owned(),
                        }).collect::<Vec<_>>().join(" + ");
                        setting_row(cx, translate(language, label, None), "")
                            .child(div().text_sm().text_color(rgb(colors(cx).muted)).child(binding))
                    }),
                )
                .into_any_element(),
            SettingsPage::Updates => self.updates_view(cx).into_any_element(),
            SettingsPage::Diagnostics => section(crate::i18n::message!(language, "environment"))
                .child(setting_row(cx, crate::i18n::message!(language, "angelosVersion"), env!("CARGO_PKG_VERSION")))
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
                            language, "xdgLogLocation",
                            path = "$XDG_DATA_HOME/angelos/logs",
                            fallback = "~/.local/share/angelos/logs"
                        )
                    },
                ))
                .into_any_element(),
        }
    }

    fn updates_view(&self, cx: &Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let (message, color) = match &self.update_check {
            UpdateCheck::Ready => (
                crate::i18n::message!(language, "updatesHelp"),
                colors(cx).muted,
            ),
            UpdateCheck::Checking => (
                crate::i18n::message!(language, "checkingGitHub"),
                colors(cx).muted,
            ),
            UpdateCheck::Current => (
                crate::i18n::message!(language, "upToDate"),
                colors(cx).muted,
            ),
            UpdateCheck::Available(release) => (
                crate::i18n::message!(
                    language,
                    "versionAvailable",
                    version = release.tag_name.as_str()
                ),
                colors(cx).text,
            ),
            UpdateCheck::Failed(error) => (
                crate::i18n::translate(language, error, None),
                colors(cx).error,
            ),
        };
        let checking = matches!(self.update_check, UpdateCheck::Checking)
            || !matches!(self.update_transfer, updates::Transfer::Idle);
        let can_download = matches!((&self.update_check, self.update_target),
            (UpdateCheck::Available(release), Some(target)) if release.package(target).is_some());
        let action = match &self.update_transfer {
            updates::Transfer::Idle if can_download => Some(
                crate::ui::action_button("download-update")
                    .primary()
                    .label(translate(language, "updateDownload", None))
                    .on_click(cx.listener(|this, _, window, cx| this.download_update(window, cx)))
                    .into_any_element(),
            ),
            updates::Transfer::Downloading(progress) => {
                use std::sync::atomic::Ordering;
                let progress = progress.clone();
                let percent =
                    (progress.received.load(Ordering::Relaxed) * 100 / progress.total).min(100);
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(crate::i18n::message!(
                            language,
                            "updateDownloading",
                            percent = percent
                        ))
                        .child(
                            crate::ui::action_button("cancel-update-download")
                                .small()
                                .label(translate(language, "cancel", None))
                                .disabled(progress.cancelled.load(Ordering::Relaxed))
                                .on_click(move |_, window, _| {
                                    progress.cancelled.store(true, Ordering::Relaxed);
                                    window.refresh();
                                }),
                        )
                        .into_any_element(),
                )
            }
            updates::Transfer::Ready(_) => Some(
                crate::ui::action_button("install-update")
                    .primary()
                    .label(translate(language, "updateInstall", None))
                    .on_click(cx.listener(|this, _, window, cx| this.install_update(window, cx)))
                    .into_any_element(),
            ),
            updates::Transfer::Installing => Some(
                div()
                    .child(translate(language, "updateInstalling", None))
                    .into_any_element(),
            ),
            _ => None,
        };
        section(crate::i18n::message!(language, "angelosUpdates"))
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "installedVersion"),
                    updates::INSTALLED,
                )
                .child(
                    crate::ui::action_button("check-for-updates")
                        .label(crate::i18n::message!(language, "checkForUpdates"))
                        .small()
                        .disabled(checking)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.check_updates(UpdateCheckSource::Settings, window, cx)
                        })),
                ),
            )
            .child(
                div()
                    .p(spacing::PANEL_INSET)
                    .text_sm()
                    .text_color(rgb(color))
                    .child(message),
            )
            .when_some(self.update_feedback, |section, error| {
                section.child(
                    div()
                        .text_sm()
                        .text_color(rgb(colors(cx).error))
                        .child(translate(language, error, None)),
                )
            })
            .when_some(
                match &self.update_check {
                    UpdateCheck::Available(release) => Some(release.notes_url()),
                    _ => None,
                },
                |section, url| {
                    section.child(
                        div()
                            .p(spacing::PANEL_INSET)
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .children(action)
                            .child(
                                crate::ui::action_button("open-update-release")
                                    .label(crate::i18n::message!(language, "viewRelease"))
                                    .small()
                                    .on_click(move |_, _, cx| cx.open_url(&url)),
                            ),
                    )
                },
            )
    }
}

pub(crate) fn theme_card(id: impl Into<ElementId>, name: String, preview: Div, selected: bool) -> Button {
    crate::ui::action_button(id)
        .ghost()
        .selected(selected)
        .h_auto()
        .p_2()
        .accessibility_label(name.clone())
        .tooltip(name.clone())
        .child(div().flex().flex_col().items_center().gap_2().w_24()
            .child(preview)
            .child(div().w_full().text_center().truncate().text_sm().child(name)))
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
        .child(div().w_6().h_full().border_r_1().border_color(rgb(colors.border)).bg(rgb(colors.chrome)))
        .child(div().flex_1().flex().flex_col().gap_1().p_1()
            .child(div().w_8().h_2().rounded_sm().bg(rgb(colors.selected)))
            .child(div().flex_1().rounded_sm().bg(rgb(colors.surface)).p_1()
                .child(div().w_6().h(px(2.)).rounded_full().bg(rgb(colors.text)))))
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
            row.child(div().flex().items_center().justify_center().size(rems(1.)).child(
                Icon::default().path(LucideIcon::Globe.asset_path()).size(px(14.)).text_color(rgb(colors(cx).muted)),
            ))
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
                    button.accessibility_label(step_down)
                        .flex().items_center().justify_center().min_w_6().h_full()
                        .cursor_pointer()
                        .hover(|button| button.bg(rgb(colors.border)))
                        .child(gpui_icons::lucide(LucideIcon::Minus).size(px(12.)).text_color(rgb(colors.text)))
                })
                .input(Input::new(input).small().appearance(false).h_full()
                    .text_align(TextAlign::Center)
                    .suffix(div().text_xs().text_color(rgb(colors.muted)).child("%")))
                .increment_button(move |button| {
                    button.accessibility_label(step_up)
                        .flex().items_center().justify_center().min_w_6().h_full()
                        .cursor_pointer()
                        .hover(|button| button.bg(rgb(colors.border)))
                        .child(gpui_icons::lucide(LucideIcon::Plus).size(px(12.)).text_color(rgb(colors.text)))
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
                    row.child(div().text_xs().text_color(rgb(colors(cx).muted)).child(help))
                }),
        )
}

fn choice(language: Language, id: &'static str, enabled: bool) -> Button {
    crate::ui::action_button(id)
        .label(translate(language, if enabled { "enabled" } else { "disabled" }, None))
        .small()
        .ghost()
        .selected(enabled)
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
                    assert!(matches_settings_search(language, *page, keywords, "", &fold(&title)));
                    assert!(matches_settings_search(language, *page, keywords, "", &fold(&terms)));
                }
            }
        }
        assert!(matches_settings_search(
            Language::French, SettingsPage::Diagnostics, "diagnosticSearch", "", "journaux",
        ));
        assert!(matches_settings_search(
            Language::Spanish, SettingsPage::Appearance, "appearanceSearch", "", "idioma",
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

fn navigation_button(cx: &App, id: &'static str, icon: LucideIcon, label: impl Into<SharedString>) -> Button {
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

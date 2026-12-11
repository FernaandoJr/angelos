use gpui_icons::LucideIcon;
use gpui_kit::component::{
    Disableable, Selectable, Sizable,
    button::{Button, ButtonVariants},
    input::Input,
};
use gpui_kit::{prelude::FluentBuilder, *};

use crate::{
    accounts::UsageDisplay,
    theme::{BORDER, CANVAS, CHROME, ERROR, MUTED, SURFACE, TEXT},
    updates::{self, UpdateCheck},
    workspace::{ShowAccounts, Workspace},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsPage {
    General,
    Providers,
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
            Self::General => "Geral",
            Self::Providers => "Provedores",
            Self::Appearance => "Aparência",
            Self::Shortcuts => "Atalhos",
            Self::Terminal => "Terminal",
            Self::History => "Conversas",
            Self::Notifications => "Notificações",
            Self::Updates => "Atualizações",
            Self::Diagnostics => "Diagnóstico",
        }
    }
}

const GROUPS: &[(&str, &[(SettingsPage, LucideIcon, &str)])] = &[
    (
        "Agentes",
        &[(
            SettingsPage::Providers,
            LucideIcon::Plug,
            "codex contas login navegador perfil renomear autenticação",
        )],
    ),
    (
        "Aplicativo",
        &[
            (
                SettingsPage::General,
                LucideIcon::SlidersHorizontal,
                "inicialização restaurar abas fixadas comportamento",
            ),
            (
                SettingsPage::Appearance,
                LucideIcon::Palette,
                "rodapé barra de uso porcentagem restante usado",
            ),
            (
                SettingsPage::Shortcuts,
                LucideIcon::Keyboard,
                "teclado fechar aba buscar configurações",
            ),
            (
                SettingsPage::History,
                LucideIcon::Search,
                "histórico sessão buscar conversa retomar",
            ),
            (
                SettingsPage::Terminal,
                LucideIcon::Terminal,
                "shell fonte tamanho powershell cmd bash",
            ),
            (
                SettingsPage::Notifications,
                LucideIcon::Bell,
                "avisos mcp conclusão falha delegação",
            ),
            (
                SettingsPage::Updates,
                LucideIcon::RefreshCw,
                "update versão verificar github release changelog",
            ),
            (
                SettingsPage::Diagnostics,
                LucideIcon::Activity,
                "logs versão mcp servidor ferramentas delegação",
            ),
        ],
    ),
];

fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|ch| match ch {
            'á' | 'à' | 'ã' | 'â' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'õ' | 'ô' => 'o',
            'ú' => 'u',
            'ç' => 'c',
            _ => ch,
        })
        .collect()
}

impl Workspace {
    pub(crate) fn settings_view(&self, page: SettingsPage, cx: &Context<Self>) -> impl IntoElement {
        let query = fold(self.settings_search.read(cx).value().trim());
        let groups = GROUPS
            .iter()
            .filter_map(|(heading, entries)| {
                let rows: Vec<_> = entries
                    .iter()
                    .filter(|(item, _, keywords)| {
                        let haystack = fold(&format!("{} {keywords}", item.title()));
                        query.split_whitespace().all(|word| haystack.contains(word))
                    })
                    .map(|(item, icon, _)| {
                        let item = *item;
                        navigation_button(item.title(), *icon, item.title())
                            .selected(item == page)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if item == SettingsPage::History {
                                    this.load_history(window, cx);
                                }
                                this.settings_page = Some(item);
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
                                .px_2()
                                .pt_2()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child(*heading),
                        )
                        .children(rows)
                })
            })
            .collect::<Vec<_>>();
        div()
            .key_context("AngelosSettings")
            .on_action(cx.listener(|this, _: &ShowAccounts, window, cx| this.settings(window, cx)))
            .flex()
            .size_full()
            .bg(rgb(CANVAS))
            .child(
                div()
                    .w(relative(0.27))
                    .min_w(px(140.))
                    .max_w(px(224.))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .p_2()
                    .gap_2()
                    .bg(rgb(CHROME))
                    .border_r_1()
                    .border_color(rgb(BORDER))
                    .child(
                        navigation_button("settings-back", LucideIcon::ArrowLeft, "Voltar ao app")
                            .on_click(cx.listener(|this, _, window, cx| this.settings(window, cx))),
                    )
                    .child(Input::new(&self.settings_search))
                    .child(
                        div()
                            .id("settings-nav")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .when(groups.is_empty(), |nav| {
                                nav.child(
                                    div()
                                        .px_2()
                                        .text_sm()
                                        .text_color(rgb(MUTED))
                                        .child("Nenhum resultado"),
                                )
                            })
                            .children(groups),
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
                            .px_4()
                            .h(px(42.))
                            .border_b_1()
                            .border_color(rgb(BORDER))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(MUTED))
                                    .child(format!("Configurações  /  {}", page.title())),
                            )
                            .child(
                                crate::ui::icon_control(
                                    "settings-close",
                                    LucideIcon::X,
                                    "Fechar configurações",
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
                                    .max_w(px(700.))
                                    .mx_auto()
                                    .p_4()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .children(self.error.iter().map(|error| {
                                        div()
                                            .text_color(rgb(crate::theme::ERROR))
                                            .child(error.clone())
                                    }))
                                    .child(self.settings_content(page, cx)),
                            ),
                    ),
            )
    }

    fn history_view(&self, cx: &Context<Self>) -> impl IntoElement {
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
                        section("Perfil")
                            .child(div().text_sm().child(account.name.clone()))
                            .children(entries.into_iter().map(|entry| {
                                let id = id.clone();
                                let thread = entry.id.clone();
                                crate::ui::action_button(SharedString::from(format!(
                                    "history:{id}:{thread}"
                                )))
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
                        .text_color(rgb(crate::theme::ERROR))
                        .child(format!("{} · {error}", account.name))
                        .into_any_element(),
                })
            })
            .collect::<Vec<_>>();
        section("Histórico local")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.history_search)),
                    )
                    .child(
                        crate::ui::action_button("history-reload")
                            .label("Atualizar")
                            .ghost()
                            .small()
                            .on_click(
                                cx.listener(|this, _, window, cx| this.load_history(window, cx)),
                            ),
                    ),
            )
            .when(self.history_loading, |body| {
                body.child(div().text_sm().child("Lendo conversas…"))
            })
            .when(!self.history_loading && matches == 0, |body| {
                body.child(
                    div()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child("Nenhuma conversa encontrada."),
                )
            })
            .children(rows)
    }

    fn settings_content(&self, page: SettingsPage, cx: &Context<Self>) -> AnyElement {
        match page {
            SettingsPage::Providers => self.accounts_view(cx).into_any_element(),
            SettingsPage::History => self.history_view(cx).into_any_element(),
            SettingsPage::Notifications => section("Delegações")
                .child(
                    setting_row(
                        "Delegação concluída",
                        "Exibir um aviso no Angelos quando o MCP receber a resposta.",
                    )
                    .child(
                        choice(
                            "notify-delegation-success",
                            self.layout.notify_delegation_success,
                        )
                        .accessibility_label("Avisar delegação concluída")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.layout.notify_delegation_success =
                                !this.layout.notify_delegation_success;
                            this.persist(cx);
                        })),
                    ),
                )
                .child(
                    setting_row(
                        "Falha de delegação",
                        "Exibir um aviso no Angelos quando a chamada falhar.",
                    )
                    .child(
                        choice(
                            "notify-delegation-failure",
                            self.layout.notify_delegation_failure,
                        )
                        .accessibility_label("Avisar falha de delegação")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.layout.notify_delegation_failure =
                                !this.layout.notify_delegation_failure;
                            this.persist(cx);
                        })),
                    ),
                )
                .child(
                    setting_row(
                        "Aprovação pendente",
                        "Exibir um aviso quando o Codex pedir uma decisão no terminal.",
                    )
                    .child(
                        choice("notify-approval", self.layout.notify_approval_pending)
                            .accessibility_label("Avisar aprovação pendente")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.layout.notify_approval_pending =
                                    !this.layout.notify_approval_pending;
                                this.persist(cx);
                            })),
                    ),
                )
                .into_any_element(),
            SettingsPage::General => section("Inicialização")
                .child(
                    setting_row(
                        "Restaurar abas abertas",
                        "As abas fixadas voltam ao iniciar.",
                    )
                    .child(
                        choice("resume-tabs", !self.layout.start_without_unpinned_tabs).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.layout.start_without_unpinned_tabs =
                                    !this.layout.start_without_unpinned_tabs;
                                this.persist(cx);
                            }),
                        ),
                    ),
                )
                .into_any_element(),
            SettingsPage::Appearance => section("Barra de status")
                .child(
                    setting_row("Indicador de uso", "Mostrar os limites do Codex no rodapé.")
                        .child(
                            choice("toggle-status-usage", !self.layout.hide_usage_bar).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.layout.hide_usage_bar = !this.layout.hide_usage_bar;
                                    this.persist(cx);
                                }),
                            ),
                        ),
                )
                .child(
                    setting_row(
                        "Percentual de uso",
                        "Escolha como apresentar o limite do Codex.",
                    )
                    .child(
                        div().flex().gap_1().children(
                            [
                                ("Restante", UsageDisplay::Remaining),
                                ("Usado", UsageDisplay::Used),
                            ]
                            .into_iter()
                            .map(|(label, mode)| {
                                crate::ui::action_button(label)
                                    .label(label)
                                    .ghost()
                                    .small()
                                    .selected(self.layout.usage_display == mode)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.layout.usage_display = mode;
                                        this.persist(cx);
                                    }))
                            }),
                        ),
                    ),
                )
                .into_any_element(),
            SettingsPage::Terminal => section("Terminal")
                .when(cfg!(windows), |section| section.child(
                    setting_row("Shell padrão", "Usado ao abrir um terminal avulso.").child(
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
                ))
                .child(
                    setting_row(
                        "Tamanho da fonte",
                        "Aplica a alteração aos terminais abertos.",
                    )
                    .child(
                        div().flex().gap_1().children(
                            [
                                ("Padrão", None),
                                ("12", Some(12)),
                                ("14", Some(14)),
                                ("16", Some(16)),
                                ("18", Some(18)),
                            ]
                            .into_iter()
                            .map(|(label, size)| {
                                crate::ui::action_button(label)
                                    .label(label)
                                    .small()
                                    .ghost()
                                    .selected(self.layout.terminal_font_size == size)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_terminal_size(size, cx)
                                    }))
                            }),
                        ),
                    ),
                )
                .into_any_element(),
            SettingsPage::Shortcuts => section("Teclado")
                .children(
                    [
                        ("Abrir ou fechar configurações", "Ctrl + ,"),
                        ("Buscar agentes", "Ctrl + K"),
                        ("Alternar barra lateral", "Ctrl + B"),
                        ("Fechar aba", "Ctrl + Shift + W"),
                    ]
                    .into_iter()
                    .map(|(label, binding)| {
                        setting_row(label, "")
                            .child(div().text_sm().text_color(rgb(MUTED)).child(binding))
                    }),
                )
                .into_any_element(),
            SettingsPage::Updates => self.updates_view(cx).into_any_element(),
            SettingsPage::Diagnostics => section("Ambiente")
                .child(setting_row("Versão do Angelos", env!("CARGO_PKG_VERSION")))
                .child(setting_row(
                    "MCP do Angelos",
                    "Descoberta de agentes, envio e fila de delegações nas sessões Codex.",
                ))
                .child(setting_row(
                    "Logs locais",
                    if cfg!(windows) {
                        "%LOCALAPPDATA% / Angelos / logs"
                    } else {
                        "$XDG_DATA_HOME/angelos/logs (padrão: ~/.local/share/angelos/logs)"
                    },
                ))
                .into_any_element(),
        }
    }

    fn updates_view(&self, cx: &Context<Self>) -> impl IntoElement {
        let (message, color) = match &self.update_check {
            UpdateCheck::Ready => (
                "Consulte a última versão estável publicada no GitHub.".into(),
                MUTED,
            ),
            UpdateCheck::Checking => ("Consultando o GitHub…".into(), MUTED),
            UpdateCheck::Current => ("Você está na versão mais recente.".into(), MUTED),
            UpdateCheck::Available(release) => {
                (format!("Versão {} disponível.", release.tag_name), TEXT)
            }
            UpdateCheck::Failed(error) => ((*error).into(), ERROR),
        };
        let checking = matches!(self.update_check, UpdateCheck::Checking);
        section("Atualizações do Angelos")
            .child(
                setting_row("Versão instalada", updates::INSTALLED).child(
                    crate::ui::action_button("check-for-updates")
                        .label("Verificar atualizações")
                        .small()
                        .disabled(checking)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.check_updates(false, window, cx)
                        })),
                ),
            )
            .child(
                div().px_3().py_2().text_sm().text_color(rgb(color)).child(message),
            )
            .when_some(
                match &self.update_check {
                    UpdateCheck::Available(release) => Some(release.notes_url()),
                    _ => None,
                },
                |section, url| {
                    section.child(
                        div().px_3().pb_2().child(
                            crate::ui::action_button("open-update-release")
                                .label("Ver release")
                                .small()
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        ),
                    )
                },
            )
    }
}

fn section(title: &'static str) -> Div {
    div().flex().flex_col().gap_1().child(
        div()
            .mb_2()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child(title),
    )
}

fn setting_row(title: &'static str, help: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(SURFACE))
        .text_color(rgb(TEXT))
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().child(title))
                .when(!help.is_empty(), |row| {
                    row.child(div().text_xs().text_color(rgb(MUTED)).child(help))
                }),
        )
}

fn choice(id: &'static str, enabled: bool) -> Button {
    crate::ui::action_button(id)
        .label(if enabled { "Ativado" } else { "Desativado" })
        .small()
        .ghost()
        .selected(enabled)
}

#[cfg(test)]
mod tests {
    #[test]
    fn accent_free_search_matches_portuguese_settings() {
        assert_eq!(
            super::fold("Configurações e Aparência"),
            "configuracoes e aparencia"
        );
    }
}

fn navigation_button(id: &'static str, icon: LucideIcon, label: &'static str) -> Button {
    crate::ui::action_button(id)
        .ghost()
        .small()
        .w_full()
        .accessibility_label(label)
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
                        .text_color(rgb(MUTED)),
                )
                .child(div().min_w_0().truncate().child(label)),
        )
}

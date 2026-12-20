use super::*;

impl Workspace {
    pub(super) fn tab_bar(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        const TAB_GROUP: &str = "session-tab";
        const TITLE_WIDTH: Rems = rems(10.);
        let font = window.text_style().font();
        let font_size = rems(0.875).to_pixels(window.rem_size());
        let title_width = TITLE_WIDTH.to_pixels(window.rem_size());
        div()
            .id("session-tabs")
            .h_full()
            .flex_1()
            .w(px(0.))
            .min_w_0()
            .overflow_x_scroll()
            .flex()
            .items_center()
            .gap_1()
            .pr_2()
            .py(px(4.))
            .bg(rgb(colors(cx).chrome))
            .children(self.visible_tabs().filter_map(|tab| {
                let (id, name, account) = match tab {
                    Tab::ProjectChat { project, chat } => {
                        let account = self.project_chat_account(*project, *chat)?;
                        let name = match self.project_agents.get(chat) {
                            Some(AgentState::Ready {
                                conversation_title: Some(title),
                                ..
                            }) => title.trim().to_owned(),
                            _ => account.name.clone(),
                        };
                        (format!("project-chat-{chat}"), name, Some(account))
                    }
                    Tab::Terminal(id) => (
                        id.to_string(),
                        self.terminals
                            .iter()
                            .find(|row| row.0 == *id)?
                            .1
                            .localized(language),
                        None,
                    ),
                };
                let id = SharedString::from(id);
                let selected = self.active.as_ref() == Some(tab);
                let select = tab.clone();
                let close = tab.clone();
                let mut title = String::with_capacity(name.len());
                for word in name.split_whitespace() {
                    if !title.is_empty() {
                        title.push(' ');
                    }
                    title.push_str(word);
                }
                let name = SharedString::from(title);
                let run = TextRun {
                    len: name.len(),
                    font: font.clone(),
                    color: rgb(colors(cx).text).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let runs = [run];
                let truncated = window
                    .text_system()
                    .shape_line(name.clone(), font_size, &runs, None)
                    .width
                    > title_width;
                let title = div()
                    .min_w_0()
                    .max_w(TITLE_WIDTH)
                    .truncate()
                    .child(name.clone());
                let label = match account {
                    Some(account) => provider_title(
                        cx,
                        &account.provider,
                        match tab {
                            Tab::ProjectChat { chat, .. } => self.project_chat_turn_status(*chat),
                            Tab::Terminal(_) => TurnStatus::Idle,
                        },
                        title,
                    ),
                    None => title,
                };
                let content = div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap_1()
                    .child(label)
                    .child(
                        div()
                            .id((ElementId::from("close-tab-action"), id.clone()))
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .when(!selected, |action| {
                                action
                                    .invisible()
                                    .group_hover(TAB_GROUP, |style| style.visible())
                            })
                            .child(
                                icon_control(
                                    (ElementId::from("close-tab"), id.clone()),
                                    LucideIcon::X,
                                    crate::i18n::message!(language, "closeTab"),
                                )
                                .custom(ButtonCustomVariant::new(cx))
                                .xsmall()
                                .tooltip(crate::i18n::message!(language, "closeTab"))
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.close(close.clone(), window, cx);
                                    },
                                )),
                            ),
                    );
                Some(
                    div().occlude().flex_shrink_0().child(
                        ListItem::new((ElementId::from("select-tab"), id))
                            .group(TAB_GROUP)
                            .accessibility_label(name.clone())
                            .when(truncated, |item| {
                                item.tooltip(move |window, cx| {
                                    Tooltip::new(name.clone()).build(window, cx)
                                })
                            })
                            .cursor_pointer()
                            .flex_shrink_0()
                            .h(px(26.))
                            .px(spacing::CONTROL_INSET)
                            .py_0()
                            .rounded_md()
                            .text_sm()
                            .line_height(rems(1.25))
                            .selected(selected)
                            .when(selected, |item| item.bg(rgb(colors(cx).selected)))
                            .child(content)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.activate(select.clone(), window, cx)
                            })),
                    ),
                )
            }))
            .child(
                div().occlude().flex_shrink_0().child(
                    icon_control(
                        "add-terminal",
                        LucideIcon::Plus,
                        crate::i18n::message!(language, "openTerminal"),
                    )
                    .tooltip(crate::i18n::message!(language, "openTerminal"))
                    .on_click(cx.listener(|this, _, window, cx| this.terminal_tab(window, cx))),
                ),
            )
    }
}

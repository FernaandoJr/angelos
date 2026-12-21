use super::{Input, Language, Workspace, fold, section};
use crate::theme::colors;
use gpui_kit::{
    component::{Disableable, Sizable, button::ButtonVariants},
    prelude::FluentBuilder,
    *,
};

impl Workspace {
    pub(super) fn history_view(&self, cx: &Context<Self>) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
        let query = fold(self.history_search.read(cx).value().trim());
        let terms: Vec<_> = query.split_whitespace().collect();
        let bindings = self.history_bindings();
        let mut matches = 0;
        let rows =
            self.history_rows()
                .filter_map(|(account, result)| {
                    Some(match result {
                        Ok(entries) => {
                            let name = fold(&account.name);
                            let entries: Vec<_> = entries
                                .iter()
                                .filter(|entry| {
                                    terms.iter().all(|term| {
                                        entry.search.contains(*term) || name.contains(*term)
                                    })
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
                                    let id = account.id.clone();
                                    let thread = entry.id.clone();
                                    let available = bindings
                                        .get(&(id.as_str(), thread.as_str()))
                                        .is_some_and(Option::is_some);
                                    crate::ui::action_button(SharedString::from(format!(
                                        "history:{id}:{thread}"
                                    )))
                                    .disabled(!available)
                                    .label(entry.title.clone())
                                    .ghost()
                                    .small()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_history(id.clone(), thread.clone(), window, cx)
                                    }))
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
                    .child(div().flex_1().min_w_0().child(
                        Input::new(&self.history_search).aria_label(crate::i18n::message!(
                            language,
                            "searchConversationOrProfile"
                        )),
                    ))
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
            .when(self.history_loading(), |body| {
                body.child(
                    div()
                        .text_sm()
                        .child(crate::i18n::message!(language, "readingConversations")),
                )
            })
            .when(!self.history_loading() && matches == 0, |body| {
                body.child(
                    div()
                        .text_sm()
                        .text_color(rgb(colors(cx).muted))
                        .child(crate::i18n::message!(language, "noConversations")),
                )
            })
            .children(rows)
    }
}

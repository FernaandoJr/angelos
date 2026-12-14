use crate::i18n::{Language, message};
use gpui_kit::{prelude::FluentBuilder, *};
use serde::Deserialize;

use crate::theme::colors;

#[derive(Deserialize)]
pub(crate) struct Turn {
    pub(crate) id: String,
    pub(crate) status: TurnStatus,
    pub(crate) items: Vec<Item>,
    pub(crate) error: Option<TurnError>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TurnStatus {
    Completed,
    InProgress,
    Interrupted,
    Failed,
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
pub(crate) struct TurnError {
    message: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum Item {
    UserMessage {
        content: Vec<Input>,
    },
    AgentMessage {
        text: String,
    },
    CommandExecution {
        command: String,
    },
    FileChange,
    McpToolCall {
        server: String,
        tool: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum Input {
    Text {
        text: String,
    },
    Image,
    LocalImage,
    #[serde(other)]
    Other,
}

pub struct Timeline {
    thread_id: String,
    turns: Vec<Turn>,
    next_cursor: Option<String>,
}

impl Timeline {
    pub(crate) fn new(thread_id: String, turns: Vec<Turn>, next_cursor: Option<String>) -> Self {
        Self {
            thread_id,
            turns,
            next_cursor,
        }
    }

    pub fn has_older(&self) -> bool {
        self.next_cursor.is_some()
    }

    pub fn older_request(&self) -> Option<(String, String)> {
        Some((self.thread_id.clone(), self.next_cursor.clone()?))
    }

    pub fn prepend(&mut self, mut older: Self) -> bool {
        if older.thread_id != self.thread_id {
            return false;
        }
        let existing: std::collections::HashSet<_> =
            self.turns.iter().map(|turn| turn.id.as_str()).collect();
        older
            .turns
            .retain(|turn| !existing.contains(turn.id.as_str()));
        older.turns.append(&mut self.turns);
        self.turns = older.turns;
        self.next_cursor = older.next_cursor;
        true
    }

    pub fn refresh(&mut self, mut latest: Self) {
        if self.thread_id == latest.thread_id
            && let Some(anchor) = latest.turns.first()
            && let Some(index) = self.turns.iter().position(|turn| turn.id == anchor.id)
            && index > 0
        {
            self.turns.truncate(index);
            self.turns.append(&mut latest.turns);
        } else {
            *self = latest;
        }
    }
}

fn message(cx: &App, label: impl Into<SharedString>, text: String, from_user: bool) -> Div {
    let copy = text.clone();
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p(crate::theme::spacing::PAGE_INSET)
        .rounded_md()
        .when(from_user, |card| card.bg(rgb(colors(cx).message)))
        .child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_size(crate::theme::ui_rem(12.))
                        .text_color(rgb(colors(cx).muted))
                        .child(label.into()),
                )
                .child(
                    crate::ui::icon_control(
                        "copy-message",
                        gpui_icons::LucideIcon::Copy,
                        "Copiar mensagem",
                    )
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                    }),
                ),
        )
        .child(
            div()
                .text_size(crate::theme::ui_rem(14.))
                .text_color(rgb(colors(cx).text))
                .child(text),
        )
}

fn activity(cx: &App, text: impl Into<SharedString>) -> Div {
    div()
        .px_4()
        .py_1()
        .text_size(crate::theme::ui_rem(12.))
        .text_color(rgb(colors(cx).muted))
        .child(text.into())
}

fn render_item(cx: &App, language: Language, item: &Item, agent_label: &SharedString) -> Option<Div> {
    match item {
        Item::UserMessage { content } => {
            let text = content
                .iter()
                .map(|input| match input {
                    Input::Text { text } => text.clone(),
                    Input::Image | Input::LocalImage => format!("[{}]", message!(language, "chatImage")),
                    Input::Other => format!("[{}]", message!(language, "chatAttachment")),
                })
                .collect::<Vec<_>>()
                .join("\n");
            Some(message(cx, message!(language, "chatRequest"), text, true))
        }
        Item::AgentMessage { text } => Some(message(cx, agent_label.clone(), text.clone(), false)),
        Item::CommandExecution { command } => Some(activity(cx, message!(language, "chatTerminalCommand", command = command.as_str()))),
        Item::FileChange => Some(activity(cx, message!(language, "chatFilesChanged"))),
        Item::McpToolCall { server, tool } => Some(activity(cx, format!("{server} · {tool}"))),
        Item::Other => None,
    }
}

pub fn render(cx: &App, language: Language, timeline: &Timeline, agent_label: SharedString) -> impl IntoElement {
    div()
        .w_full()
        .max_w(crate::theme::ui_rem(820.))
        .mx_auto()
        .p(crate::theme::spacing::PAGE_INSET)
        .flex()
        .flex_col()
        .gap_4()
        .when(timeline.turns.is_empty(), |body| {
            body.child(activity(cx, message!(language, "chatEmpty")))
        })
        .children(timeline.turns.iter().map(|turn| {
            let status = match turn.status {
                TurnStatus::InProgress => Some(message!(language, "chatInProgress")),
                TurnStatus::Interrupted => Some(message!(language, "chatTurnInterrupted")),
                TurnStatus::Failed => Some(message!(language, "chatTurnFailed")),
                TurnStatus::Completed | TurnStatus::Unknown => None,
            };
            div()
                .id(SharedString::from(turn.id.clone()))
                .flex()
                .flex_col()
                .gap_2()
                .children(turn.items.iter().enumerate().filter_map(|(index, item)| {
                    render_item(cx, language, item, &agent_label).map(|item| item.id(("chat-item", index)))
                }))
                .children(status.map(|status| activity(cx, status)))
                .children(
                    turn.error
                        .as_ref()
                        .map(|error| activity(cx, error.message.clone())),
                )
        }))
}

fn delegation(turn: &Turn) -> Option<(&str, &str)> {
    let text = turn.items.iter().find_map(|item| match item {
        Item::UserMessage { content } => content.iter().find_map(|input| match input {
            Input::Text { text } => Some(text.as_str()),
            _ => None,
        }),
        _ => None,
    })?;
    let (header, body) = text.split_once("\n\n")?;
    let sender = header
        .strip_prefix("Mensagem de ")?
        .strip_suffix(" pelo Angelos:")?;
    (!sender.is_empty() && !sender.contains('\n')).then_some((sender, body))
}

pub fn render_activity(cx: &App, language: Language, timeline: &Timeline, destination: &str) -> impl IntoElement {
    let mut calls = timeline
        .turns
        .iter()
        .rev()
        .filter_map(|turn| delegation(turn).map(|(sender, body)| (turn, sender, body)))
        .peekable();
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .when(calls.peek().is_none(), |panel| {
            panel.child(activity(cx, message!(language, "chatNoDelegations")))
        })
        .children(calls.map(|(turn, sender, body)| {
            let status = match turn.status {
                TurnStatus::Completed => message!(language, "chatCompleted"),
                TurnStatus::InProgress => message!(language, "chatInProgress"),
                TurnStatus::Failed => message!(language, "chatFailed"),
                TurnStatus::Interrupted => message!(language, "chatInterrupted"),
                TurnStatus::Unknown => message!(language, "chatStatusUnknown"),
            };
            let result = match turn.status {
                TurnStatus::Completed => turn.items.iter().rev().find_map(|item| match item {
                    Item::AgentMessage { text } => Some(text.as_str()),
                    _ => None,
                }),
                TurnStatus::Failed | TurnStatus::Interrupted => {
                    turn.error.as_ref().map(|error| error.message.as_str())
                }
                TurnStatus::InProgress | TurnStatus::Unknown => None,
            };
            div()
                .rounded_md()
                .bg(rgb(colors(cx).surface))
                .py_2()
                .child(activity(cx, format!("{sender} → {destination}")))
                .child(activity(cx, format!("{status} · {}", activity_excerpt(body))))
                .children(result.map(|text| activity(cx, activity_excerpt(text))))
        }))
}

fn activity_excerpt(text: &str) -> String {
    let mut characters = text.trim().chars();
    let mut excerpt = characters.by_ref().take(180).collect::<String>();
    if characters.next().is_some() {
        excerpt.push('…');
    }
    excerpt
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Item, Timeline, Turn, TurnStatus, delegation};

    #[test]
    fn older_history_cannot_be_merged_into_another_conversation() {
        let mut current = Timeline {
            thread_id: "current".into(),
            turns: vec![],
            next_cursor: Some("older-cursor".into()),
        };
        let older = Timeline {
            thread_id: "previous".into(),
            turns: vec![],
            next_cursor: None,
        };
        assert!(!current.prepend(older));
        assert!(current.has_older());
    }

    #[test]
    fn overlapping_page_preserves_the_latest_turn_state() {
        let to_turn = |id: &str, status| Turn {
            id: id.into(),
            status,
            items: vec![],
            error: None,
        };
        let mut current = Timeline {
            thread_id: "same".into(),
            turns: vec![to_turn("overlap", TurnStatus::Completed)],
            next_cursor: Some("cursor".into()),
        };
        let older = Timeline {
            thread_id: "same".into(),
            turns: vec![
                to_turn("older", TurnStatus::Completed),
                to_turn("overlap", TurnStatus::InProgress),
            ],
            next_cursor: None,
        };
        assert!(current.prepend(older));
        assert_eq!(current.turns.len(), 2);
        assert_eq!(current.turns[0].id, "older");
        assert!(matches!(current.turns[1].status, TurnStatus::Completed));
        assert!(!current.has_older());
    }

    #[test]
    fn refresh_preserves_the_loaded_prefix_and_updates_the_overlapping_turn() {
        let to_turn = |id: &str, status| Turn {
            id: id.into(),
            status,
            items: vec![],
            error: None,
        };
        let mut current = Timeline {
            thread_id: "same".into(),
            turns: vec![
                to_turn("loaded", TurnStatus::Completed),
                to_turn("overlap", TurnStatus::InProgress),
            ],
            next_cursor: Some("prior-cursor".into()),
        };
        current.refresh(Timeline {
            thread_id: "same".into(),
            turns: vec![
                to_turn("overlap", TurnStatus::Completed),
                to_turn("new", TurnStatus::InProgress),
            ],
            next_cursor: Some("latest-cursor".into()),
        });
        let ids: Vec<_> = current.turns.iter().map(|turn| turn.id.as_str()).collect();
        assert_eq!(ids, ["loaded", "overlap", "new"]);
        assert!(matches!(current.turns[1].status, TurnStatus::Completed));
        assert_eq!(current.next_cursor.as_deref(), Some("prior-cursor"));

        current.refresh(Timeline {
            thread_id: "changed".into(),
            turns: vec![to_turn("other", TurnStatus::Completed)],
            next_cursor: None,
        });
        assert_eq!(current.turns.len(), 1);
        assert_eq!(current.turns[0].id, "other");
        assert!(!current.has_older());
    }

    #[test]
    fn protocol_history_preserves_messages_and_unknown_item_types() {
        let turn: Turn = serde_json::from_value(json!({
                "id": "turn1",
                "status": "completed",
                "items": [
                    {"id": "a", "type": "userMessage", "content": [
                        {"type": "text", "text": "Mensagem de conta2 pelo Angelos:\n\nLeia o README"}
                    ]},
                    {"id": "b", "type": "futureItem"},
                    {"id": "c", "type": "agentMessage", "text": "Resposta"}
                ]
        }))
        .unwrap();
        assert!(matches!(turn.items[0], Item::UserMessage { .. }));
        assert!(matches!(turn.items[1], Item::Other));
        assert!(matches!(turn.items[2], Item::AgentMessage { .. }));
        assert_eq!(delegation(&turn), Some(("conta2", "Leia o README")));
    }
}

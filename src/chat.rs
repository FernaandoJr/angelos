use std::{io, path::Path};

use gpui_kit::{prelude::FluentBuilder, *};
use serde::Deserialize;

use crate::theme::{MESSAGE, MUTED, SURFACE, TEXT};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    data: Vec<Turn>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
struct Turn {
    id: String,
    status: TurnStatus,
    items: Vec<Item>,
    error: Option<TurnError>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum TurnStatus {
    Completed,
    InProgress,
    Interrupted,
    Failed,
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
struct TurnError {
    message: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Item {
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
enum Input {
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

/// Builds a timeline from turns in the app-server's JSON shape, oldest first.
/// Providers without an app-server use it to feed the activity view.
pub fn timeline_from_turns(
    thread_id: String,
    turns: Vec<serde_json::Value>,
) -> io::Result<Timeline> {
    let page: Page = serde_json::from_value(serde_json::json!({
        "data": turns,
        "nextCursor": null,
    }))?;
    Ok(Timeline {
        thread_id,
        turns: page.data,
        next_cursor: None,
    })
}

pub fn load(home: &Path) -> io::Result<Timeline> {
    load_page(home, None)
}

pub fn load_older(home: &Path, thread_id: &str, cursor: &str) -> io::Result<Timeline> {
    load_page(home, Some((thread_id, cursor)))
}

fn load_page(home: &Path, cursor: Option<(&str, &str)>) -> io::Result<Timeline> {
    let (thread_id, response) = crate::live::chat_page(home, cursor)?;
    let mut page: Page = serde_json::from_value(response)?;
    page.data.reverse();
    Ok(Timeline {
        thread_id,
        turns: page.data,
        next_cursor: page.next_cursor,
    })
}

fn message(label: &'static str, text: String, from_user: bool) -> Div {
    let copy = text.clone();
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p(crate::theme::spacing::PAGE_INSET)
        .rounded_md()
        .when(from_user, |card| card.bg(rgb(MESSAGE)))
        .child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_size(crate::theme::ui_rem(12.))
                        .text_color(rgb(MUTED))
                        .child(label),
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
                .text_color(rgb(TEXT))
                .child(text),
        )
}

fn activity(text: impl Into<SharedString>) -> Div {
    div()
        .px_4()
        .py_1()
        .text_size(crate::theme::ui_rem(12.))
        .text_color(rgb(MUTED))
        .child(text.into())
}

fn render_item(item: &Item, agent_label: &'static str) -> Option<Div> {
    match item {
        Item::UserMessage { content } => {
            let text = content
                .iter()
                .map(|input| match input {
                    Input::Text { text } => text.as_str(),
                    Input::Image | Input::LocalImage => "[Imagem]",
                    Input::Other => "[Anexo]",
                })
                .collect::<Vec<_>>()
                .join("\n");
            Some(message("Pedido", text, true))
        }
        Item::AgentMessage { text } => Some(message(agent_label, text.clone(), false)),
        Item::CommandExecution { command } => Some(activity(format!("Terminal · {command}"))),
        Item::FileChange => Some(activity("Arquivos alterados")),
        Item::McpToolCall { server, tool } => Some(activity(format!("{server} · {tool}"))),
        Item::Other => None,
    }
}

pub fn render(timeline: &Timeline, agent_label: &'static str) -> impl IntoElement {
    div()
        .w_full()
        .max_w(crate::theme::ui_rem(820.))
        .mx_auto()
        .p(crate::theme::spacing::PAGE_INSET)
        .flex()
        .flex_col()
        .gap_4()
        .when(timeline.turns.is_empty(), |body| {
            body.child(activity("Esta conversa ainda não tem mensagens."))
        })
        .children(timeline.turns.iter().map(|turn| {
            let status = match turn.status {
                TurnStatus::InProgress => Some("Em andamento"),
                TurnStatus::Interrupted => Some("Turno interrompido"),
                TurnStatus::Failed => Some("Falha no turno"),
                TurnStatus::Completed | TurnStatus::Unknown => None,
            };
            div()
                .id(SharedString::from(turn.id.clone()))
                .flex()
                .flex_col()
                .gap_2()
                .children(turn.items.iter().enumerate().filter_map(|(index, item)| {
                    render_item(item, agent_label).map(|item| item.id(("chat-item", index)))
                }))
                .children(status.map(activity))
                .children(
                    turn.error
                        .as_ref()
                        .map(|error| activity(error.message.clone())),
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

pub fn render_activity(timeline: &Timeline, destination: &str) -> impl IntoElement {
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
            panel.child(activity("Nenhuma delegação no histórico carregado."))
        })
        .children(calls.map(|(turn, sender, body)| {
            let status = match turn.status {
                TurnStatus::Completed => "Concluído",
                TurnStatus::InProgress => "Em andamento",
                TurnStatus::Failed => "Falhou",
                TurnStatus::Interrupted => "Interrompido",
                TurnStatus::Unknown => "Estado indisponível",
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
                .bg(rgb(SURFACE))
                .py_2()
                .child(activity(format!("{sender} → {destination}")))
                .child(activity(format!("{status} · {}", activity_excerpt(body))))
                .children(result.map(|text| activity(activity_excerpt(text))))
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

    use super::{Item, Page, Timeline, Turn, TurnStatus, delegation};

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
        let page: Page = serde_json::from_value(json!({
            "data": [{
                "id": "turn1",
                "status": "completed",
                "items": [
                    {"id": "a", "type": "userMessage", "content": [
                        {"type": "text", "text": "Mensagem de conta2 pelo Angelos:\n\nLeia o README"}
                    ]},
                    {"id": "b", "type": "futureItem"},
                    {"id": "c", "type": "agentMessage", "text": "Resposta"}
                ]
            }],
            "nextCursor": null
        }))
        .unwrap();
        assert!(matches!(page.data[0].items[0], Item::UserMessage { .. }));
        assert!(matches!(page.data[0].items[1], Item::Other));
        assert!(matches!(page.data[0].items[2], Item::AgentMessage { .. }));
        assert_eq!(delegation(&page.data[0]), Some(("conta2", "Leia o README")));
    }
}

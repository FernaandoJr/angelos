use std::{collections::VecDeque, io, path::Path, time::SystemTime};

use sha2::{Digest, Sha256};

const MAX_REQUEST_BYTES: usize = 8 * 1024;
const MAX_REPLY_CHARS: usize = 3000;
const MAX_SEEN: usize = 512;
const LIVE_SECONDS: i64 = 120;

pub(super) fn unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_secs()).ok())
        .unwrap_or_default()
}

pub(super) fn command(text: &str, timestamp: i64, ready_since: i64, now: i64) -> Option<&str> {
    if ready_since <= 0
        || timestamp <= ready_since
        || !(0..=LIVE_SECONDS).contains(&now.saturating_sub(timestamp))
        || text.len() > MAX_REQUEST_BYTES
    {
        return None;
    }
    let body = text.strip_prefix("/angelos")?;
    if !body.starts_with(char::is_whitespace) {
        return None;
    }
    let body = body.trim();
    (!body.is_empty()).then_some(body)
}

pub(super) fn reply_text(messages: &[String]) -> Option<String> {
    let mut reply = String::from("Angelos\n\n");
    let mut text = messages
        .iter()
        .map(|message| message.trim())
        .filter(|message| !message.is_empty())
        .flat_map(|message| "\n\n".chars().chain(message.chars()))
        .skip(2);
    reply.extend(text.by_ref().take(MAX_REPLY_CHARS));
    if text.next().is_some() {
        reply.push('…');
    }
    (reply.len() > "Angelos\n\n".len()).then_some(reply)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Entry {
    id: [u8; 32],
    expires: i64,
}

#[derive(Default)]
pub(super) struct Seen(VecDeque<Entry>);

impl Seen {
    pub(super) fn load(path: &Path) -> io::Result<Self> {
        match std::fs::read(path) {
            Ok(bytes) => {
                if bytes.len() > MAX_SEEN * 192 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid WhatsApp replay state",
                    ));
                }
                let entries: VecDeque<Entry> = serde_json::from_slice(&bytes)?;
                if entries.len() > MAX_SEEN {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "too many WhatsApp replay entries",
                    ));
                }
                Ok(Self(entries))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    /// Reserve before dispatch. A crash may consume a request, but replay must
    /// never submit another turn after an ambiguous provider result.
    pub(super) fn remember(&mut self, path: &Path, id: &str, now: i64) -> io::Result<bool> {
        if id.is_empty() || id.len() > 128 {
            return Ok(false);
        }
        let digest = Sha256::digest(id.as_bytes()).into();
        self.0.retain(|entry| entry.expires >= now);
        if self.0.iter().any(|entry| entry.id == digest) || self.0.len() == MAX_SEEN {
            return Ok(false);
        }
        self.0.push_back(Entry {
            id: digest,
            expires: now.saturating_add(LIVE_SECONDS),
        });
        if let Err(error) = crate::accounts::write_json_atomic(path, &self.0) {
            self.0.pop_back();
            return Err(error);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_explicit_live_text_and_rejects_command_lookalikes() {
        assert_eq!(
            command("/angelos\n  ação 🦀  ", 101, 100, 102),
            Some("ação 🦀")
        );
        for text in [
            "nota",
            " /angelos note",
            "/angelos",
            "/angelos \n ",
            "/angelos2 note",
            "Angelos\n\n/angelos reply",
        ] {
            assert_eq!(command(text, 101, 100, 102), None, "{text:?}");
        }
        assert_eq!(command("/angelos old", 100, 100, 102), None);
        assert_eq!(command("/angelos future", 103, 100, 102), None);
        assert_eq!(command("/angelos delayed", 101, 100, 222), None);
        assert_eq!(
            command(
                &format!("/angelos {}", "x".repeat(MAX_REQUEST_BYTES)),
                101,
                100,
                102
            ),
            None
        );
    }

    #[test]
    fn reply_stays_one_message_and_cannot_match_the_command() {
        assert!(reply_text(&["".into(), " \n".into()]).is_none());
        assert_eq!(
            reply_text(&[" one ".into(), "".into(), "two".into()]).as_deref(),
            Some("Angelos\n\none\n\ntwo")
        );
        let reply = reply_text(&[format!("/angelos {}", "🦀".repeat(4000))]).unwrap();
        assert!(reply.ends_with('…'));
        assert_eq!(command(&reply, 102, 100, 103), None);
    }

    #[test]
    fn dedup_survives_restart_and_reservation_failure_does_not_consume_message() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("seen");
        let mut seen = Seen::load(&path)?;
        assert!(
            seen.remember(&fixture.path().join("missing/seen"), "message-1", 10)
                .is_err()
        );
        assert!(seen.remember(&path, "message-1", 10)?);
        let mut seen = Seen::load(&path)?;
        assert!(!seen.remember(&path, "message-1", 11)?);
        assert!(seen.remember(&path, "message-2", 11)?);
        assert!(seen.remember(&path, "message-1", 131)?);
        Ok(())
    }
}

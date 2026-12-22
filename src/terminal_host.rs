//! Versioned messages and bounded replay state shared by the desktop and the
//! future background terminal host.
//!
//! This module deliberately has no GPUI or process ownership code. Keeping the
//! protocol independent lets the host and desktop tests exercise reconnect and
//! replay behavior before PTY creation moves out of the desktop process.

use std::{collections::VecDeque, io};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub(crate) const PROTOCOL_VERSION: u16 = 1;

pub(crate) type SessionId = Uuid;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct SessionDescriptor {
    pub(crate) session_id: SessionId,
    pub(crate) profile_id: String,
    pub(crate) project_id: Option<Uuid>,
    pub(crate) chat_id: Option<Uuid>,
    pub(crate) working_directory: String,
    pub(crate) shell: String,
    pub(crate) rows: u16,
    pub(crate) columns: u16,
    pub(crate) host_generation: Uuid,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Request {
    HostStatus,
    ListSessions,
    CreateSession {
        descriptor: SessionDescriptor,
        startup_command: Option<String>,
    },
    AttachSession {
        session_id: SessionId,
        after_sequence: u64,
    },
    Input {
        session_id: SessionId,
        bytes: Vec<u8>,
    },
    Resize {
        session_id: SessionId,
        rows: u16,
        columns: u16,
    },
    CloseSession {
        session_id: SessionId,
    },
    ShutdownHost,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Event {
    HostReady {
        generation: Uuid,
    },
    Sessions {
        sessions: Vec<SessionDescriptor>,
    },
    SessionCreated {
        descriptor: SessionDescriptor,
    },
    SessionOutput {
        session_id: SessionId,
        sequence: u64,
        bytes: Vec<u8>,
    },
    SessionExit {
        session_id: SessionId,
        code: Option<i32>,
    },
    Error {
        code: ErrorCode,
        detail: String,
    },
    ShutdownAccepted,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ErrorCode {
    Unauthorized,
    UnsupportedVersion,
    InvalidRequest,
    UnknownSession,
    StaleGeneration,
    ReplayUnavailable,
    HostUnavailable,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct Envelope<T> {
    pub(crate) version: u16,
    pub(crate) request_id: Uuid,
    pub(crate) capability: String,
    pub(crate) body: T,
}

impl<T> Envelope<T> {
    pub(crate) fn new(capability: String, body: T) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            request_id: Uuid::new_v4(),
            capability,
            body,
        }
    }

    pub(crate) fn validate(&self, expected_capability: &str) -> io::Result<()> {
        if self.version != PROTOCOL_VERSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported protocol version",
            ));
        }
        if self.capability != expected_capability {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "unauthorized terminal host connection",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutputChunk {
    pub(crate) sequence: u64,
    pub(crate) bytes: Vec<u8>,
}

#[derive(Debug)]
pub(crate) struct ReplayBuffer {
    max_bytes: usize,
    max_lines: usize,
    bytes: usize,
    lines: usize,
    next_sequence: u64,
    chunks: VecDeque<OutputChunk>,
}

impl ReplayBuffer {
    pub(crate) fn new(max_bytes: usize, max_lines: usize) -> io::Result<Self> {
        if max_bytes == 0 || max_lines == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "replay limits must be positive",
            ));
        }
        Ok(Self {
            max_bytes,
            max_lines,
            bytes: 0,
            lines: 0,
            next_sequence: 0,
            chunks: VecDeque::new(),
        })
    }

    pub(crate) fn append(&mut self, bytes: &[u8]) -> Option<OutputChunk> {
        if bytes.is_empty() || bytes.len() > self.max_bytes {
            return None;
        }
        let chunk = OutputChunk {
            sequence: self.next_sequence,
            bytes: bytes.to_vec(),
        };
        self.next_sequence = self.next_sequence.saturating_add(1);
        self.bytes += chunk.bytes.len();
        self.lines += line_count(&chunk.bytes);
        self.chunks.push_back(chunk.clone());
        self.trim();
        Some(chunk)
    }

    pub(crate) fn after(&self, sequence: u64) -> Option<Vec<OutputChunk>> {
        let first = self.chunks.front()?.sequence;
        if sequence.saturating_add(1) < first {
            return None;
        }
        Some(
            self.chunks
                .iter()
                .filter(|chunk| chunk.sequence > sequence)
                .cloned()
                .collect(),
        )
    }

    fn trim(&mut self) {
        while self.bytes > self.max_bytes || self.lines > self.max_lines {
            let Some(chunk) = self.chunks.pop_front() else {
                break;
            };
            self.bytes -= chunk.bytes.len();
            self.lines -= line_count(&chunk.bytes);
        }
    }
}

fn line_count(bytes: &[u8]) -> usize {
    bytes.iter().filter(|byte| **byte == b'\n').count().max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_rejects_wrong_version_and_capability() {
        let mut envelope = Envelope::new("secret".into(), Request::HostStatus);
        assert!(envelope.validate("secret").is_ok());
        envelope.capability = "other".into();
        assert_eq!(
            envelope.validate("secret").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        envelope.capability = "secret".into();
        envelope.version += 1;
        assert_eq!(
            envelope.validate("secret").unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn envelope_round_trips_typed_requests_as_json() -> io::Result<()> {
        let envelope = Envelope::new(
            "secret".into(),
            Request::Resize {
                session_id: Uuid::new_v4(),
                rows: 32,
                columns: 120,
            },
        );
        let encoded = serde_json::to_vec(&envelope)?;
        let decoded: Envelope<Request> = serde_json::from_slice(&encoded)?;
        assert_eq!(decoded, envelope);
        Ok(())
    }

    #[test]
    fn replay_buffer_assigns_sequences_and_replays_recent_chunks() -> io::Result<()> {
        let mut replay = ReplayBuffer::new(8, 3)?;
        assert_eq!(replay.append(b"one\n").unwrap().sequence, 0);
        assert_eq!(replay.append(b"two\n").unwrap().sequence, 1);
        assert_eq!(replay.after(0).unwrap().len(), 1);
        assert_eq!(replay.after(1).unwrap().len(), 0);
        Ok(())
    }

    #[test]
    fn replay_buffer_reports_a_gap_after_old_output_is_trimmed() -> io::Result<()> {
        let mut replay = ReplayBuffer::new(5, 10)?;
        replay.append(b"one");
        replay.append(b"two");
        replay.append(b"three");
        assert!(replay.after(0).is_none());
        assert_eq!(replay.after(1).unwrap().len(), 1);
        Ok(())
    }

    #[test]
    fn replay_buffer_rejects_unbounded_configuration_and_chunks() {
        assert!(ReplayBuffer::new(0, 1).is_err());
        assert!(ReplayBuffer::new(1, 0).is_err());
        let mut replay = ReplayBuffer::new(2, 2).unwrap();
        assert!(replay.append(b"too large").is_none());
    }
}

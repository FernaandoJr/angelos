mod control;
mod route;

pub(crate) use control::{DelegationControl, State as DelegationState};
pub(crate) use route::{ProjectRoute, project_checkout};

use serde::Deserialize;
use std::{
    collections::HashMap,
    fs,
    io::{self, BufRead},
    path::Path,
};

#[derive(Default)]
pub(crate) struct Delegation {
    pub(crate) trace: String,
    pub(crate) recipient: Option<String>,
    pub(crate) outcome: Option<bool>,
    resolved_profile: bool,
    updated: u64,
    finished: Option<u64>,
}

#[derive(Deserialize)]
struct Event {
    unix_ms: u64,
    trace: String,
    event: String,
    fields: serde_json::Value,
}

fn load_since(directory: &Path, since: std::time::SystemTime) -> io::Result<Vec<Delegation>> {
    let files = match fs::read_dir(directory) {
        Ok(files) => files,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut records = Vec::new();
    for file in files {
        let file = file?;
        let name = file.file_name();
        if !name
            .to_str()
            .is_some_and(|name| name.starts_with("angelos-") && name.ends_with(".log"))
            || !file.file_type()?.is_file()
        {
            continue;
        }
        if file.metadata()?.modified()? < since {
            continue;
        }
        read_events(&file.path(), &mut records)?;
    }
    Ok(project(records))
}

fn read_events(path: &Path, records: &mut Vec<Event>) -> io::Result<()> {
    let mut reader = io::BufReader::new(fs::File::open(path)?);
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line)? > 0 {
        if (line.windows(4).any(|bytes| bytes == b"mcp.")
            || line.windows(11).any(|bytes| bytes == b"delegation."))
            && let Ok(event) = serde_json::from_slice(&line)
        {
            records.push(event);
        }
        line.clear();
    }
    Ok(())
}

fn project(mut events: Vec<Event>) -> Vec<Delegation> {
    events.sort_by_key(|event| event.unix_ms);
    let mut calls = HashMap::<String, Delegation>::new();
    for event in events {
        let fields = &event.fields;
        if event.event != "mcp.result"
            && !event.event.starts_with("delegation.")
            && !(event.event == "mcp.request"
                && matches!(
                    fields["tool"].as_str(),
                    Some("send_to_agent" | "queue_delegation")
                ))
        {
            continue;
        }
        let entry = calls.entry(event.trace).or_default();
        let text = |key: &str| fields[key].as_str().map(str::to_owned);
        entry.updated = event.unix_ms;
        match event.event.as_str() {
            "mcp.request" => entry.recipient = text("recipient"),
            "delegation.resolve" | "delegation.route" => {
                entry.resolved_profile |= fields["profile"].is_string();
            }
            "mcp.result" => {
                entry.outcome = fields["ok"].as_bool();
                entry.finished = entry.outcome.map(|_| event.unix_ms);
            }
            _ => {}
        }
    }
    let mut result: Vec<_> = calls
        .into_iter()
        .filter_map(|(trace, mut entry)| {
            if entry.recipient.is_none() && !entry.resolved_profile {
                return None;
            }
            entry.trace = trace;
            Some(entry)
        })
        .collect();
    result.sort_by_key(|entry| std::cmp::Reverse(entry.updated));
    result
}

#[derive(Default)]
pub(crate) struct NotificationCursor {
    enabled_since: Option<std::time::SystemTime>,
    seen: HashMap<String, u64>,
}

impl NotificationCursor {
    pub(crate) fn poll(
        &mut self,
        enabled: bool,
        now: std::time::SystemTime,
    ) -> io::Result<Vec<Delegation>> {
        use std::time::Duration;
        if !enabled {
            *self = Self::default();
            return Ok(Vec::new());
        }
        let started = *self.enabled_since.get_or_insert(now);
        let since = now
            .checked_sub(Duration::from_secs(60))
            .unwrap_or(started)
            .max(started);
        let min = since
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        self.seen.retain(|_, finished| *finished >= min);
        Ok(self.take_ready(load_since(&crate::diagnostics::directory()?, since)?, min))
    }

    fn take_ready(&mut self, rows: Vec<Delegation>, min: u64) -> Vec<Delegation> {
        let mut ready: Vec<_> = rows
            .into_iter()
            .filter(|row| self.accept(row, min))
            .take(100)
            .collect();
        ready.reverse();
        ready
    }

    fn accept(&mut self, row: &Delegation, min: u64) -> bool {
        match row.finished {
            Some(finished) if finished >= min && !self.seen.contains_key(&row.trace) => {
                self.seen.insert(row.trace.clone(), finished);
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::project;
    use serde_json::json;

    #[test]
    #[ignore = "measures notification polling on synthetic logs"]
    fn benchmark_delegation_poll() -> std::io::Result<()> {
        use std::{
            hint::black_box,
            io::Write,
            time::{Instant, UNIX_EPOCH},
        };
        for calls in [100, 10_000] {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("angelos-fixture.log");
            let mut log = std::io::BufWriter::new(std::fs::File::create(&path)?);
            for trace in 0..calls {
                let trace = trace.to_string();
                writeln!(
                    log,
                    "{}",
                    json!({
                        "trace": trace, "unix_ms": 1, "event": "mcp.request",
                        "fields": {"tool": "send_to_agent", "recipient": "fixture"}
                    })
                )?;
                writeln!(
                    log,
                    "{}",
                    json!({
                        "trace": trace, "unix_ms": 2, "event": "mcp.result", "fields": {"ok": true}
                    })
                )?;
            }
            log.flush()?;
            let bytes = std::fs::metadata(path)?.len();
            let mut samples = Vec::new();
            for _ in 0..20 {
                let start = Instant::now();
                let rows = super::load_since(dir.path(), UNIX_EPOCH)?;
                assert_eq!(black_box(rows).len(), calls);
                samples.push(start.elapsed());
            }
            samples.sort_unstable();
            println!(
                "{calls} calls ({bytes} bytes): median {:?}, p95 {:?}",
                samples[10], samples[18]
            );
        }
        Ok(())
    }

    #[test]
    fn notifications_ignore_old_and_incomplete_calls_and_deduplicate_results() {
        let mut cursor = super::NotificationCursor::default();
        let mut row = super::Delegation {
            trace: "call".into(),
            ..Default::default()
        };
        assert!(!cursor.accept(&row, 10));
        row.finished = Some(9);
        assert!(!cursor.accept(&row, 10));
        row.finished = Some(11);
        assert!(cursor.accept(&row, 10));
        assert!(!cursor.accept(&row, 10));
    }

    #[test]
    fn incomplete_calls_do_not_take_notification_slots() {
        let mut cursor = super::NotificationCursor::default();
        let rows = || {
            (0..100)
                .map(|id| super::Delegation {
                    trace: id.to_string(),
                    ..Default::default()
                })
                .chain([super::Delegation {
                    trace: "finished".into(),
                    finished: Some(11),
                    outcome: Some(false),
                    ..Default::default()
                }])
                .collect()
        };
        let ready = cursor.take_ready(rows(), 10);
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].trace, "finished");
        assert_eq!(ready[0].outcome, Some(false));
        assert!(cursor.take_ready(rows(), 10).is_empty());
    }

    #[test]
    fn assembles_out_of_order_logs_and_ignores_list_tools() {
        let rows = [
            (
                5,
                "delegate",
                "mcp.result",
                json!({"ok":true,"elapsed_ms":40}),
            ),
            (
                4,
                "delegate",
                "delegation.accepted",
                json!({"thread":"thread-a","turn":"turn-a"}),
            ),
            (
                1,
                "delegate",
                "mcp.request",
                json!({"tool":"send_to_agent","sender":"alpha","recipient":"Beta"}),
            ),
            (
                3,
                "delegate",
                "delegation.route",
                json!({"profile":"beta","thread":"thread-a"}),
            ),
            (6, "list", "mcp.result", json!({"ok":true})),
        ]
        .into_iter()
        .map(|(unix_ms, trace, event, fields)| super::Event {
            unix_ms,
            trace: trace.into(),
            event: event.into(),
            fields,
        })
        .collect();
        let calls = project(rows);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].recipient.as_deref(), Some("Beta"));
        assert_eq!(calls[0].outcome, Some(true));
    }
}

use std::{
    cell::RefCell,
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use serde_json::{Value, json};

pub(crate) const TRACE_ENV: &str = "ANGELOS_DIAGNOSTIC_TRACE";

pub(crate) fn directory() -> std::io::Result<std::path::PathBuf> {
    Ok(crate::platform::data_dir()?.join("logs"))
}

thread_local! {
    static TRACE: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub(crate) fn correlated<R>(trace: String, operation: impl FnOnce() -> R) -> R {
    let previous = TRACE.with(|slot| slot.replace(Some(trace)));
    let result = operation();
    TRACE.with(|slot| slot.replace(previous));
    result
}

struct LogSink {
    file: Option<fs::File>,
    failure: Option<(ErrorKind, Instant)>,
}

impl LogSink {
    fn write(&mut self, line: &[u8], unix_ms: u128) {
        let now = Instant::now();
        if self.failure.is_some_and(|(_, retry)| now < retry) {
            return;
        }
        let result = (|| -> std::io::Result<()> {
            if self.file.is_none() {
                let directory = directory()?;
                crate::platform::create_data_dir(&directory)?;
                self.file = Some(OpenOptions::new().create(true).append(true).open(
                    directory.join(format!("angelos-{unix_ms}-{}.log", std::process::id())),
                )?);
            }
            if let Some(file) = self.file.as_mut() {
                file.write_all(line)?;
            }
            Ok(())
        })();
        match result {
            Ok(()) => self.failure = None,
            Err(error) => {
                self.file = None;
                let kind = error.kind();
                if self.failure.is_none_or(|(previous, _)| previous != kind) {
                    // The diagnostic sink itself failed. Standard error is best effort here.
                    let _ = writeln!(std::io::stderr().lock(), "Angelos diagnostic log: {kind:?}");
                }
                self.failure = Some((kind, now + Duration::from_secs(30)));
            }
        }
    }
}

pub(crate) fn event(name: &str, fields: Value) {
    static LOG: Mutex<LogSink> = Mutex::new(LogSink {
        file: None,
        failure: None,
    });
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let mut line = Vec::with_capacity(256);
    let encoded = TRACE.with(|slot| {
        let trace = slot.borrow();
        let fallback = trace
            .is_none()
            .then(|| std::env::var(TRACE_ENV).ok())
            .flatten();
        serde_json::to_writer(
            &mut line,
            &EventRecord {
                unix_ms: elapsed.as_millis(),
                pid: std::process::id(),
                version: env!("CARGO_PKG_VERSION"),
                trace: trace.as_deref().or(fallback.as_deref()),
                event: name,
                fields: &fields,
            },
        )
    });
    if encoded.is_err() {
        return;
    }
    line.push(b'\n');
    if let Ok(mut log) = LOG.lock() {
        log.write(&line, elapsed.as_millis());
    }
}

#[derive(Serialize)]
struct EventRecord<'a> {
    unix_ms: u128,
    pid: u32,
    version: &'static str,
    trace: Option<&'a str>,
    event: &'a str,
    fields: &'a Value,
}

pub(crate) fn profile(home: &std::path::Path) -> &str {
    home.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

// Only static operation names, stable identifiers and error kinds enter the audit stream.
// Git error text can contain credentials, local paths and remote URLs.
pub(crate) struct ProjectOperation {
    id: uuid::Uuid,
    action: &'static str,
    pub(crate) project: Option<uuid::Uuid>,
    workspace: Option<uuid::Uuid>,
    stage: &'static str,
    started: std::time::Instant,
}

impl ProjectOperation {
    pub(crate) fn run<T>(
        action: &'static str,
        project: Option<uuid::Uuid>,
        workspace: Option<uuid::Uuid>,
        work: impl FnOnce(&mut Self) -> std::io::Result<T>,
    ) -> std::io::Result<T> {
        let mut op = Self {
            id: uuid::Uuid::new_v4(),
            action,
            project,
            workspace,
            stage: "validate",
            started: std::time::Instant::now(),
        };
        op.record("started", None);
        let result = work(&mut op);
        match &result {
            Ok(_) => op.record("succeeded", None),
            Err(error) => op.record(
                if error.kind() == std::io::ErrorKind::Interrupted {
                    "cancelled"
                } else {
                    "failed"
                },
                Some(error.kind()),
            ),
        }
        result
    }

    pub(crate) fn stage(&mut self, stage: &'static str) {
        self.stage = stage;
        self.record("running", None);
    }

    fn record(&self, outcome: &'static str, kind: Option<std::io::ErrorKind>) {
        let fields = json!({
            "operation_id": self.id, "action": self.action, "project": self.project,
            "workspace": self.workspace, "stage": self.stage, "outcome": outcome,
            "elapsed_ms": self.started.elapsed().as_millis(), "error_kind": kind.map(|k| format!("{k:?}")),
        });
        if !cfg!(test) {
            event("projects.operation", fields);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "measures foreground diagnostic file writes"]
    fn benchmark_diagnostic_file_writes() -> std::io::Result<()> {
        let mut file = tempfile::NamedTempFile::new()?;
        let payload = [b'x'; 256];
        let mut samples = Vec::with_capacity(1000);
        for _ in 0..1000 {
            let start = Instant::now();
            file.write_all(std::hint::black_box(&payload))?;
            samples.push(start.elapsed());
        }
        samples.sort_unstable();
        println!(
            "1,000 × 256-byte writes: median {:?}, p95 {:?}",
            samples[500], samples[949]
        );
        Ok(())
    }

    #[test]
    #[ignore = "timing comparison of diagnostic envelope encoding"]
    fn benchmark_diagnostic_envelope() {
        use std::{hint::black_box, time::Instant};

        let fields = json!({"profile":"fixture", "method":"item/agentMessage/delta", "bytes":256});
        let encode_old = || {
            json!({
                "unix_ms": 1234, "pid": 42, "version": env!("CARGO_PKG_VERSION"),
                "trace": "fixture-trace", "event": "codex.protocol", "fields": &fields,
            })
            .to_string()
        };
        let encode_new = || {
            let mut line = Vec::with_capacity(256);
            serde_json::to_writer(
                &mut line,
                &EventRecord {
                    unix_ms: 1234,
                    pid: 42,
                    version: env!("CARGO_PKG_VERSION"),
                    trace: Some("fixture-trace"),
                    event: "codex.protocol",
                    fields: &fields,
                },
            )
            .unwrap();
            line
        };
        assert_eq!(
            serde_json::from_str::<Value>(&encode_old()).unwrap(),
            serde_json::from_slice::<Value>(&encode_new()).unwrap(),
        );
        for _ in 0..3 {
            let start = Instant::now();
            for _ in 0..10_000 {
                black_box(encode_old());
            }
            let old = start.elapsed();
            let start = Instant::now();
            for _ in 0..10_000 {
                black_box(encode_new());
            }
            println!(
                "10,000 diagnostic envelopes: {old:?} -> {:?}",
                start.elapsed()
            );
        }
    }
}

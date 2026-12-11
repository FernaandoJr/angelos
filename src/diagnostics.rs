use std::{
    cell::RefCell,
    fs::{self, OpenOptions},
    io::Write,
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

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

pub(crate) fn event(name: &str, fields: Value) {
    static FILE: OnceLock<Mutex<Option<fs::File>>> = OnceLock::new();
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let file = FILE.get_or_init(|| {
        let file = (|| {
            let directory = directory().ok()?;
            crate::platform::create_data_dir(&directory).ok()?;
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(directory.join(format!(
                    "angelos-{}-{}.log",
                    elapsed.as_millis(),
                    std::process::id()
                )))
                .ok()
        })();
        Mutex::new(file)
    });
    let trace = TRACE
        .with(|slot| slot.borrow().clone())
        .or_else(|| std::env::var(TRACE_ENV).ok());
    let record = json!({
        "unix_ms": elapsed.as_millis(),
        "pid": std::process::id(),
        "version": env!("CARGO_PKG_VERSION"),
        "trace": trace,
        "event": name,
        "fields": fields,
    });
    if let Ok(mut guard) = file.lock()
        && let Some(file) = guard.as_mut()
    {
        let _ = writeln!(file, "{record}");
    }
}

pub(crate) fn profile(home: &std::path::Path) -> &str {
    home.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

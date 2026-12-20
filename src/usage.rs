use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{accounts, diagnostics};

const LIMIT_FILE: &str = "angelos-rate-limits.json";
const TOKEN_FILE: &str = "angelos-token-usage.json";
pub(crate) const REFRESH_SECONDS: u64 = 60;
const RESET_ESTIMATE_TOLERANCE: u64 = 15;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LimitWindow {
    pub(crate) used_percent: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) precise_used_percent: Option<f64>,
    pub(crate) window_duration_mins: Option<u64>,
    pub(crate) resets_at: Option<u64>,
}

impl LimitWindow {
    pub(crate) fn remaining_percent(&self) -> f64 {
        100.0
            - self
                .precise_used_percent
                .unwrap_or(f64::from(self.used_percent))
                .clamp(0.0, 100.0)
    }
    pub(crate) fn is_idle_estimate(&self, observed_at: u64) -> bool {
        self.used_percent == 0
            && self
                .window_duration_mins
                .zip(self.resets_at)
                .is_some_and(|(minutes, reset)| {
                    let projected = observed_at.saturating_add(minutes.saturating_mul(60));
                    reset > observed_at && reset.abs_diff(projected) <= RESET_ESTIMATE_TOLERANCE
                })
    }

    fn active_reset(&self, observed_at: u64) -> Option<(u64, u64)> {
        let minutes = self.window_duration_mins?;
        let reset = self.resets_at?;
        let projected = observed_at.saturating_add(minutes.saturating_mul(60));
        // Small turns can use quota without reaching the first whole percent.
        let fixed_reset = self.used_percent == 0
            && observed_at > 0
            && reset > observed_at
            && reset.saturating_add(RESET_ESTIMATE_TOLERANCE) < projected;
        ((1..=100).contains(&self.used_percent) || fixed_reset).then_some((minutes, reset))
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub(crate) struct LimitPair {
    pub(crate) primary: Option<LimitWindow>,
    pub(crate) secondary: Option<LimitWindow>,
}

impl LimitPair {
    pub(crate) fn windows(&self) -> impl Iterator<Item = &LimitWindow> {
        self.primary.iter().chain(self.secondary.iter())
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub(crate) struct Limits {
    pair: LimitPair,
    #[serde(default)]
    primary_limit_id: Option<String>,
    #[serde(default)]
    other_limits: BTreeMap<String, LimitPair>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    last_active_resets: BTreeMap<u64, u64>,
    pub(crate) observed_at: u64,
}

impl Limits {
    pub(crate) fn windows(&self) -> impl Iterator<Item = &LimitWindow> {
        self.pair.windows()
    }

    pub(crate) fn last_active_reset(&self, duration: u64) -> Option<u64> {
        self.last_active_resets.get(&duration).copied().or_else(|| {
            self.windows()
                .filter_map(|window| window.active_reset(self.observed_at))
                .find_map(|(minutes, reset)| (minutes == duration).then_some(reset))
        })
    }

    pub(crate) fn report(&self, now: u64) -> Value {
        let groups = std::iter::once((self.primary_limit_id.as_deref().unwrap_or("codex"), &self.pair))
            .chain(self.other_limits.iter().map(|(id, pair)| (id.as_str(), pair)))
            .map(|(id, pair)| {
                let windows: Vec<_> = [("primary", &pair.primary), ("secondary", &pair.secondary)]
                    .into_iter()
                    .filter_map(|(slot, window)| window.as_ref().map(|window| {
                        let mut report = serde_json::json!({
                            "slot": slot,
                            "used_percent": window.used_percent,
                            "remaining_percent": 100 - window.used_percent.clamp(0, 100),
                            "duration_minutes": window.window_duration_mins,
                            "resets_at_unix_seconds": window.resets_at,
                            "resets_in_seconds": window.resets_at.map(|reset| reset.saturating_sub(now)),
                        });
                        if let Some(precise) = window.precise_used_percent {
                            report["precise_used_percent"] = serde_json::json!(precise);
                        }
                        report
                    }))
                    .collect();
                serde_json::json!({"limit_id": id, "windows": windows})
            })
            .collect::<Vec<_>>();
        serde_json::json!({
            "observed_at_unix_seconds": (self.observed_at > 0).then_some(self.observed_at),
            "stale": self.stale(now),
            "groups": groups,
        })
    }

    pub(crate) fn stale(&self, now: u64) -> bool {
        now.saturating_sub(self.observed_at) >= 2 * REFRESH_SECONDS
            || self
                .windows()
                .any(|window| window.resets_at.is_some_and(|reset| reset <= now))
    }

    pub(crate) fn exhausted(&self, now: u64) -> bool {
        self.observed_at > 0
            && !self.stale(now)
            && self.windows().any(|window| {
                window.resets_at.is_some_and(|reset| reset > now)
                    && window
                        .precise_used_percent
                        .unwrap_or(f64::from(window.used_percent))
                        >= 100.0
            })
    }
}

#[test]
fn exhaustion_requires_a_fresh_snapshot_and_an_unexpired_window() {
    let limits = |used_percent, resets_at, observed_at| Limits {
        pair: LimitPair {
            primary: Some(LimitWindow {
                used_percent,
                resets_at: Some(resets_at),
                ..Default::default()
            }),
            secondary: None,
        },
        observed_at,
        ..Default::default()
    };
    assert!(limits(100, 500, 200).exhausted(201));
    assert!(!limits(99, 500, 200).exhausted(201));
    assert!(!limits(100, 201, 200).exhausted(201));
    assert!(!limits(100, 500, 200).exhausted(320));
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct ProfileUsage {
    pub(crate) identity: Option<AccountIdentity>,
    pub(crate) limits: Option<Limits>,
    pub(crate) tokens: Option<TokenUsage>,
    pub(crate) error: Option<String>,
}

#[derive(Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountIdentity {
    pub(crate) email: String,
    pub(crate) plan_type: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TokenCounts {
    #[serde(alias = "input_tokens")]
    pub(crate) input_tokens: u64,
    #[serde(alias = "cached_input_tokens")]
    pub(crate) cached_input_tokens: u64,
    #[serde(alias = "output_tokens")]
    pub(crate) output_tokens: u64,
    #[serde(alias = "reasoning_output_tokens")]
    pub(crate) reasoning_output_tokens: u64,
    #[serde(alias = "total_tokens")]
    pub(crate) total_tokens: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TokenUsage {
    #[serde(alias = "total_token_usage")]
    pub(crate) total: TokenCounts,
    #[serde(alias = "last_token_usage")]
    pub(crate) last: TokenCounts,
    #[serde(alias = "model_context_window")]
    pub(crate) model_context_window: Option<u64>,
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn read(home: &Path, thread: Option<&str>) -> ProfileUsage {
    let mut snapshot = ProfileUsage::default();
    match read_file(home, LIMIT_FILE) {
        Ok(limits) => snapshot.limits = limits,
        Err(error) => snapshot.error = Some(format!("{LIMIT_FILE}: {error}")),
    }
    if let Some(id) = thread {
        match read_file::<BTreeMap<String, TokenUsage>>(home, TOKEN_FILE) {
            Ok(entries) => snapshot.tokens = entries.and_then(|mut entries| entries.remove(id)),
            Err(error) if snapshot.error.is_none() => {
                snapshot.error = Some(format!("{TOKEN_FILE}: {error}"));
            }
            Err(_) => {}
        }
    }
    snapshot
}

pub(crate) fn invalidate_limits(home: &Path) -> io::Result<()> {
    let _guard = lock_snapshot(home, "angelos-rate-limits.lock")?;
    match fs::remove_file(home.join(LIMIT_FILE)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub(crate) fn refresh_for_rotation(
    home: &Path,
    refresh: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let snapshot = home.join(LIMIT_FILE);
    let modified = || {
        fs::metadata(&snapshot)
            .and_then(|metadata| metadata.modified())
            .ok()
    };
    let before = modified();
    // If both locks are needed, acquire the refresh lock before the snapshot lock.
    let _guard = lock_snapshot(home, "angelos-rotation-refresh.lock")?;
    if modified().is_some_and(|after| Some(after) != before)
        && read(home, None)
            .limits
            .is_some_and(|limits| !limits.stale(now()))
    {
        return Ok(());
    }
    refresh()
}

fn read_file<T: serde::de::DeserializeOwned>(home: &Path, file: &str) -> io::Result<Option<T>> {
    match fs::read(home.join(file)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(io::Error::from),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn lock_snapshot(home: &Path, file: &str) -> io::Result<fs::File> {
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(home.join(file))?;
    lock.lock()?;
    Ok(lock)
}

pub(crate) fn refresh_with(
    home: &Path,
    manual: bool,
    read_limits: impl FnOnce(&Path) -> io::Result<LimitObservation>,
) -> io::Result<()> {
    if !manual
        && read_file::<Limits>(home, LIMIT_FILE).is_ok_and(|value| {
            value.is_some_and(|value| now().saturating_sub(value.observed_at) < REFRESH_SECONDS)
        })
    {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = read_limits(home).and_then(|observation| save_limits(home, observation, false));
    diagnostics::event(
        "usage.refresh",
        serde_json::json!({
            "profile": diagnostics::profile(home), "manual": manual, "ok": result.is_ok(),
            "elapsed_ms": started.elapsed().as_millis(),
            "error_kind": result.as_ref().err().map(|err| format!("{:?}", err.kind())),
        }),
    );
    result
}

pub(crate) struct LimitObservation {
    pub(crate) primary_id: String,
    pub(crate) pair: LimitPair,
    pub(crate) other_limits: BTreeMap<String, LimitPair>,
}

pub(crate) fn save_limits(
    home: &Path,
    observation: LimitObservation,
    sparse: bool,
) -> io::Result<()> {
    let _guard = lock_snapshot(home, "angelos-rate-limits.lock")?;
    let LimitObservation {
        primary_id,
        mut pair,
        mut other_limits,
    } = observation;
    let previous = read_file::<Limits>(home, LIMIT_FILE)?
        .filter(|value| value.primary_limit_id.as_deref().unwrap_or("codex") == primary_id)
        .unwrap_or_default();
    let sampled_at = now();
    let mut last_active_resets = previous.last_active_resets;
    // A fresh zero-usage window can report a new reset time on every poll.
    // Keep the last window with actual usage, including from an older cache.
    for window in previous.pair.windows() {
        if let Some((minutes, reset)) = window.active_reset(previous.observed_at) {
            last_active_resets.entry(minutes).or_insert(reset);
        }
    }
    last_active_resets.extend(
        pair.windows()
            .filter_map(|window| window.active_reset(sampled_at)),
    );
    // Keep a sparse notification from clearing fields or marking an old full
    // snapshot fresh. The periodic read remains authoritative for replacements.
    let observed_at = if sparse {
        merge_window(&mut pair.primary, previous.pair.primary);
        merge_window(&mut pair.secondary, previous.pair.secondary);
        other_limits = previous.other_limits;
        previous.observed_at
    } else {
        sampled_at
    };
    if pair.primary.is_none() && pair.secondary.is_none() {
        return Err(io::Error::other(
            "O provedor não informou limites para este perfil.",
        ));
    }
    accounts::write_atomic(
        &home.join(LIMIT_FILE),
        &serde_json::to_vec(&Limits {
            pair,
            primary_limit_id: Some(primary_id),
            observed_at,
            other_limits,
            last_active_resets,
        })?,
    )
}

fn merge_window(current: &mut Option<LimitWindow>, previous: Option<LimitWindow>) {
    if let Some(previous) = previous {
        if let Some(current) = current {
            current.window_duration_mins = current
                .window_duration_mins
                .or(previous.window_duration_mins);
            current.resets_at = current.resets_at.or(previous.resets_at);
        } else {
            *current = Some(previous);
        }
    }
}

pub(super) fn observe_codex(home: &Path, packet: &Value) {
    let params = &packet["params"];
    let result = match packet["method"].as_str() {
        Some("account/rateLimits/updated") => {
            let snapshot = &params["rateLimits"];
            if snapshot["limitId"].as_str().is_some_and(|id| id != "codex") {
                return;
            }
            crate::provider::codex::decode_sparse_usage(snapshot)
                .and_then(|observation| save_limits(home, observation, true))
        }
        Some("thread/tokenUsage/updated") => (|| {
            let Some(id) = params["threadId"].as_str() else {
                return Ok(());
            };
            let tokens: TokenUsage = serde_json::from_value(params["tokenUsage"].clone())?;
            save_tokens(home, id, tokens)
        })(),
        _ => return,
    };
    if let Err(error) = result {
        diagnostics::event(
            "usage.notification_failed",
            serde_json::json!({
                "profile": diagnostics::profile(home), "method": packet["method"], "kind": format!("{:?}", error.kind())
            }),
        );
    }
}

pub(crate) fn save_tokens(home: &Path, id: &str, tokens: TokenUsage) -> io::Result<()> {
    let _guard = lock_snapshot(home, "angelos-token-usage.lock")?;
    let mut entries: BTreeMap<String, TokenUsage> =
        read_file(home, TOKEN_FILE)?.unwrap_or_default();
    entries.insert(id.to_owned(), tokens);
    accounts::write_atomic(&home.join(TOKEN_FILE), &serde_json::to_vec(&entries)?)
}

pub(crate) fn seed_tokens(home: &Path, id: &str, rollout: &Path) -> io::Result<()> {
    if let Some(snapshot) = latest_rollout_tokens(&read_rollout_tail(rollout)?) {
        save_tokens(home, id, snapshot)?;
    }
    Ok(())
}

fn read_rollout_tail(rollout: &Path) -> io::Result<Vec<u8>> {
    let mut file = fs::File::open(rollout)?;
    let size = file.metadata()?.len();
    let offset = size.saturating_sub(512 * 1024);
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(size - offset).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn latest_rollout_tokens(bytes: &[u8]) -> Option<TokenUsage> {
    let finder = memchr::memmem::Finder::new(b"token_count");
    let mut end = bytes.len();
    memchr::memrchr_iter(b'\n', bytes)
        .map(|separator| separator + 1)
        .chain(std::iter::once(0))
        .find_map(|start| {
            let line = &bytes[start..end];
            end = start.saturating_sub(1);
            finder.find(line)?;
            decode_rollout_tokens(line)
        })
}

fn decode_rollout_tokens(line: &[u8]) -> Option<TokenUsage> {
    let entry: Value = serde_json::from_slice(line).ok()?;
    if entry["type"] != "event_msg" || entry["payload"]["type"] != "token_count" {
        return None;
    }
    serde_json::from_value(entry["payload"]["info"].clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn quota_writer_child() -> io::Result<()> {
        let Some(home) =
            std::env::var_os("ANGELOS_QUOTA_LOCK_TEST_HOME").map(std::path::PathBuf::from)
        else {
            return Ok(());
        };
        fs::write(home.join("writer-ready"), b"")?;
        save_limits(
            &home,
            crate::provider::codex::decode_sparse_usage(&json!({
                "secondary": {"usedPercent": 31, "windowDurationMins": 10080},
            }))?,
            true,
        )
    }

    #[test]
    fn quota_merge_observes_the_snapshot_committed_by_another_process() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let guard = lock_snapshot(home.path(), "angelos-rate-limits.lock")?;
        let mut writer = std::process::Command::new(std::env::current_exe()?)
            .args(["--exact", "usage::tests::quota_writer_child"])
            .env("ANGELOS_QUOTA_LOCK_TEST_HOME", home.path())
            .spawn()?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !home.path().join("writer-ready").exists() {
            assert!(writer.try_wait()?.is_none());
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(
            writer.try_wait()?.is_none(),
            "the writer must wait for the snapshot lock"
        );
        let observation = crate::provider::codex::decode_sparse_usage(&json!({
            "primary": {"usedPercent": 12, "windowDurationMins": 300},
        }))?;
        let sample = now();
        accounts::write_atomic(
            &home.path().join(LIMIT_FILE),
            &serde_json::to_vec(&Limits {
                pair: observation.pair,
                observed_at: sample,
                ..Limits::default()
            })?,
        )?;
        drop(guard);
        assert!(writer.wait()?.success());
        let snapshot = read(home.path(), None).limits.unwrap();
        assert_eq!(snapshot.pair.primary.unwrap().used_percent, 12);
        assert_eq!(snapshot.pair.secondary.unwrap().used_percent, 31);
        assert_eq!(snapshot.observed_at, sample);
        Ok(())
    }

    #[test]
    fn corrupt_token_history_is_reported_and_preserved() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let path = home.path().join(TOKEN_FILE);
        let corrupt = b"{\"previous\":";
        fs::write(&path, corrupt)?;
        let snapshot = read(home.path(), Some("new"));
        assert!(snapshot.tokens.is_none());
        assert!(
            snapshot
                .error
                .is_some_and(|error| error.contains(TOKEN_FILE))
        );
        assert!(
            save_tokens(
                home.path(),
                "new",
                TokenUsage {
                    total: TokenCounts::default(),
                    last: TokenCounts::default(),
                    model_context_window: None,
                }
            )
            .is_err()
        );
        assert_eq!(fs::read(path)?, corrupt);
        Ok(())
    }

    fn token_event(total_tokens: u64) -> String {
        let counts = TokenCounts {
            total_tokens,
            ..TokenCounts::default()
        };
        json!({
            "type": "event_msg",
            "payload": {
                "type": "token_count",
                "info": TokenUsage {
                    total: counts.clone(),
                    last: counts,
                    model_context_window: None,
                },
            },
        })
        .to_string()
    }

    #[test]
    fn seed_tokens_uses_the_last_valid_event_in_the_rollout_tail() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let rollout = fixture.path().join("rollout.jsonl");
        let old = token_event(1);
        let latest = token_event(23);
        fs::write(
            &rollout,
            format!(
                "{old}\n{latest}\r\n{{\"type\":\"other\",\"payload\":\"token_count\"}}\n{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"token_count\",\"info\":"
            ),
        )?;
        seed_tokens(fixture.path(), "thread", &rollout)?;
        assert_eq!(
            read(fixture.path(), Some("thread"))
                .tokens
                .unwrap()
                .total
                .total_tokens,
            23
        );

        fs::write(&rollout, format!("{old}\n{}", "x".repeat(512 * 1024)))?;
        seed_tokens(fixture.path(), "thread", &rollout)?;
        assert_eq!(
            read(fixture.path(), Some("thread"))
                .tokens
                .unwrap()
                .total
                .total_tokens,
            23
        );
        Ok(())
    }

    #[test]
    #[ignore = "comparative benchmark, run with --release --ignored --nocapture"]
    fn benchmark_rollout_token_scan() -> io::Result<()> {
        use std::{hint::black_box, time::Instant};

        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("rollout.jsonl");
        let output = "folder/file.rs regular output ".repeat(900);
        let tool_event = json!({
            "type": "response_item",
            "payload": { "type": "function_call_output", "output": output },
        })
        .to_string();
        let tail = format!("{tool_event}\n").repeat(22);
        let recent = token_event(23);
        let original = |bytes: &[u8]| {
            bytes.rsplit(|byte| *byte == b'\n').find_map(|line| {
                line.windows(11)
                    .any(|window| window == b"token_count")
                    .then(|| decode_rollout_tokens(line))
                    .flatten()
            })
        };
        for (label, data) in [
            ("no event in tail", tail.clone()),
            ("recent event", format!("{tail}{recent}\n")),
        ] {
            let tail = &data.as_bytes()[data.len().saturating_sub(512 * 1024)..];
            assert_eq!(original(tail), latest_rollout_tokens(tail));
            fs::write(&path, &data)?;
            let scan = |read_tokens: &dyn Fn(&[u8]) -> Option<TokenUsage>| {
                let start = Instant::now();
                for _ in 0..400 {
                    black_box(read_tokens(black_box(tail)));
                }
                start.elapsed()
            };
            let read_and_scan =
                |read_tokens: &dyn Fn(&[u8]) -> Option<TokenUsage>| -> io::Result<_> {
                    let start = Instant::now();
                    for _ in 0..400 {
                        black_box(read_tokens(black_box(&read_rollout_tail(&path)?)));
                    }
                    Ok(start.elapsed())
                };
            for _ in 0..3 {
                let before = scan(&original);
                let after = scan(&latest_rollout_tokens);
                println!("{label}, scan: {before:?} -> {after:?}");
                let before = read_and_scan(&original)?;
                let after = read_and_scan(&latest_rollout_tokens)?;
                println!("{label}, read and scan: {before:?} -> {after:?}");
            }
        }
        Ok(())
    }

    #[test]
    fn idle_estimate_requires_zero_usage_and_a_full_window_from_the_observation() {
        let mut window = LimitWindow {
            used_percent: 0,
            precise_used_percent: None,
            window_duration_mins: Some(300),
            resets_at: Some(20_002),
        };
        assert!(window.is_idle_estimate(2_000));
        assert_eq!(window.active_reset(2_000), None);
        assert!(!window.is_idle_estimate(2_300));
        assert_eq!(window.active_reset(2_300), Some((300, 20_002)));
        window.used_percent = 1;
        assert!(!window.is_idle_estimate(2_000));
    }

    #[test]
    fn rate_limits_stay_with_the_profile_and_sparse_updates_keep_other_windows() -> io::Result<()> {
        let first = tempfile::tempdir()?;
        let second = tempfile::tempdir()?;
        save_limits(
            first.path(),
            crate::provider::codex::decode_sparse_usage(&json!({
                "primary": {"usedPercent": 21, "windowDurationMins": 300, "resetsAt": now() + 600},
                "secondary": {"usedPercent": 82, "windowDurationMins": 10080}
            }))?,
            false,
        )?;
        save_limits(
            second.path(),
            crate::provider::codex::decode_sparse_usage(&json!({"primary": {"usedPercent": 4}}))?,
            false,
        )?;
        observe_codex(
            first.path(),
            &json!({
                "method": "account/rateLimits/updated",
                "params": {"rateLimits":{"limitId":"codex","primary":{"usedPercent": 24}}}
            }),
        );
        let first_limits = read(first.path(), None).limits.unwrap();
        assert_eq!(
            first_limits
                .windows()
                .map(|window| window.used_percent)
                .collect::<Vec<_>>(),
            [24, 82]
        );
        assert_eq!(
            first_limits.windows().next().unwrap().window_duration_mins,
            Some(300)
        );
        assert_eq!(
            read(second.path(), None)
                .limits
                .unwrap()
                .windows()
                .next()
                .unwrap()
                .used_percent,
            4
        );
        Ok(())
    }

    #[test]
    fn token_snapshot_is_selected_by_conversation() -> io::Result<()> {
        let profile = tempfile::tempdir()?;
        let counts = json!({
            "inputTokens": 150, "cachedInputTokens": 100, "outputTokens": 30,
            "reasoningOutputTokens": 10, "totalTokens": 180
        });
        observe_codex(
            profile.path(),
            &json!({
                "method":"thread/tokenUsage/updated",
                "params":{"threadId":"actual","turnId":"turn","tokenUsage":{"last":counts,"total":counts,"modelContextWindow":1000}}
            }),
        );
        assert!(read(profile.path(), Some("other")).tokens.is_none());
        assert_eq!(
            read(profile.path(), Some("actual"))
                .tokens
                .unwrap()
                .total
                .total_tokens,
            180
        );
        Ok(())
    }
}

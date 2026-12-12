use std::{fs, io, path::Path};

use chrono::{DateTime, Local, NaiveTime, TimeDelta, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

use crate::{accounts, diagnostics, usage};

pub(crate) struct WindowPolicy {
    pub(crate) short_minutes: u64,
    pub(crate) longer_minutes: u64,
}

pub(crate) trait Connector {
    fn policy(&self) -> WindowPolicy;
    fn check(
        &self,
        home: &Path,
        expected_expiry: Option<u64>,
        deadline: u64,
    ) -> io::Result<Outcome>;
}

const GRACE: u64 = 120;
const HISTORY_FILE: &str = "angelos-window-history.json";

pub(crate) fn parse_target(text: &str) -> Option<u16> {
    let time = NaiveTime::parse_from_str(text, "%H:%M").ok()?;
    Some((time.hour() * 60 + time.minute()) as u16)
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) enum Outcome {
    Checking,
    Completed,
    ActiveUntil(u64),
    Busy,
    WeeklyUnavailable,
    Unconfirmed,
    AlreadyAttempted,
    Closed,
    CheckFailed,
    Failed,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct CheckRecord {
    pub(crate) slot: u64,
    pub(crate) outcome: Outcome,
    pub(crate) retry: bool,
}

pub(crate) fn due_slot<T: TimeZone>(
    now: DateTime<T>,
    target: u16,
    interval: u64,
    earliest: u64,
) -> Option<u64> {
    let time = NaiveTime::from_num_seconds_from_midnight_opt(u32::from(target) * 60, 0)?;
    if !(1..1440).contains(&interval) {
        return None;
    }
    let timestamp = u64::try_from(now.timestamp()).ok()?;
    let today = now.date_naive();
    let zone = now.timezone();
    [today.pred_opt(), Some(today), today.succ_opt()]
        .into_iter()
        .flatten()
        .flat_map(|day| {
            (0..1440)
                .step_by(interval as usize)
                .filter_map(move |offset| {
                    day.and_time(time)
                        .checked_sub_signed(TimeDelta::minutes(offset))
                })
        })
        .filter_map(|slot| zone.from_local_datetime(&slot).earliest())
        .filter_map(|slot| u64::try_from(slot.timestamp()).ok())
        .filter(|slot| {
            *slot >= earliest && (*slot..slot.saturating_add(GRACE)).contains(&timestamp)
        })
        .max()
}

pub(crate) fn history(home: &Path) -> io::Result<Vec<CheckRecord>> {
    match fs::read(home.join(HISTORY_FILE)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

pub(crate) fn check_scheduled(
    connector: &impl Connector,
    home: &Path,
    slot: u64,
    ready: bool,
) -> io::Result<Vec<CheckRecord>> {
    let mut records = history(home)?;
    if records
        .iter()
        .any(|entry| entry.slot == slot && !entry.retry)
    {
        return Ok(records);
    }
    let deadline = slot + GRACE;
    if usage::now() >= deadline {
        return Ok(records);
    }
    records.retain(|entry| entry.slot != slot);
    records.insert(
        0,
        CheckRecord {
            slot,
            outcome: Outcome::Checking,
            retry: false,
        },
    );
    records.truncate(50);
    let save = |records: &[CheckRecord]| {
        accounts::write_atomic(&home.join(HISTORY_FILE), &serde_json::to_vec(records)?)
    };
    save(&records)?;
    let outcome = if ready {
        connector
            .check(home, None, deadline)
            .unwrap_or(Outcome::CheckFailed)
    } else {
        Outcome::Closed
    };
    let retry = match outcome {
        Outcome::ActiveUntil(end) => end < deadline,
        Outcome::Busy | Outcome::Closed | Outcome::CheckFailed => true,
        _ => false,
    };
    records[0] = CheckRecord {
        slot,
        outcome,
        retry,
    };
    save(&records)?;
    diagnostics::event(
        "usage.scheduled_window.checked",
        serde_json::json!({
            "profile": diagnostics::profile(home), "slot": slot, "outcome": outcome, "retry": retry,
        }),
    );
    Ok(records)
}

pub(crate) fn local_slot(slot: u64) -> String {
    DateTime::from_timestamp(slot as i64, 0)
        .map(|time| time.with_timezone(&Local).format("%d/%m %H:%M").to_string())
        .unwrap_or_default()
}

pub(crate) fn run_due(connector: &impl Connector, home: &Path, enabled_at: u64) {
    let policy = connector.policy();
    let now = usage::now();
    let Some(expiry) = usage::read(home, None).limits.and_then(|limits| {
        limits
            .windows()
            .find(|window| window.window_duration_mins == Some(policy.short_minutes))
            .and_then(|window| window.resets_at)
    }) else {
        return;
    };
    // Avoid sending for older windows after opt-in or a long offline period.
    if expiry <= enabled_at || !(expiry..=expiry.saturating_add(120)).contains(&now) {
        return;
    }
    let path = home.join("angelos-automatic-window");
    if attempted(&path, expiry) {
        return;
    }
    if let Err(error) = connector.check(home, Some(expiry), expiry + GRACE) {
        diagnostics::event(
            "usage.automatic_window.failed",
            serde_json::json!({
                "profile": diagnostics::profile(home),
                "window_end": expiry,
                "error_kind": format!("{:?}", error.kind()),
            }),
        );
    }
}

pub(crate) fn assess(
    policy: WindowPolicy,
    windows: impl Iterator<Item = usage::LimitWindow>,
    expected_expiry: Option<u64>,
    now: u64,
) -> Result<u64, Outcome> {
    let mut short_reset = None;
    let mut longer_available = false;
    for window in windows {
        if window.window_duration_mins == Some(policy.short_minutes) {
            short_reset = window.resets_at;
        }
        if window.window_duration_mins == Some(policy.longer_minutes) {
            longer_available = window.resets_at.is_some_and(|reset| reset > now)
                && (0..100).contains(&window.used_percent);
        }
    }
    let reset = short_reset.ok_or(Outcome::Unconfirmed)?;
    if reset > now {
        return Err(Outcome::ActiveUntil(reset));
    }
    if expected_expiry.is_some_and(|expected| expected != reset) {
        return Err(Outcome::Unconfirmed);
    }
    if !longer_available {
        return Err(Outcome::WeeklyUnavailable);
    }
    Ok(reset)
}

fn attempted(path: &Path, expiry: u64) -> bool {
    fs::read_to_string(path)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .is_some_and(|previous| previous >= expiry)
}

pub(crate) fn reserve(home: &Path, expiry: u64) -> io::Result<bool> {
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(home.join("angelos-automatic-window.lock"))?;
    lock.lock()?;
    let path = home.join("angelos-automatic-window");
    if attempted(&path, expiry) {
        return Ok(false);
    }
    accounts::write_atomic(&path, expiry.to_string().as_bytes())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedules_backwards_from_any_daily_target() {
        use chrono::Utc;
        let at = |day, hour, minute| {
            Utc.with_ymd_and_hms(2026, 12, day, hour, minute, 0)
                .unwrap()
        };
        let target = parse_target("23:00").unwrap();
        let opened = at(12, 4, 0).timestamp() as u64;
        assert_eq!(due_slot(at(12, 3, 0), target, 300, opened), None);
        for hour in [8, 13, 18, 23] {
            let slot = at(12, hour, 0).timestamp() as u64;
            assert_eq!(due_slot(at(12, hour, 1), target, 300, opened), Some(slot));
            assert_eq!(due_slot(at(12, hour, 2), target, 300, opened), None);
        }
        let target = parse_target("13:30").unwrap();
        let previous_evening = at(11, 22, 30);
        assert_eq!(
            due_slot(previous_evening, target, 300, 0),
            Some(previous_evening.timestamp() as u64)
        );
        assert!(parse_target("24:00").is_none());
    }

    #[test]
    fn scheduled_history_prevents_repeating_a_finished_slot() -> io::Result<()> {
        use std::cell::Cell;

        struct Fixture(Cell<u8>);
        impl Connector for Fixture {
            fn policy(&self) -> WindowPolicy {
                WindowPolicy {
                    short_minutes: 300,
                    longer_minutes: 10_080,
                }
            }
            fn check(&self, _: &Path, _: Option<u64>, _: u64) -> io::Result<Outcome> {
                self.0.set(self.0.get() + 1);
                Ok(Outcome::Completed)
            }
        }

        let home = tempfile::tempdir()?;
        let connector = Fixture(Cell::new(0));
        let slot = usage::now();
        assert_eq!(
            check_scheduled(&connector, home.path(), slot, false)?[0].outcome,
            Outcome::Closed
        );
        assert_eq!(
            check_scheduled(&connector, home.path(), slot, true)?[0].outcome,
            Outcome::Completed
        );
        check_scheduled(&connector, home.path(), slot, true)?;
        assert_eq!(connector.0.get(), 1);
        Ok(())
    }

    #[test]
    fn requires_the_same_expired_window_and_weekly_allowance() {
        let eligible_for = |short_reset, weekly_used| {
            assess(
                WindowPolicy {
                    short_minutes: 300,
                    longer_minutes: 10_080,
                },
                [
                    usage::LimitWindow {
                        window_duration_mins: Some(300),
                        resets_at: short_reset,
                        used_percent: 100,
                    },
                    usage::LimitWindow {
                        window_duration_mins: Some(10_080),
                        resets_at: Some(300),
                        used_percent: weekly_used,
                    },
                ]
                .into_iter(),
                Some(100),
                101,
            )
            .is_ok()
        };
        assert!(eligible_for(Some(100), 50));
        assert!(!eligible_for(Some(200), 50));
        assert!(!eligible_for(None, 50));
        assert!(!eligible_for(Some(100), 100));
    }

    #[test]
    fn records_only_one_attempt_per_window_across_restarts() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        assert!(reserve(home.path(), 100)?);
        assert!(!reserve(home.path(), 100)?);
        assert!(!reserve(home.path(), 99)?);
        assert!(reserve(home.path(), 101)?);
        Ok(())
    }
}

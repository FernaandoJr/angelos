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
    fn check(&self, home: &Path, check: WindowCheck, deadline: u64) -> io::Result<Outcome>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum WindowCheck {
    Scheduled,
    Immediate(u64),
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
    #[serde(default)]
    pub(crate) immediate: bool,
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

fn save_record(home: &Path, record: CheckRecord) -> io::Result<Vec<CheckRecord>> {
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(home.join("angelos-window-history.lock"))?;
    lock.lock()?;
    let mut records = history(home)?;
    records.retain(|entry| (entry.slot, entry.immediate) != (record.slot, record.immediate));
    records.push(record);
    records.sort_by_key(|entry| std::cmp::Reverse(entry.slot));
    records.truncate(50);
    accounts::write_atomic(&home.join(HISTORY_FILE), &serde_json::to_vec(&records)?)?;
    Ok(records)
}

pub(crate) fn check_scheduled(
    connector: &(impl Connector + ?Sized),
    home: &Path,
    slot: u64,
    ready: bool,
) -> io::Result<Vec<CheckRecord>> {
    let records = history(home)?;
    if records
        .iter()
        .any(|entry| !entry.immediate && entry.slot == slot && !entry.retry)
    {
        return Ok(records);
    }
    let deadline = slot + GRACE;
    if usage::now() >= deadline {
        return Ok(records);
    }
    save_record(
        home,
        CheckRecord {
            slot,
            outcome: Outcome::Checking,
            retry: false,
            immediate: false,
        },
    )?;
    let outcome = if ready {
        connector
            .check(home, WindowCheck::Scheduled, deadline)
            .unwrap_or(Outcome::CheckFailed)
    } else {
        Outcome::Closed
    };
    let retry = match outcome {
        Outcome::ActiveUntil(end) => end < deadline,
        Outcome::Busy | Outcome::Closed | Outcome::CheckFailed => true,
        _ => false,
    };
    let records = save_record(
        home,
        CheckRecord {
            slot,
            outcome,
            retry,
            immediate: false,
        },
    )?;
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

pub(crate) fn run_due(
    connector: &(impl Connector + ?Sized),
    home: &Path,
    enabled_at: u64,
) -> Option<Vec<CheckRecord>> {
    run_due_at(connector, home, enabled_at, usage::now())
}

fn run_due_at(
    connector: &(impl Connector + ?Sized),
    home: &Path,
    enabled_at: u64,
    now: u64,
) -> Option<Vec<CheckRecord>> {
    let policy = connector.policy();
    let mut due_at = usage::read(home, None)
        .limits
        .and_then(|limits| limits.last_active_reset(policy.short_minutes))
        .unwrap_or(0)
        .max(enabled_at);
    let previous = match last_attempt(home) {
        Ok(previous) => previous,
        Err(error) => {
            diagnostics::event(
                "usage.automatic_window.attempt_read_failed",
                serde_json::json!({
                    "profile": diagnostics::profile(home), "error_kind": format!("{:?}", error.kind()),
                }),
            );
            return None;
        }
    };
    if let Some(previous) = previous
        && previous >= due_at
    {
        let failed = history(home).is_ok_and(|records| {
            records
                .iter()
                .find(|record| {
                    record.immediate
                        && (record.slot..=record.slot.saturating_add(GRACE)).contains(&previous)
                })
                .is_some_and(|record| record.outcome == Outcome::Failed)
        });
        // A failed turn can retry after polling again. The connector checks live
        // limits before each send, including after an ambiguous timeout.
        let delay = if failed {
            usage::REFRESH_SECONDS
        } else {
            policy.short_minutes.saturating_mul(60)
        };
        due_at = previous.saturating_add(delay);
    }
    if due_at > now {
        return None;
    }
    let outcome = match connector.check(
        home,
        WindowCheck::Immediate(due_at),
        now.saturating_add(GRACE),
    ) {
        Ok(outcome) => {
            diagnostics::event(
                "usage.automatic_window.checked",
                serde_json::json!({
                    "profile": diagnostics::profile(home), "due_at": due_at, "outcome": outcome,
                }),
            );
            outcome
        }
        Err(error) => {
            diagnostics::event(
                "usage.automatic_window.failed",
                serde_json::json!({
                    "profile": diagnostics::profile(home), "due_at": due_at,
                    "error_kind": format!("{:?}", error.kind()),
                }),
            );
            Outcome::CheckFailed
        }
    };
    match save_record(
        home,
        CheckRecord {
            slot: now,
            outcome,
            retry: false,
            immediate: true,
        },
    ) {
        Ok(records) => Some(records),
        Err(error) => {
            diagnostics::event(
                "usage.automatic_window.history_failed",
                serde_json::json!({
                    "profile": diagnostics::profile(home), "error_kind": format!("{:?}", error.kind()),
                }),
            );
            None
        }
    }
}

pub(crate) fn assess(
    policy: WindowPolicy,
    windows: impl Iterator<Item = usage::LimitWindow>,
    check: WindowCheck,
    now: u64,
) -> Result<u64, Outcome> {
    let mut short_window = None;
    let mut longer_available = None;
    for window in windows {
        if window.window_duration_mins == Some(policy.longer_minutes) {
            longer_available = Some(
                (0..100).contains(&window.used_percent)
                    || (window.used_percent == 100
                        && window.resets_at.is_some_and(|reset| reset <= now)),
            );
        }
        if window.window_duration_mins == Some(policy.short_minutes) {
            short_window = Some(window);
        }
    }
    let reset = match (check, short_window) {
        (WindowCheck::Immediate(due_at), None) => due_at,
        (WindowCheck::Immediate(due_at), Some(window))
            if window.is_idle_estimate(now)
                || (window.used_percent == 0 && window.resets_at.is_none()) => due_at,
        (_, Some(window)) => window.resets_at.ok_or(Outcome::Unconfirmed)?,
        (WindowCheck::Scheduled, None) => return Err(Outcome::Unconfirmed),
    };
    if reset > now {
        return Err(Outcome::ActiveUntil(reset));
    }
    if longer_available == Some(false)
        || (check == WindowCheck::Scheduled && longer_available.is_none())
    {
        return Err(Outcome::WeeklyUnavailable);
    }
    Ok(match check {
        WindowCheck::Scheduled => reset,
        WindowCheck::Immediate(due_at) => due_at.max(reset),
    })
}

fn last_attempt(home: &Path) -> io::Result<Option<u64>> {
    match fs::read_to_string(home.join("angelos-automatic-window")) {
        Ok(value) => value.trim().parse().map(Some).map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn reserve(home: &Path, due_at: u64, now: u64) -> io::Result<bool> {
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(home.join("angelos-automatic-window.lock"))?;
    lock.lock()?;
    if last_attempt(home)?.is_some_and(|previous| previous >= due_at) {
        return Ok(false);
    }
    accounts::write_atomic(
        &home.join("angelos-automatic-window"),
        now.to_string().as_bytes(),
    )?;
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
            fn check(&self, _: &Path, check: WindowCheck, _: u64) -> io::Result<Outcome> {
                assert_eq!(check, WindowCheck::Scheduled);
                self.0.set(self.0.get() + 1);
                Ok(Outcome::Completed)
            }
        }

        let home = tempfile::tempdir()?;
        let connector = Fixture(Cell::new(0));
        let slot = usage::now();
        save_record(
            home.path(),
            CheckRecord {
                slot,
                outcome: Outcome::Completed,
                retry: false,
                immediate: true,
            },
        )?;
        assert_eq!(
            check_scheduled(&connector, home.path(), slot, false)?
                .into_iter()
                .find(|record| !record.immediate)
                .unwrap()
                .outcome,
            Outcome::Closed
        );
        let records = check_scheduled(&connector, home.path(), slot, true)?;
        assert_eq!(records.len(), 2);
        assert!(
            records
                .iter()
                .all(|entry| entry.outcome == Outcome::Completed)
        );
        assert_eq!(
            check_scheduled(&connector, home.path(), slot, true)?,
            records
        );
        assert_eq!(connector.0.get(), 1);
        Ok(())
    }

    #[test]
    fn requires_the_same_expired_window_and_weekly_allowance() {
        let eligible_for = |short_reset, short_used, weekly_used| {
            assess(
                WindowPolicy {
                    short_minutes: 300,
                    longer_minutes: 10_080,
                },
                [
                    usage::LimitWindow {
                        precise_used_percent: None,
                        window_duration_mins: Some(300),
                        resets_at: short_reset,
                        used_percent: short_used,
                    },
                    usage::LimitWindow {
                        precise_used_percent: None,
                        window_duration_mins: Some(10_080),
                        resets_at: Some(300),
                        used_percent: weekly_used,
                    },
                ]
                .into_iter(),
                WindowCheck::Immediate(100),
                101,
            )
            .is_ok()
        };
        assert!(eligible_for(Some(100), 100, 50));
        assert!(eligible_for(Some(18_103), 0, 50));
        assert!(!eligible_for(Some(18_103), 1, 50));
        assert!(!eligible_for(Some(18_103), 0, 100));
        assert!(!eligible_for(Some(200), 0, 50));
        assert!(eligible_for(None, 0, 50));
        assert!(!eligible_for(None, 100, 50));
        assert!(!eligible_for(Some(100), 100, 100));
    }

    #[test]
    fn immediate_check_starts_idle_accounts_and_repeats_after_each_window() -> io::Result<()> {
        use std::cell::RefCell;

        struct Fixture(RefCell<Vec<u64>>);
        impl Connector for Fixture {
            fn policy(&self) -> WindowPolicy {
                WindowPolicy {
                    short_minutes: 300,
                    longer_minutes: 10_080,
                }
            }

            fn check(&self, home: &Path, check: WindowCheck, deadline: u64) -> io::Result<Outcome> {
                let WindowCheck::Immediate(due_at) = check else {
                    panic!("expected an immediate check")
                };
                self.0.borrow_mut().push(due_at);
                assert!(reserve(home, due_at, deadline - GRACE)?);
                Ok(Outcome::Completed)
            }
        }

        let profile = tempfile::tempdir()?;
        let connector = Fixture(RefCell::new(Vec::new()));
        let now = usage::now();
        let enabled_at = now - 60;
        let record = |used, reset| {
            usage::observe_codex(
                profile.path(),
                &serde_json::json!({
                    "method": "account/rateLimits/updated",
                    "params": {"rateLimits": {"primary": {
                        "usedPercent": used, "windowDurationMins": 300, "resetsAt": reset
                    }}}
                }),
            );
        };

        let initial = run_due_at(&connector, profile.path(), enabled_at, now).unwrap();
        assert_eq!(
            initial,
            [CheckRecord {
                slot: now,
                outcome: Outcome::Completed,
                retry: false,
                immediate: true
            }]
        );
        assert!(run_due_at(&connector, profile.path(), enabled_at, now + 60).is_none());
        assert_eq!(*connector.0.borrow(), [enabled_at]);

        let expiry = now + 17_999;
        record(4, expiry);
        assert!(run_due_at(&connector, profile.path(), enabled_at, expiry - 1).is_none());
        assert_eq!(*connector.0.borrow(), [enabled_at]);
        record(0, expiry + 18_000);
        let reopened = Fixture(RefCell::new(Vec::new()));
        assert_eq!(history(profile.path())?, initial);
        run_due_at(&reopened, profile.path(), enabled_at, expiry + 60);
        assert!(run_due_at(&reopened, profile.path(), enabled_at, expiry + 120).is_none());
        let final_history =
            run_due_at(&reopened, profile.path(), enabled_at, expiry + 60 + 18_000).unwrap();
        assert_eq!(*reopened.0.borrow(), [expiry, expiry + 60 + 18_000]);
        assert_eq!(
            final_history
                .iter()
                .map(|record| record.slot)
                .collect::<Vec<_>>(),
            [expiry + 60 + 18_000, expiry + 60, now]
        );
        assert_eq!(history(profile.path())?, final_history);

        let failed_profile = tempfile::tempdir()?;
        let retry = Fixture(RefCell::new(Vec::new()));
        assert!(reserve(failed_profile.path(), enabled_at, now)?);
        save_record(
            failed_profile.path(),
            CheckRecord {
                slot: now,
                outcome: Outcome::Failed,
                retry: false,
                immediate: true,
            },
        )?;
        assert!(run_due_at(&retry, failed_profile.path(), enabled_at, now + 59).is_none());
        assert!(run_due_at(&retry, failed_profile.path(), enabled_at, now + 60).is_some());
        assert!(run_due_at(&retry, failed_profile.path(), enabled_at, now + 120).is_none());
        assert_eq!(*retry.0.borrow(), [now + 60]);
        Ok(())
    }

    #[test]
    fn records_only_one_attempt_per_window_across_restarts() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        assert!(reserve(home.path(), 100, 101)?);
        assert!(!reserve(home.path(), 100, 102)?);
        assert!(!reserve(home.path(), 99, 102)?);
        assert!(reserve(home.path(), 102, 103)?);
        Ok(())
    }
}

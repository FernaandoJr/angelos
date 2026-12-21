use std::{io, path::Path, time::Duration};

use serde::Deserialize;

use super::{Grok, ProviderAdapter, UsageSource, profile_command};
use crate::usage::{self, AccountIdentity, LimitObservation, LimitPair, LimitWindow};

pub(super) struct GrokUsage;

impl UsageSource for GrokUsage {
    fn refresh_open_session(&self, home: &Path, manual: bool) -> io::Result<()> {
        self.refresh_closed_profile(home, manual)
    }

    fn refresh_closed_profile(&self, home: &Path, manual: bool) -> io::Result<()> {
        refresh_signed_profile(&Grok.locate()?, home, manual)
    }

    fn identity(&self, home: &Path) -> io::Result<Option<AccountIdentity>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct About {
            user_email: Option<String>,
            subscription_tier: Option<String>,
        }
        let about: About =
            serde_json::from_slice(&profile_output(&Grok.locate()?, home, "about")?)?;
        Ok(about
            .user_email
            .filter(|email| !email.trim().is_empty())
            .map(|email| AccountIdentity {
                email,
                plan_type: about.subscription_tier,
            }))
    }

    fn usage_conversation(&self, _home: &Path) -> Option<String> {
        None
    }

    fn session_open(&self, home: &Path) -> bool {
        std::fs::OpenOptions::new()
            .write(true)
            .open(home.join("angelos-session.lock"))
            .is_ok_and(|lock| matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
    }
}

pub(super) fn refresh_signed_profile(program: &Path, home: &Path, manual: bool) -> io::Result<()> {
    usage::refresh_with(home, manual, |home| {
        decode_usage(&profile_output(program, home, "usage")?)
    })
}

pub(super) fn profile_output(program: &Path, home: &Path, operation: &str) -> io::Result<Vec<u8>> {
    let mut command = profile_command(program, home);
    command.args([operation, "--json"]);
    command_output(command)
}

pub(super) fn command_output(mut command: std::process::Command) -> io::Result<Vec<u8>> {
    let (status, output) =
        crate::provider::cli_output::capture(&mut command, Duration::from_secs(15))?;
    if !status.success() {
        return Err(io::Error::other(crate::i18n::UiError::with_arg(
            "profileCliDataUnavailable",
            "provider",
            "Grok".to_owned(),
        )));
    }
    Ok(output)
}
fn decode_usage(stdout: &[u8]) -> io::Result<LimitObservation> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PlanUsage {
        status: String,
        used_percent: Option<f64>,
        resets_at: Option<String>,
    }
    let plan: PlanUsage = serde_json::from_slice(stdout)?;
    let Some(percent) = plan
        .used_percent
        .filter(|value| (0.0..=100.0).contains(value))
        .filter(|_| plan.status == "ok")
    else {
        return Err(crate::i18n::io_message(
            io::ErrorKind::Other,
            "usageUnavailable",
        ));
    };
    let resets_at = plan
        .resets_at
        .as_deref()
        .map(chrono::DateTime::parse_from_rfc3339)
        .transpose()
        .map_err(io::Error::other)?
        .and_then(|time| u64::try_from(time.timestamp()).ok());
    Ok(LimitObservation {
        primary_id: "grok-build".into(),
        pair: LimitPair {
            primary: Some(LimitWindow {
                used_percent: percent.round() as i32,
                precise_used_percent: Some(percent),
                window_duration_mins: None,
                resets_at,
            }),
            secondary: None,
        },
        other_limits: Default::default(),
    })
}

#[cfg(test)]
#[test]
fn native_quota_keeps_fractional_usage_without_guessing_a_period() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let limits = decode_usage(
        br#"{
        "status":"ok","plan":"fixture","period":null,"usedPercent":14.25,
        "resetsAt":"2026-12-27T01:15:46Z","payAsYouGo":{"mode":"disabled"},
        "partialFailure":null
    }"#,
    )?;
    usage::save_limits(fixture.path(), limits, false)?;
    let report = usage::read(fixture.path(), None).limits.unwrap().report(0);
    let group = &report["groups"][0];
    assert_eq!(group["limit_id"], "grok-build");
    assert_eq!(group["windows"][0]["used_percent"], 14);
    assert_eq!(group["windows"][0]["precise_used_percent"], 14.25);
    assert!(group["windows"][0]["duration_minutes"].is_null());
    assert!(group["windows"][0]["resets_at_unix_seconds"].is_u64());
    assert!(decode_usage(br#"{"status":"unavailable","usedPercent":0}"#).is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn live_session_is_reported_without_a_token_snapshot() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let lock = std::fs::File::create(home.path().join("angelos-session.lock"))?;
    assert!(!GrokUsage.session_open(home.path()));
    lock.lock()?;
    assert!(GrokUsage.session_open(home.path()));
    assert_eq!(GrokUsage.usage_conversation(home.path()), None);
    lock.unlock()?;
    assert!(!GrokUsage.session_open(home.path()));
    Ok(())
}

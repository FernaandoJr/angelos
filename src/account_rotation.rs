use std::io;

use serde::{Deserialize, Serialize};

use crate::{accounts::AccountId, usage::Limits};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Criterion {
    #[default]
    #[serde(alias = "queue")]
    Remaining,
    Reset,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(crate) struct Policy {
    pub enabled: bool,
    pub criterion: Criterion,
    pub remaining: Option<u8>,
    pub threshold_is_used: bool,
}

impl Policy {
    fn threshold(&self) -> f64 {
        self.remaining.map_or(0., |value| {
            let value = value.clamp(1, 99);
            f64::from(if self.threshold_is_used {
                100 - value
            } else {
                value
            })
        })
    }

    pub fn triggered(&self, limits: &Limits, now: u64) -> bool {
        if limits.observed_at == 0 || limits.stale(now) {
            return false;
        }
        self.windows_trigger(limits.windows(), now)
    }

    pub fn windows_trigger<'a>(
        &self,
        windows: impl Iterator<Item = &'a crate::usage::LimitWindow>,
        now: u64,
    ) -> bool {
        short_window(windows, now).is_some_and(|(remaining, _)| remaining <= self.threshold())
    }

    pub fn candidates<'a>(
        &self,
        profiles: impl Iterator<Item = &'a AccountId>,
        now: u64,
        snapshot: impl Fn(&AccountId) -> Option<&'a Limits>,
    ) -> Vec<&'a AccountId> {
        let mut candidates: Vec<_> = profiles
            .filter(|_| self.enabled)
            .filter_map(|id| {
                let limits = snapshot(id)?;
                if limits.observed_at == 0 || limits.stale(now) {
                    return None;
                }
                let (remaining, reset) = self.reserve_score(limits.windows(), now)?;
                Some((id, remaining, reset))
            })
            .collect();
        candidates.sort_unstable_by(|a, b| {
            let quota = b.1.total_cmp(&a.1);
            let reset = a.2.cmp(&b.2);
            match self.criterion {
                Criterion::Remaining => quota.then(reset),
                Criterion::Reset => reset.then(quota),
            }
            .then_with(|| a.0.cmp(b.0))
        });
        candidates.into_iter().map(|(id, _, _)| id).collect()
    }

    pub fn reserve_score<'a>(
        &self,
        windows: impl Iterator<Item = &'a crate::usage::LimitWindow>,
        now: u64,
    ) -> Option<(f64, u64)> {
        let mut short = None;
        for window in windows {
            let Some(reset) = window.resets_at.filter(|reset| *reset > now) else {
                continue;
            };
            let remaining = window.remaining_percent();
            match window.window_duration_mins {
                Some(300) if short.is_none() => short = Some((remaining, reset)),
                Some(10080) if remaining <= 0.0 => return None,
                _ => {}
            }
        }
        short.filter(|(remaining, _)| *remaining > self.threshold())
    }
}

fn short_window<'a>(
    mut windows: impl Iterator<Item = &'a crate::usage::LimitWindow>,
    now: u64,
) -> Option<(f64, u64)> {
    windows.find_map(|window| {
        let reset = window.resets_at?;
        (window.window_duration_mins == Some(300) && reset > now)
            .then(|| (window.remaining_percent(), reset))
    })
}

#[derive(Debug)]
pub(crate) struct RotationAttempt {
    pub(crate) account: AccountId,
    pub(crate) observation: Option<u64>,
    pub(crate) completed_turn: u64,
}

impl RotationAttempt {
    pub(crate) fn blocks(&self, next: &Self) -> bool {
        self.account == next.account
            && match self.observation {
                Some(_) => {
                    self.observation == next.observation
                        && self.completed_turn == next.completed_turn
                }
                None => self.completed_turn == next.completed_turn || next.completed_turn == 0,
            }
    }
}

pub(crate) fn reserve_profile(home: &std::path::Path) -> io::Result<std::fs::File> {
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(home.join("angelos-rotation-reserve.lock"))?;
    lock.try_lock().map_err(io::Error::from)?;
    Ok(lock)
}

pub(crate) mod desktop {
    use std::{
        fs,
        io::{self, BufRead, BufReader, Write},
        net::{SocketAddrV4, TcpListener, TcpStream},
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    };

    use futures_channel::mpsc;
    use serde::{Deserialize, Serialize};
    use uuid::Uuid;

    use crate::{accounts::AccountId, usage::Limits};

    #[derive(Deserialize, Serialize)]
    struct Endpoint {
        address: SocketAddrV4,
        token: Uuid,
    }

    #[derive(Deserialize, Serialize)]
    struct Request {
        token: Uuid,
        account: AccountId,
    }

    pub enum Event {
        Reading(AccountId, Option<Limits>, Option<TcpStream>),
        Provider(AccountId),
    }

    const EVENT_CAPACITY: usize = 32;

    struct Notifications {
        sender: mpsc::Sender<Event>,
        pending: std::collections::HashSet<AccountId>,
    }

    impl Notifications {
        fn post(&mut self, account: &str) {
            if !self.pending.contains(account)
                && self
                    .sender
                    .try_send(Event::Provider(account.to_owned()))
                    .is_ok()
            {
                self.pending.insert(account.to_owned());
            }
        }
    }

    static EVENTS: std::sync::Mutex<Option<Notifications>> = std::sync::Mutex::new(None);

    #[cfg(test)]
    #[test]
    fn repeated_refreshes_share_a_slot_and_a_full_queue_allows_retry() {
        let (sender, mut receiver) = mpsc::channel(1);
        let mut notifications = Notifications {
            sender,
            pending: Default::default(),
        };
        notifications.post("first");
        notifications.post("first");
        notifications.post("second");
        notifications.post("third");
        assert!(!notifications.pending.contains("third"));
        assert!(matches!(receiver.try_recv(), Ok(Event::Provider(id)) if id == "first"));
        notifications.post("third");
        assert!(notifications.pending.contains("third"));
        assert!(matches!(receiver.try_recv(), Ok(Event::Provider(id)) if id == "second"));
        assert!(matches!(receiver.try_recv(), Ok(Event::Provider(id)) if id == "third"));
    }

    pub fn notify(home: &Path) {
        if let Ok(mut events) = EVENTS.lock()
            && let Some(events) = events.as_mut()
        {
            events.post(crate::diagnostics::profile(home));
        }
    }

    pub fn received_notification(account: &str) {
        if let Ok(mut events) = EVENTS.lock()
            && let Some(events) = events.as_mut()
        {
            events.pending.remove(account);
        }
    }

    pub struct Listener {
        path: PathBuf,
        endpoint: Endpoint,
        stopped: Arc<AtomicBool>,
    }

    fn endpoint_path(data: &Path) -> PathBuf {
        data.join("account-rotation-endpoint.json")
    }

    impl Listener {
        pub fn start(data: &Path) -> io::Result<(Self, mpsc::Receiver<Event>)> {
            let socket = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
            let std::net::SocketAddr::V4(address) = socket.local_addr()? else {
                return Err(io::ErrorKind::InvalidData.into());
            };
            let endpoint = Endpoint {
                address,
                token: Uuid::new_v4(),
            };
            let path = endpoint_path(data);
            crate::accounts::write_json_atomic(&path, &endpoint)?;
            let stopped = Arc::new(AtomicBool::new(false));
            let listener = Self {
                path,
                endpoint,
                stopped: stopped.clone(),
            };
            let root = data.to_owned();
            let token = listener.endpoint.token;
            let (mut send, receive) = mpsc::channel(EVENT_CAPACITY);
            *EVENTS.lock().unwrap_or_else(|error| error.into_inner()) = Some(Notifications {
                sender: send.clone(),
                pending: Default::default(),
            });
            std::thread::Builder::new()
                .name("angelos-account-rotation".into())
                .spawn(move || {
                    for stream in socket.incoming() {
                        if stopped.load(Ordering::Acquire) || send.is_closed() {
                            break;
                        }
                        let Ok(stream) = stream else { break };
                        if let Ok(evaluation) = read_request(&root, token, stream)
                            && send
                                .try_send(evaluation)
                                .is_err_and(|error| error.is_disconnected())
                        {
                            break;
                        }
                    }
                })?;
            Ok((listener, receive))
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            self.stopped.store(true, Ordering::Release);
            *EVENTS.lock().unwrap_or_else(|error| error.into_inner()) = None;
            let _ = fs::remove_file(&self.path);
            let _ = TcpStream::connect_timeout(
                &self.endpoint.address.into(),
                Duration::from_millis(100),
            );
        }
    }

    fn read_request(data: &Path, token: Uuid, stream: TcpStream) -> io::Result<Event> {
        stream.set_read_timeout(Some(Duration::from_secs(1)))?;
        stream.set_write_timeout(Some(Duration::from_secs(1)))?;
        let request: Request = read_line(&stream)?;
        if request.token != token
            || !request
                .account
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let home = data.join("accounts").join(&request.account);
        Ok(Event::Reading(
            request.account,
            crate::usage::read(&home, None).limits,
            Some(stream),
        ))
    }

    fn read_line<T: serde::de::DeserializeOwned>(stream: &TcpStream) -> io::Result<T> {
        let mut line = Vec::new();
        use std::io::Read;
        BufReader::new(stream)
            .take(8192)
            .read_until(b'\n', &mut line)?;
        Ok(serde_json::from_slice(&line)?)
    }

    pub fn evaluate(data: &Path, account: &AccountId) -> io::Result<serde_json::Value> {
        let endpoint: Endpoint = serde_json::from_slice(&fs::read(endpoint_path(data))?)?;
        if !endpoint.address.ip().is_loopback() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut stream =
            TcpStream::connect_timeout(&endpoint.address.into(), Duration::from_secs(1))?;
        stream.set_write_timeout(Some(Duration::from_secs(1)))?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        let request = Request {
            token: endpoint.token,
            account: account.clone(),
        };
        writeln!(stream, "{}", serde_json::to_string(&request)?)?;
        read_line(&stream)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    #[test]
    fn concurrent_handoffs_cannot_reserve_the_same_profile() -> std::io::Result<()> {
        let candidate = tempfile::tempdir()?;
        let other = tempfile::tempdir()?;
        let first = reserve_profile(candidate.path())?;
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    assert_eq!(
                        reserve_profile(candidate.path()).unwrap_err().kind(),
                        std::io::ErrorKind::WouldBlock
                    );
                    let _different_profile = reserve_profile(other.path()).unwrap();
                })
                .join()
                .unwrap();
        });
        drop(first);
        reserve_profile(candidate.path())?;
        Ok(())
    }

    #[test]
    fn recovery_waits_for_new_work_even_if_the_source_reopens_and_quota_refreshes() {
        let attempt = |account: &str, observation, completed_turn| RotationAttempt {
            account: account.to_owned(),
            observation,
            completed_turn,
        };
        let recovered = attempt("source", None, 7);
        assert!(recovered.blocks(&attempt("source", Some(30), 7)));
        assert!(recovered.blocks(&attempt("source", Some(31), 0)));
        assert!(!recovered.blocks(&attempt("source", Some(31), 8)));
        assert!(!recovered.blocks(&attempt("different", Some(31), 0)));
        let inspected = attempt("source", Some(30), 7);
        assert!(inspected.blocks(&attempt("source", Some(30), 7)));
        assert!(!inspected.blocks(&attempt("source", Some(31), 7)));
    }

    #[test]
    fn expired_weekly_exhaustion_and_missing_weekly_data_do_not_block_a_reserve() {
        let policy = Policy::default();
        let window = |reset| crate::usage::LimitWindow {
            used_percent: 100,
            window_duration_mins: Some(10080),
            resets_at: reset,
            ..Default::default()
        };
        let short = crate::usage::LimitWindow {
            used_percent: 20,
            window_duration_mins: Some(300),
            resets_at: Some(300),
            ..Default::default()
        };
        assert_eq!(
            policy.reserve_score([&short].into_iter(), 200),
            Some((80., 300))
        );
        assert_eq!(
            policy.reserve_score([&window(Some(200)), &short].into_iter(), 200),
            Some((80., 300)),
        );
        assert_eq!(
            policy.reserve_score([&short, &window(Some(201))].into_iter(), 200),
            None
        );
    }

    fn limits(short: u8, weekly: u8, reset: u64, observed: u64) -> Limits {
        serde_json::from_value(json!({
            "observed_at": observed,
            "pair": {
                "primary": {"usedPercent": short, "windowDurationMins": 300, "resetsAt": reset},
                "secondary": {"usedPercent": weekly, "windowDurationMins": 10080, "resetsAt": 500}
            }
        }))
        .unwrap()
    }

    #[test]
    fn threshold_uses_only_the_five_hour_window_and_respects_the_basis() {
        let mut policy = Policy {
            remaining: Some(25),
            ..Policy::default()
        };
        assert!(!policy.triggered(&limits(74, 100, 300, 100), 101));
        assert!(policy.triggered(&limits(75, 0, 300, 100), 101));
        assert!(!policy.triggered(&limits(75, 0, 300, 100), 220));
        assert!(!policy.triggered(&limits(75, 0, 101, 100), 101));
        let weekly_only = serde_json::from_value(json!({
            "observed_at": 100,
            "pair": {"secondary": {"usedPercent": 100, "windowDurationMins": 10080, "resetsAt": 500}}
        }))
        .unwrap();
        assert!(!policy.triggered(&weekly_only, 101));
        assert!(policy.reserve_score(weekly_only.windows(), 101).is_none());
        policy.threshold_is_used = true;
        assert!(policy.triggered(&limits(25, 0, 300, 100), 101));
        assert!(!policy.triggered(&limits(24, 0, 300, 100), 101));
    }

    #[test]
    fn provider_policy_ranks_fresh_five_hour_reserves() {
        let mut policy = Policy {
            enabled: true,
            remaining: Some(25),
            ..Policy::default()
        };
        let readings = HashMap::from([
            ("earliest", limits(30, 20, 240, 200)),
            ("roomiest", limits(10, 10, 400, 200)),
            ("weekly_exhausted", limits(1, 100, 210, 200)),
            ("tie", limits(10, 10, 400, 200)),
            ("at_threshold", limits(75, 20, 221, 200)),
            ("stale", limits(1, 1, 222, 20)),
            ("expired", limits(1, 1, 201, 200)),
        ]);
        let ids = [
            "tie",
            "roomiest",
            "weekly_exhausted",
            "at_threshold",
            "stale",
            "expired",
            "earliest",
            "missing",
        ]
        .map(str::to_owned);
        for (criterion, order) in [
            (Criterion::Remaining, ["roomiest", "tie", "earliest"]),
            (Criterion::Reset, ["earliest", "roomiest", "tie"]),
        ] {
            policy.criterion = criterion;
            let ranked = policy.candidates(ids.iter(), 201, |id| readings.get(id.as_str()));
            assert_eq!(
                ranked.into_iter().map(String::as_str).collect::<Vec<_>>(),
                order
            );
        }
        policy.enabled = false;
        assert!(
            policy
                .candidates(ids.iter(), 201, |id| readings.get(id.as_str()))
                .is_empty()
        );
    }

    #[test]
    fn legacy_queue_policy_keeps_the_trigger_and_uses_five_hours() {
        let policy: Policy = serde_json::from_value(json!({
            "enabled": true, "criterion": "queue", "queue": ["source"],
            "paused": ["reserve"], "window": "weekly",
            "remaining": 25, "threshold_is_used": true
        }))
        .unwrap();
        assert!(policy.enabled);
        assert_eq!(policy.criterion, Criterion::Remaining);
        assert!(!policy.triggered(&limits(24, 100, 300, 200), 201));
        assert!(policy.triggered(&limits(25, 0, 300, 200), 201));
        let serialized = serde_json::to_value(policy).unwrap();
        for legacy in ["queue", "paused", "window"] {
            assert!(serialized.get(legacy).is_none());
        }
    }

    #[test]
    fn desktop_evaluation_replies_to_the_call_that_requested_it() -> std::io::Result<()> {
        use futures_core::Stream;
        use std::{
            io::Write,
            pin::Pin,
            task::{Context, Waker},
            time::{Duration, Instant},
        };

        let root = tempfile::tempdir()?;
        let profile = root.path().join("accounts/fixture");
        std::fs::create_dir_all(&profile)?;
        let policy = Policy {
            remaining: Some(25),
            ..Policy::default()
        };
        let initial = limits(74, 10, 300, 200);
        assert!(!policy.triggered(&initial, 201));
        std::fs::write(
            profile.join("angelos-rate-limits.json"),
            serde_json::to_vec(&limits(75, 10, 300, 201))?,
        )?;
        let (_listener, mut receiver) = desktop::Listener::start(root.path())?;
        let account = "fixture".to_owned();
        std::thread::scope(|scope| -> std::io::Result<()> {
            let response = scope.spawn(|| desktop::evaluate(root.path(), &account));
            let deadline = Instant::now() + Duration::from_secs(2);
            let mut cx = Context::from_waker(Waker::noop());
            loop {
                if let std::task::Poll::Ready(Some(desktop::Event::Reading(
                    id,
                    Some(snapshot),
                    Some(mut connection),
                ))) = Pin::new(&mut receiver).poll_next(&mut cx)
                {
                    assert_eq!(id, account);
                    assert!(policy.triggered(&snapshot, 201));
                    writeln!(
                        connection,
                        "{}",
                        json!({"chats":[{"status":"waiting_for_turn"}]})
                    )?;
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "request never reached the desktop"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(
                response.join().unwrap()?["chats"][0]["status"],
                "waiting_for_turn"
            );
            Ok(())
        })
    }
}

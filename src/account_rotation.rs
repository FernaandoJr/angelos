use serde::{Deserialize, Serialize};

use crate::{accounts::AccountId, usage::Limits};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Criterion {
    #[default]
    Queue,
    Remaining,
    Reset,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Window {
    #[default]
    Any,
    Short,
    Weekly,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub(crate) struct Policy {
    pub enabled: bool,
    pub queue: Vec<AccountId>,
    pub paused: Vec<AccountId>,
    pub criterion: Criterion,
    pub window: Window,
    pub remaining: Option<u8>,
    pub threshold_is_used: bool,
}

impl Policy {
    pub fn includes(&self, id: &AccountId) -> bool {
        self.enabled && self.queue.contains(id) && !self.paused.contains(id)
    }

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
        mut windows: impl Iterator<Item = &'a crate::usage::LimitWindow>,
        now: u64,
    ) -> bool {
        windows.any(|window| {
            let applicable = match self.window {
                Window::Any => true,
                Window::Short => window.window_duration_mins == Some(300),
                Window::Weekly => window.window_duration_mins == Some(10080),
            };
            applicable
                && window.resets_at.is_some_and(|reset| reset > now)
                && window.remaining_percent() <= self.threshold()
        })
    }

    pub fn candidates<'a>(
        &'a self,
        source: &AccountId,
        now: u64,
        snapshot: impl Fn(&AccountId) -> Option<&'a Limits>,
    ) -> Vec<&'a AccountId> {
        let Some(start) = self.queue.iter().position(|id| id == source) else {
            return Vec::new();
        };
        let mut candidates: Vec<_> = self
            .queue
            .iter()
            .skip(start + 1)
            .chain(&self.queue[..start])
            .filter(|id| self.enabled && !self.paused.contains(id))
            .filter_map(|id| {
                let limits = snapshot(id)?;
                if limits.observed_at == 0 || limits.stale(now) || self.triggered(limits, now) {
                    return None;
                }
                let remaining = limits
                    .windows()
                    .map(|window| window.remaining_percent())
                    .reduce(f64::min)?;
                let reset = limits
                    .windows()
                    .filter(|window| match self.window {
                        Window::Any => true,
                        Window::Short => window.window_duration_mins == Some(300),
                        Window::Weekly => window.window_duration_mins == Some(10080),
                    })
                    .filter_map(|window| window.resets_at)
                    .filter(|reset| *reset > now)
                    .min();
                (remaining > 0. && (self.criterion != Criterion::Reset || reset.is_some()))
                    .then_some((id, remaining, reset))
            })
            .collect();
        match self.criterion {
            Criterion::Queue => {}
            Criterion::Remaining => candidates.sort_by(|a, b| b.1.total_cmp(&a.1)),
            Criterion::Reset => candidates.sort_by_key(|candidate| candidate.2),
        }
        candidates.into_iter().map(|(id, _, _)| id).collect()
    }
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
    fn threshold_uses_the_selected_window_and_basis() {
        let mut policy = Policy {
            remaining: Some(25),
            window: Window::Short,
            ..Policy::default()
        };
        assert!(!policy.triggered(&limits(74, 100, 300, 100), 101));
        assert!(policy.triggered(&limits(75, 0, 300, 100), 101));
        assert!(!policy.triggered(&limits(75, 0, 300, 100), 220));
        assert!(!policy.triggered(&limits(75, 0, 101, 100), 101));
        policy.threshold_is_used = true;
        assert!(policy.triggered(&limits(25, 0, 300, 100), 101));
        assert!(!policy.triggered(&limits(24, 0, 300, 100), 101));
    }

    #[test]
    fn criteria_filter_paused_exhausted_and_stale_profiles() {
        let names = [
            "source",
            "first",
            "earliest",
            "roomiest",
            "paused",
            "exhausted",
            "stale",
        ];
        let queue: Vec<_> = names.into_iter().map(str::to_owned).collect();
        let mut policy = Policy {
            enabled: true,
            paused: vec!["paused".into()],
            queue,
            window: Window::Short,
            remaining: Some(25),
            ..Policy::default()
        };
        let readings = HashMap::from([
            ("first", limits(20, 71, 410, 200)),
            ("earliest", limits(30, 20, 240, 200)),
            ("roomiest", limits(10, 10, 400, 200)),
            ("paused", limits(1, 1, 220, 200)),
            ("exhausted", limits(75, 20, 221, 200)),
            ("stale", limits(1, 1, 222, 20)),
        ]);
        for (criterion, first) in [
            (Criterion::Queue, "first"),
            (Criterion::Remaining, "roomiest"),
            (Criterion::Reset, "earliest"),
        ] {
            policy.criterion = criterion;
            let ranked = policy.candidates(&"source".into(), 201, |id| readings.get(id.as_str()));
            assert_eq!(ranked.len(), 3);
            assert_eq!(ranked[0], first);
        }
    }

    #[test]
    fn equal_scores_follow_queue_order_and_wrap_after_current_profile() {
        let mut policy = Policy {
            enabled: true,
            queue: ["a", "b", "c"].map(str::to_owned).to_vec(),
            criterion: Criterion::Remaining,
            ..Policy::default()
        };
        let reading = limits(10, 10, 300, 200);
        let ranked = |policy: &Policy| {
            let readings = policy
                .queue
                .iter()
                .map(|id| (id.clone(), reading.clone()))
                .collect::<HashMap<_, _>>();
            policy
                .candidates(&"b".into(), 201, |id| readings.get(id))
                .into_iter()
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(ranked(&policy), ["c", "a"]);
        policy.paused.push("c".into());
        assert_eq!(ranked(&policy), ["a"]);
        policy.enabled = false;
        assert!(ranked(&policy).is_empty());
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
            window: Window::Short,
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

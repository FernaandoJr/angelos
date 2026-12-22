use std::{
    io,
    sync::{Mutex, MutexGuard},
};

use super::route::ProjectRoute;

pub(crate) enum State {
    Pending,
    Queued,
    Sending,
    Running(String),
    Cancelled,
    Completed(Vec<String>),
    Failed(String),
}

pub(crate) struct DelegationControl {
    state: Mutex<State>,
    route: Option<ProjectRoute>,
    #[cfg(feature = "whatsapp")]
    revoked: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl DelegationControl {
    pub(crate) fn new(route: Option<ProjectRoute>) -> Self {
        Self {
            state: Mutex::new(State::Pending),
            route,
            #[cfg(feature = "whatsapp")]
            revoked: None,
        }
    }

    #[cfg(feature = "whatsapp")]
    pub(crate) fn revocable(
        route: ProjectRoute,
        revoked: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        Self {
            revoked: Some(revoked),
            ..Self::new(Some(route))
        }
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.revoked() || matches!(*self.state(), State::Cancelled)
    }

    fn revoked(&self) -> bool {
        #[cfg(feature = "whatsapp")]
        if let Some(revoked) = &self.revoked {
            return revoked.load(std::sync::atomic::Ordering::Acquire);
        }
        false
    }

    pub(crate) fn mark_queued(&self) {
        let mut state = self.state();
        if matches!(*state, State::Pending) {
            *state = State::Queued;
        }
    }

    pub(crate) fn begin_send(&self) -> io::Result<()> {
        let cancelled = || io::Error::other("Delegação cancelada antes do envio.");
        if self.cancelled() {
            return Err(cancelled());
        }
        if let Some(route) = &self.route {
            route.verify()?;
        }
        let mut state = self.state();
        if self.revoked() || matches!(*state, State::Cancelled) {
            return Err(cancelled());
        }
        *state = State::Sending;
        Ok(())
    }

    pub(crate) fn mark_running(&self, turn: &str) {
        *self.state() = State::Running(turn.into());
    }

    pub(crate) fn cancel(&self) -> io::Result<()> {
        let mut state = self.state();
        match *state {
            State::Pending | State::Queued => {
                *state = State::Cancelled;
                Ok(())
            }
            State::Cancelled => Ok(()),
            _ => Err(io::Error::other("A delegação já saiu da fila.")),
        }
    }

    pub(crate) fn complete(&self, result: io::Result<Vec<String>>) {
        let mut state = self.state();
        if matches!(*state, State::Cancelled) {
            return;
        }
        *state = match result {
            Ok(messages) => State::Completed(messages),
            Err(error) => State::Failed(error.to_string()),
        };
    }
}

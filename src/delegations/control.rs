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

pub(crate) struct DelegationControl(Mutex<State>, Option<ProjectRoute>);

impl DelegationControl {
    pub(crate) fn new(route: Option<ProjectRoute>) -> Self {
        Self(Mutex::new(State::Pending), route)
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn cancelled(&self) -> bool {
        matches!(*self.state(), State::Cancelled)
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
        if let Some(route) = &self.1 {
            route.verify()?;
        }
        let mut state = self.state();
        if matches!(*state, State::Cancelled) {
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

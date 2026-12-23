use std::{
    io,
    sync::{Arc, Mutex},
    time::Duration,
};

use super::{Workspace, WorkspaceState};
use crate::{accounts, diagnostics, i18n::UiError, platform, project_sessions::ProjectSessions};
use gpui_kit::{AppContext, Context};
use serde_json::json;

struct SaveQueue<T> {
    pending: Mutex<Option<T>>,
    writer: Mutex<()>,
}

impl<T> Default for SaveQueue<T> {
    fn default() -> Self {
        Self {
            pending: Mutex::new(None),
            writer: Mutex::new(()),
        }
    }
}

impl<T> SaveQueue<T> {
    fn stage(&self, value: T) {
        *self
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(value);
    }

    fn flush(&self, save: impl FnOnce(&T) -> io::Result<()>) -> io::Result<()> {
        let _writer = self
            .writer
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let pending = self
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(value) = pending
            && let Err(error) = save(&value)
        {
            self.pending
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .get_or_insert(value);
            return Err(error);
        }
        Ok(())
    }

    fn commit(&self, value: &T, save: impl FnOnce(&T) -> io::Result<()>) -> io::Result<()> {
        let _writer = self
            .writer
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        save(value)?;
        self.pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct NavigationWrites {
    layout: SaveQueue<WorkspaceState>,
    sessions: SaveQueue<ProjectSessions>,
}

impl NavigationWrites {
    fn save_sessions(value: &ProjectSessions) -> io::Result<()> {
        value.save(&platform::data_dir()?)
    }

    pub(super) fn commit_sessions(&self, sessions: &ProjectSessions) -> io::Result<()> {
        self.sessions.commit(sessions, Self::save_sessions)
    }

    pub(crate) fn flush(&self) -> io::Result<()> {
        let sessions = self.sessions.flush(Self::save_sessions);
        let layout = self.layout.flush(accounts::save_workspace);
        sessions.and(layout)
    }
}

impl Workspace {
    pub(crate) fn navigation_writes(&self) -> Arc<NavigationWrites> {
        Arc::clone(&self.navigation_writes)
    }

    pub(super) fn stage_navigation_save(&mut self, tabs_changed: bool) {
        self.layout.git_panel_open = Some(self.git_panel.open);
        self.layout.selected_project = self.selected_project;
        if let Some(sessions) = self.project_sessions.as_mut()
            && (tabs_changed || sessions.selected_project != self.selected_project)
        {
            sessions.selected_project = self.selected_project;
            self.navigation_writes.sessions.stage(sessions.clone());
        }
        self.navigation_writes.layout.stage(self.layout.clone());
    }

    pub(super) fn queue_navigation_save(&mut self, tabs_changed: bool, cx: &mut Context<Self>) {
        self.stage_navigation_save(tabs_changed);
        let writes = self.navigation_writes();
        self.navigation_save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(35))
                .await;
            let result = cx.background_spawn(async move { writes.flush() }).await;
            let _ = this.update(cx, |this, cx| match result {
                Err(error) => {
                    diagnostics::event(
                        "workspace.navigation.save_failed",
                        json!({"kind": format!("{:?}", error.kind())}),
                    );
                    this.error = Some(UiError::context("workspaceSaveFailed", error));
                    cx.notify();
                }
                Ok(())
                    if matches!(
                        this.error,
                        Some(UiError::Context {
                            key: "workspaceSaveFailed",
                            ..
                        })
                    ) =>
                {
                    this.error = None;
                    cx.notify();
                }
                Ok(()) => {}
            });
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_navigation_coalesces_and_cannot_overwrite_a_confirmed_write() -> io::Result<()> {
        let queue = SaveQueue::default();
        let mut written = Vec::new();
        queue.stage(1);
        queue.stage(2);
        queue.flush(|value| {
            written.push(*value);
            Ok(())
        })?;
        queue.stage(3);
        queue.commit(&4, |value| {
            written.push(*value);
            Ok(())
        })?;
        queue.flush(|value| {
            written.push(*value);
            Ok(())
        })?;
        assert_eq!(written, [2, 4]);
        Ok(())
    }

    #[test]
    fn failed_rotation_commit_does_not_replace_the_saved_source_route() -> io::Result<()> {
        let data = tempfile::tempdir()?;
        let project = uuid::Uuid::new_v4();
        let worktree = uuid::Uuid::new_v4();
        let mut source = ProjectSessions::default();
        let session = source.projects.entry(project).or_default();
        let chat = session.new_chat("source".into(), Some(worktree));
        session.chat_mut(&chat).unwrap().thread = Some("saved-thread".into());
        source.save(data.path())?;
        let mut rotating = source.clone();
        rotating
            .projects
            .get_mut(&project)
            .unwrap()
            .chat_mut(&chat)
            .unwrap()
            .account = "reserve".into();
        let queue = SaveQueue::default();
        queue.stage(source);
        assert!(
            queue
                .commit(&rotating, |_| Err(io::ErrorKind::PermissionDenied.into()))
                .is_err()
        );
        queue.flush(|sessions| sessions.save(data.path()))?;
        let saved = ProjectSessions::load(data.path())?;
        let binding = &saved.projects[&project].chats()[&chat];
        assert_eq!(binding.account, "source");
        assert_eq!(binding.thread.as_deref(), Some("saved-thread"));
        assert_eq!(binding.worktree, Some(worktree));
        Ok(())
    }

    #[test]
    fn failed_navigation_flush_leaves_the_newest_snapshot_pending() -> io::Result<()> {
        let queue = SaveQueue::default();
        queue.stage(1);
        assert!(
            queue
                .flush(|_| Err(io::Error::other("simulated write failure")))
                .is_err()
        );
        queue.flush(|value| {
            assert_eq!(*value, 1);
            Ok(())
        })?;
        queue.stage(2);
        assert!(
            queue
                .flush(|_| {
                    queue.stage(3);
                    Err(io::Error::other("simulated write failure"))
                })
                .is_err()
        );
        queue.flush(|value| {
            assert_eq!(*value, 3);
            Ok(())
        })?;
        Ok(())
    }

    #[test]
    #[ignore = "timing comparison for durable navigation snapshot bursts"]
    fn benchmark_navigation_save_burst() -> io::Result<()> {
        use std::time::Instant;

        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("navigation.json");
        let snapshots: Vec<_> = (0..64)
            .map(|selected| serde_json::to_vec(&json!({
                "selected": selected,
                "conversations": (0..250).map(|id| format!("conversation-{id}")).collect::<Vec<_>>(),
            })))
            .collect::<Result<_, _>>()?;
        for _ in 0..3 {
            let start = Instant::now();
            for snapshot in &snapshots {
                accounts::write_atomic(&path, snapshot)?;
            }
            let synchronous = start.elapsed();
            let queue = SaveQueue::default();
            let start = Instant::now();
            for snapshot in &snapshots {
                queue.stage(snapshot.clone());
            }
            let foreground = start.elapsed();
            queue.flush(|snapshot| accounts::write_atomic(&path, snapshot))?;
            assert_eq!(&std::fs::read(&path)?, snapshots.last().unwrap());
            println!(
                "64 durable saves: {synchronous:?} -> {:?} total, {foreground:?} staging",
                start.elapsed()
            );
        }
        Ok(())
    }
}

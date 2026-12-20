use super::*;

impl Workspace {
    pub(crate) fn review_archive_batch(
        &mut self,
        project: crate::projects::Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = project.with_defaults(&self.layout.project_defaults);
        if self.archive_busy {
            return;
        }
        self.select_project(project.clone(), window, cx);
        self.archive_batch = Some((project.id, Vec::new()));
        self.archive_busy = true;
        let id = project.id;
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    project.archive_candidates(&crate::platform::data_dir()?)
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.archive_busy = false;
                if this
                    .archive_batch
                    .as_ref()
                    .is_some_and(|(current, _)| *current == id)
                {
                    match result {
                        Ok(rows) => this.archive_batch = Some((id, rows)),
                        Err(error) => this.set_io_error(error),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn confirm_archive_batch(
        &mut self,
        project: crate::projects::Project,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        use crate::projects::ArchiveStatus;
        if self.archive_busy {
            return;
        }
        let Some((id, rows)) = self.archive_batch.as_mut().filter(|(id, rows)| {
            *id == project.id
                && rows
                    .iter()
                    .any(|row| matches!(row.status, ArchiveStatus::Ready(_)))
        }) else {
            return;
        };
        let id = *id;
        let mut rows = std::mem::take(rows);
        self.archive_busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let target = project.clone();
            let result = cx
                .background_spawn(async move {
                    let data = crate::platform::data_dir()?;
                    target.archive_batch(&data, &mut rows);
                    Ok::<_, io::Error>(rows)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.archive_busy = false;
                this.schedule_workspace_scans(cx);
                match result {
                    Ok(rows) => {
                        if this.layout.selected_checkout.as_ref().is_some_and(|path| {
                            rows.iter().any(|row| {
                                matches!(row.status, ArchiveStatus::Archived)
                                    && (row.path == *path
                                        || path.to_str().is_some_and(|path| {
                                            live::same_recorded_path(path, &row.path)
                                        }))
                            })
                        }) {
                            this.layout.selected_checkout = None;
                            this.git_panel.preview = None;
                            this.persist(cx);
                        }
                        let archived = rows
                            .iter()
                            .filter(|row| matches!(row.status, ArchiveStatus::Archived))
                            .count();
                        diagnostics::event(
                            "projects.archive.batch",
                            json!({"project": id, "archived": archived, "total": rows.len()}),
                        );
                        if this
                            .archive_batch
                            .as_ref()
                            .is_some_and(|(current, _)| *current == id)
                        {
                            this.archive_batch = Some((id, rows));
                        }
                    }
                    Err(error) => this.set_io_error(error),
                }
                this.refresh_project(project, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn restore_checkout(
        &mut self,
        project: crate::projects::Project,
        record: crate::projects::ManagedCheckout,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.archive_busy {
            return;
        }
        self.archive_busy = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let target = project.clone();
            let result = cx
                .background_spawn(async move {
                    target.restore_checkout(&crate::platform::data_dir()?, &record)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.archive_busy = false;
                this.schedule_workspace_scans(cx);
                diagnostics::event(
                    "projects.archive.finished",
                    json!({"project": project.id, "restore": true, "ok": result.is_ok()}),
                );
                if let Err(error) = result {
                    this.set_io_error(error);
                }
                this.refresh_project(project, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn remove_archived_branch(
        &mut self,
        project: crate::projects::Project,
        workspace: Uuid,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let project = project.with_defaults(&self.layout.project_defaults);
        if self.archive_busy {
            return;
        }
        let key = (project.id, workspace);
        let reviewed = self.branch_removal.take() == Some(key);
        self.archive_busy = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let target = project.clone();
            let result = cx.background_spawn(async move {
                target.remove_archived_branch(&crate::platform::data_dir()?, workspace, reviewed)
            }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.archive_busy = false;
                diagnostics::event("projects.archive.branch", json!({
                    "project": project.id, "workspace": workspace, "reviewed": reviewed, "ok": result.is_ok(),
                }));
                match result {
                    Ok(()) if reviewed => this.refresh_project(project, window, cx),
                    Ok(()) if this.selected_project == Some(key.0) && this.show_archived => this.branch_removal = Some(key),
                    Ok(()) => {}
                    Err(error) => this.set_io_error(error),
                }
                cx.notify();
            });
        }).detach();
    }
}

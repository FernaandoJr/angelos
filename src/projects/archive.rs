use std::{fs, io, path::Path, sync::OnceLock};

use rayon::prelude::*;
use uuid::Uuid;

use super::{
    ActivityGuard, ArchiveCandidate, ArchiveStatus, CheckoutPhase, ManagedCheckout, Project,
    lock_file, safe_directory_name,
};
use crate::{
    diagnostics::ProjectOperation,
    git::{Checkout, Repository},
};

impl Project {
    #[cfg(test)]
    pub(crate) fn archive_preview(&self, data: &Path, path: &Path) -> io::Result<ManagedCheckout> {
        let path = path.canonicalize()?;
        let mut record = self
            .managed_checkout_at(data, &path)?
            .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Other, "checkoutNotManaged"))?;
        let (_, row, link) = self.archive_target(&record)?;
        link.verify_clean_for_archive()?;
        record.head = row.head;
        Ok(record)
    }

    pub(crate) fn scan_enabled(&self, global: bool) -> bool {
        self.preferences.scan_workspaces.unwrap_or(global)
    }

    pub(crate) fn archive_count(&self, data: &Path) -> io::Result<usize> {
        Ok(self
            .archive_candidates(data)?
            .into_iter()
            .filter(|row| matches!(row.status, ArchiveStatus::Ready(_)))
            .count())
    }

    pub(crate) fn archive_candidates(&self, data: &Path) -> io::Result<Vec<ArchiveCandidate>> {
        // Only the final archive needs an exclusive lock during Git operations.
        let idle = ActivityGuard::exclusive(self.open_activity_lock(data)?).is_ok();
        let repo =
            self.validate_repository(Repository::discover_for_preview(&self.primary_checkout)?)?;
        let worktree_admin = repo.common_dir.join("worktrees");
        let rows = self.map_visible_checkouts(data, repo.checkouts()?, |row, managed| {
            (row, managed.map(|result| result.cloned()))
        })?;
        let check = |(row, managed): (Checkout, Option<io::Result<ManagedCheckout>>)| {
            let result = match managed {
                None => Err(crate::i18n::io_message(
                    io::ErrorKind::Other,
                    "primaryCheckoutPreserved",
                )),
                Some(_) if !idle => Err(crate::i18n::io_message(
                    io::ErrorKind::Other,
                    "projectActivityInProgress",
                )),
                Some(record) => record.and_then(|mut preview| {
                    Self::validate_archive_row(&row, &preview)?;
                    Repository::inspect_archive_preview(
                        &row.path,
                        |git_dir| {
                            git_dir.parent() == Some(worktree_admin.as_path())
                                && Self::archive_marker_matches(git_dir, &preview).unwrap_or(false)
                        },
                        |link| Self::validate_archive_identity(&repo, link, &preview),
                    )?;
                    preview.head = row.head.clone();
                    Ok(preview)
                }),
            };
            ArchiveCandidate {
                title: row
                    .name
                    .or_else(|| {
                        row.branch
                            .map(|branch| branch.trim_start_matches("refs/heads/").to_owned())
                    })
                    .unwrap_or_else(|| "HEAD".into()),
                path: row.path,
                status: match result {
                    Ok(preview) => ArchiveStatus::Ready(preview),
                    Err(error) => ArchiveStatus::Blocked(error.into()),
                },
            }
        };
        if idle
            && rows
                .iter()
                .filter(|(_, record)| matches!(record, Some(Ok(_))))
                .take(2)
                .count()
                == 2
        {
            static WORKERS: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
            let workers = WORKERS.get_or_init(|| {
                let workers =
                    std::thread::available_parallelism().map_or(4, |count| count.get().min(12));
                rayon::ThreadPoolBuilder::new()
                    .num_threads(workers)
                    .build()
                    .ok()
            });
            if let Some(pool) = workers {
                return Ok(pool.install(|| rows.into_par_iter().map(check).collect()));
            }
        }
        Ok(rows.into_iter().map(check).collect())
    }

    pub(crate) fn archive_batch(&self, data: &Path, rows: &mut [ArchiveCandidate]) {
        for row in rows {
            if let ArchiveStatus::Ready(preview) = &row.status {
                row.status = match self.archive_checkout(data, preview) {
                    Ok(()) => ArchiveStatus::Archived,
                    Err(error) => ArchiveStatus::Blocked(error.into()),
                };
            }
        }
    }

    pub(super) fn archive_target(
        &self,
        record: &ManagedCheckout,
    ) -> io::Result<(Repository, Checkout, Repository)> {
        let repo = self.repository()?;
        let row = repo
            .checkouts()?
            .into_iter()
            .skip(1)
            .find(|row| {
                row.path
                    .canonicalize()
                    .is_ok_and(|path| path == record.path)
            })
            .ok_or_else(|| {
                crate::i18n::io_message(io::ErrorKind::Other, "linkedCheckoutUnavailable")
            })?;
        let link = Self::verify_archive_target(&repo, &row, record)?;
        Ok((repo, row, link))
    }

    fn verify_archive_target(
        repo: &Repository,
        row: &Checkout,
        record: &ManagedCheckout,
    ) -> io::Result<Repository> {
        Self::validate_archive_row(row, record)?;
        let link = Repository::discover(&row.path)?;
        Self::validate_archive_identity(repo, &link, record)?;
        Ok(link)
    }

    fn validate_archive_row(row: &Checkout, record: &ManagedCheckout) -> io::Result<()> {
        if row.bare
            || row.locked
            || row.prunable
            || row.head.is_none()
            || row.branch.as_deref() != Some(&record.branch)
        {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "checkoutLockedOrChanged",
            ));
        }
        Ok(())
    }

    fn validate_archive_identity(
        repo: &Repository,
        link: &Repository,
        record: &ManagedCheckout,
    ) -> io::Result<()> {
        if link.root != record.path
            || link.common_dir != repo.common_dir
            || link.git_dir == repo.git_dir
            || !Self::archive_marker_matches(&link.git_dir, record)?
        {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "checkoutIdentityChanged",
            ));
        }
        Ok(())
    }

    fn archive_marker_matches(git_dir: &Path, record: &ManagedCheckout) -> io::Result<bool> {
        Ok(fs::read_to_string(git_dir.join("angelos-workspace"))? == record.id.to_string())
    }

    pub(crate) fn archive_checkout(
        &self,
        data: &Path,
        preview: &ManagedCheckout,
    ) -> io::Result<()> {
        ProjectOperation::run("worktree.archive", Some(self.id), Some(preview.id), |op| {
            let _activity =
                ActivityGuard::exclusive(self.open_activity_lock(data)?).map_err(|error| {
                    io::Error::other(crate::i18n::UiError::with_arg(
                        "projectSessionOpen",
                        "detail",
                        error.to_string(),
                    ))
                })?;
            let state = self.checkout_state(data);
            let _lock = lock_file(&state.join("create.lock"))?;
            let mut record = ManagedCheckout::load(&state, preview.id)?;
            if record.phase != CheckoutPhase::Ready
                || record.path != preview.path
                || record.branch != preview.branch
            {
                return Err(crate::i18n::io_message(
                    io::ErrorKind::Other,
                    "workspaceChangedAfterReview",
                ));
            }
            let (repo, row, link) = self.archive_target(&record)?;
            if row.head != preview.head {
                return Err(crate::i18n::io_message(
                    io::ErrorKind::Other,
                    "workspaceCommitChangedAfterReview",
                ));
            }
            op.stage("check_clean");
            link.verify_clean_for_archive()?;
            record.head = row.head;
            record.phase = CheckoutPhase::Archiving;
            record.save(&state)?;
            op.stage("git_remove");
            if let Err(error) = repo.remove_checkout(&row.path) {
                if self.archive_target(&record).is_ok() {
                    record.phase = CheckoutPhase::Ready;
                    record.save(&state)?;
                }
                return Err(error);
            }
            if record.path.try_exists()?
                || repo.checkouts()?.iter().any(|entry| entry.path == row.path)
            {
                return Err(crate::i18n::io_message(
                    io::ErrorKind::Other,
                    "archivedCheckoutStillRegistered",
                ));
            }
            op.stage("persist");
            record.phase = CheckoutPhase::Archived;
            record.save(&state)
        })
    }

    pub(crate) fn restore_checkout(
        &self,
        data: &Path,
        preview: &ManagedCheckout,
    ) -> io::Result<()> {
        ProjectOperation::run("worktree.restore", Some(self.id), Some(preview.id), |op| {
            let id = preview.id;
            let missing = preview.phase == CheckoutPhase::Ready;
            let _activity = if missing {
                Some(
                    ActivityGuard::exclusive(self.open_activity_lock(data)?).map_err(|_| {
                        crate::i18n::io_message(
                            io::ErrorKind::Other,
                            "workspaceRestoreRequiresIdle",
                        )
                    })?,
                )
            } else {
                None
            };
            let state = self.checkout_state(data);
            let _lock = lock_file(&state.join("create.lock"))?;
            let mut record = ManagedCheckout::load(&state, id)?;
            if record.phase != preview.phase
                || (!missing && record.phase != CheckoutPhase::Archived)
                || record.path != preview.path
                || record.branch != preview.branch
                || !record
                    .path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(safe_directory_name)
                || !matches!(fs::symlink_metadata(&record.path), Err(e) if e.kind() == io::ErrorKind::NotFound)
                || record
                    .path
                    .parent()
                    .is_none_or(|parent| parent.canonicalize().as_deref().ok() != Some(parent))
            {
                return Err(crate::i18n::io_message(
                    io::ErrorKind::Other,
                    "workspaceOriginalDestinationUnavailable",
                ));
            }
            let repo = self.repository()?;
            if missing {
                if repo.checkouts()?.iter().any(|row| {
                    row.path.file_name() == record.path.file_name()
                        || row.branch.as_ref() == Some(&record.branch)
                }) {
                    return Err(crate::i18n::io_message(
                        io::ErrorKind::Other,
                        "worktreeStillRegistered",
                    ));
                }
                record.head.clone_from(&preview.head);
            }
            let head = record.head.as_deref().ok_or_else(|| {
                crate::i18n::io_message(io::ErrorKind::Other, "workspaceCommitUnavailable")
            })?;
            let branch = record.branch.strip_prefix("refs/heads/").ok_or_else(|| {
                crate::i18n::io_message(io::ErrorKind::Other, "invalidArchivedBranch")
            })?;
            let recreate = match repo.resolve_creation(branch, None) {
                Ok(current) if current == head => false,
                Err(_)
                    if !missing
                        && repo.archived_commit(id, branch).as_deref().ok() == Some(head) =>
                {
                    true
                }
                _ => {
                    return Err(crate::i18n::io_message(
                        io::ErrorKind::Other,
                        "branchChangedOrUnavailable",
                    ));
                }
            };
            let head = head.to_owned();
            record.phase = CheckoutPhase::Restoring;
            record.save(&state)?;
            op.stage("git_add");
            if let Err(error) = repo.add_checkout(
                &record.path,
                branch,
                recreate.then_some(&head),
                &record.creation_lock_reason(),
            ) {
                self.reconcile_checkout(&state, &mut record)?;
                return Err(error);
            }
            op.stage("verify");
            if !self.finish_locked_creation(&repo, &state, &mut record)? {
                return Err(crate::i18n::io_message(
                    io::ErrorKind::Other,
                    "restoredCheckoutNeedsReview",
                ));
            }
            Ok(())
        })
    }

    pub(crate) fn remove_archived_branch(
        &self,
        data: &Path,
        id: Uuid,
        reviewed: bool,
    ) -> io::Result<()> {
        ProjectOperation::run(
            if reviewed {
                "branch.remove"
            } else {
                "branch.review"
            },
            Some(self.id),
            Some(id),
            |op| {
                let _activity = reviewed
                    .then(|| -> io::Result<_> {
                        ActivityGuard::exclusive(self.open_activity_lock(data)?).map_err(|error| {
                            io::Error::other(crate::i18n::UiError::with_arg(
                                "projectInUse",
                                "detail",
                                error.to_string(),
                            ))
                        })
                    })
                    .transpose()?;
                let state = self.checkout_state(data);
                let _lock = lock_file(&state.join("create.lock"))?;
                let record = ManagedCheckout::load(&state, id)?;
                if record.phase != CheckoutPhase::Archived {
                    return Err(crate::i18n::io_message(
                        io::ErrorKind::Other,
                        "workspaceMustBeArchived",
                    ));
                }
                let branch = record.branch.strip_prefix("refs/heads/").ok_or_else(|| {
                    crate::i18n::io_message(io::ErrorKind::Other, "invalidArchivedBranch")
                })?;
                let head = record.head.as_deref().ok_or_else(|| {
                    crate::i18n::io_message(io::ErrorKind::Other, "archivedCommitUnavailable")
                })?;
                let base = self.preferences.base.as_deref().unwrap_or("HEAD");
                op.stage("check_merge");
                let repo = self.repository()?;
                if reviewed {
                    repo.delete_archived_branch(id, branch, head, base)
                } else {
                    repo.verify_merged_branch(branch, head, base)
                }
            },
        )
    }
}

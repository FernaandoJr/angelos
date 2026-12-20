use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    accounts,
    diagnostics::ProjectOperation,
    git::{Checkout, Repository},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Project {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) primary_checkout: PathBuf,
    pub(crate) common_dir: PathBuf,
    #[serde(default)]
    repository_id: Option<Uuid>,
    #[serde(default)]
    previous_primary_checkouts: Vec<PathBuf>,
    #[serde(default)]
    pub(crate) hidden: bool,
    #[serde(default)]
    pub(crate) identity: crate::project_identity::Identity,
    #[serde(default)]
    imported_checkouts: Vec<PathBuf>,
    #[serde(default)]
    pub(crate) preferences: ProjectPreferences,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct ProjectPreferences {
    #[serde(default)]
    pub(crate) hide_external: Option<bool>,
    pub(crate) scan_workspaces: Option<bool>,
    pub(crate) default_agent: Option<accounts::AccountId>,
    pub(crate) base: Option<String>,
    pub(crate) worktree_root: Option<PathBuf>,
    pub(crate) branch_prefix: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ManagedCheckout {
    pub(crate) id: Uuid,
    #[serde(default)]
    pub(crate) name: Option<String>,
    pub(crate) path: PathBuf,
    pub(crate) branch: String,
    pub(crate) head: Option<String>,
    pub(crate) phase: CheckoutPhase,
}

#[derive(Clone)]
pub(crate) struct CheckoutCreation {
    pub(crate) project: Uuid,
    pub(crate) branch: String,
    pub(crate) base: Option<String>,
    pub(crate) requested_name: Option<String>,
    pub(crate) workspace: ManagedCheckout,
}

pub(crate) struct ArchiveCandidate {
    pub(crate) title: String,
    pub(crate) path: PathBuf,
    pub(crate) status: ArchiveStatus,
}

pub(crate) enum ArchiveStatus {
    Ready(ManagedCheckout),
    Blocked(crate::i18n::UiError),
    Archived,
}

pub(crate) struct ActivityGuard(fs::File);

impl ActivityGuard {
    fn exclusive(file: fs::File) -> Result<Self, fs::TryLockError> {
        file.try_lock()?;
        Ok(Self(file))
    }
}

impl Drop for ActivityGuard {
    fn drop(&mut self) {
        // A descriptor inherited across fork can outlive this handle until exec.
        let _ = self.0.unlock();
    }
}

#[cfg(all(test, unix))]
#[test]
fn dropping_an_activity_guard_unlocks_duplicated_descriptors() -> io::Result<()> {
    let file = tempfile::NamedTempFile::new()?;
    let guard = ActivityGuard::exclusive(file.reopen()?)?;
    let inherited = guard.0.try_clone()?;
    let next = file.reopen()?;
    assert!(matches!(next.try_lock(), Err(fs::TryLockError::WouldBlock)));
    drop(guard);
    next.try_lock()?;
    drop(inherited);
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CheckoutPhase {
    Creating,
    Ready,
    Archiving,
    Archived,
    Restoring,
}

impl Project {
    pub(crate) fn with_defaults(mut self, defaults: &ProjectPreferences) -> Self {
        let prefs = &mut self.preferences;
        prefs.hide_external = prefs.hide_external.or(defaults.hide_external);
        if prefs.base.is_none() {
            prefs.base.clone_from(&defaults.base);
        }
        if prefs.worktree_root.is_none() {
            prefs.worktree_root.clone_from(&defaults.worktree_root);
        }
        if prefs.branch_prefix.is_none() {
            prefs.branch_prefix.clone_from(&defaults.branch_prefix);
        }
        self
    }

    pub(crate) fn previous_checkout_paths(&self, current: &Path) -> &[PathBuf] {
        if current == self.primary_checkout {
            &self.previous_primary_checkouts
        } else {
            &[]
        }
    }

    pub(crate) fn current_checkout<'a>(&'a self, path: &'a Path) -> &'a Path {
        if self.previous_primary_checkouts.iter().any(|previous| {
            previous == path
                || path
                    .to_str()
                    .is_some_and(|path| crate::live::same_recorded_path(path, previous))
        }) {
            &self.primary_checkout
        } else {
            path
        }
    }

    pub(crate) fn session_guard(&self, data: &Path) -> io::Result<ActivityGuard> {
        let guard = self.open_activity_lock(data)?;
        guard.try_lock_shared().map_err(|error| {
            io::Error::other(crate::i18n::UiError::with_arg(
                "projectMaintenance",
                "detail",
                error.to_string(),
            ))
        })?;
        Ok(ActivityGuard(guard))
    }

    fn open_activity_lock(&self, data: &Path) -> io::Result<fs::File> {
        let state = self.checkout_state(data);
        crate::platform::create_data_dir(&state)?;
        fs::OpenOptions::new()
            .write(true)
            .read(true)
            .create(true)
            .truncate(false)
            .open(state.join("activity.lock"))
    }
    #[cfg(test)]
    pub(crate) fn create_checkout_in(
        &self,
        data: &Path,
        branch: &str,
        base: Option<&str>,
        name: Option<&str>,
    ) -> io::Result<Vec<Checkout>> {
        let plan = self.preview_creation(data, branch, base, name)?;
        self.create_reviewed_checkout(data, plan)
    }

    pub(crate) fn preview_creation(
        &self,
        data: &Path,
        branch: &str,
        base: Option<&str>,
        name: Option<&str>,
    ) -> io::Result<CheckoutCreation> {
        let state = self.checkout_state(data);
        crate::platform::create_data_dir(&state)?;
        let _lock = lock_file(&state.join("create.lock"))?;
        self.plan_checkout(data, Uuid::new_v4(), Some(branch), base, name)
    }

    fn plan_checkout(
        &self,
        data: &Path,
        id: Uuid,
        branch: Option<&str>,
        base: Option<&str>,
        name: Option<&str>,
    ) -> io::Result<CheckoutCreation> {
        let root = self.named_checkout_root(data)?;
        let repo = self.repository()?;
        let records = self.managed_checkouts(data)?;
        let refs = if branch.is_none() {
            crate::git::run(
                &repo.root,
                &["for-each-ref", "--format=%(refname)", "refs/heads"],
            )?
        } else {
            Vec::new()
        };
        let refs = String::from_utf8_lossy(&refs);
        let requested_name = name
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        let (generated, path, branch) = choose_checkout_name(
            &root,
            &records,
            refs.lines(),
            branch,
            std::iter::repeat_with(generated_checkout_name).take(128),
        )?;
        let head = repo.resolve_creation(&branch, base)?;
        crate::git::validate_checkout_root(&path)?;
        Ok(CheckoutCreation {
            project: self.id,
            workspace: ManagedCheckout {
                id,
                name: requested_name.clone().or(Some(generated)),
                path,
                branch: format!("refs/heads/{branch}"),
                head: Some(head),
                phase: CheckoutPhase::Creating,
            },
            requested_name,
            branch,
            base: base.map(str::to_owned),
        })
    }

    fn named_checkout_root(&self, data: &Path) -> io::Result<PathBuf> {
        let state = self.checkout_state(data);
        let base = self
            .preferences
            .worktree_root
            .clone()
            .unwrap_or_else(|| data.join("worktrees"));
        crate::git::validate_checkout_root(&base)?;
        crate::platform::create_data_dir(&base)?;
        let base = base.canonicalize()?;
        let _lock = lock_file(&base.join(".angelos-projects.lock"))?;
        let saved = state.join("project-directory");
        let name = match fs::read_to_string(&saved) {
            Ok(name) if safe_directory_name(&name) => name,
            Ok(_) => {
                return Err(crate::i18n::io_message(
                    io::ErrorKind::InvalidData,
                    "invalidPath",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let repo_name = self
                    .primary_checkout
                    .file_name()
                    .and_then(|name| name.to_str());
                project_directory_name(repo_name.unwrap_or(&self.name))
            }
            Err(error) => return Err(error),
        };
        for number in 1..=1024 {
            let candidate = if number == 1 {
                name.clone()
            } else {
                format!("{name}-{number}")
            };
            let path = base.join(candidate);
            let owner = self.id.to_string();
            match fs::create_dir(&path) {
                Ok(()) => {
                    accounts::write_atomic(&path.join(".angelos-project"), owner.as_bytes())?;
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    if !fs::symlink_metadata(&path)?.is_dir()
                        || path.canonicalize()? != path
                        || fs::read_to_string(path.join(".angelos-project"))
                            .as_deref()
                            .ok()
                            != Some(owner.as_str())
                    {
                        continue;
                    }
                }
                Err(error) => return Err(error),
            }
            if !saved.try_exists()? {
                let folder = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or_else(|| {
                        crate::i18n::io_message(io::ErrorKind::InvalidData, "invalidPath")
                    })?;
                accounts::write_atomic(&saved, folder.as_bytes())?;
            }
            return Ok(path);
        }
        Err(crate::i18n::io_message(
            io::ErrorKind::AlreadyExists,
            "workspaceDestinationBusy",
        ))
    }

    /// Reserve a stable managed checkout for the chat, including when a launch
    /// is retried after Git succeeded but the chat state was not yet saved.
    pub(crate) fn ensure_chat_checkout(
        &self,
        data: &Path,
        chat: Uuid,
    ) -> io::Result<ManagedCheckout> {
        let state = self.checkout_state(data);
        crate::platform::create_data_dir(&state)?;
        let _lock = lock_file(&state.join("create.lock"))?;
        match ManagedCheckout::load(&state, chat) {
            Ok(mut checkout) => {
                self.reconcile_checkout(&state, &mut checkout)?;
                if checkout.phase != CheckoutPhase::Ready {
                    return Err(crate::i18n::io_message(
                        io::ErrorKind::Other,
                        "workspaceCheckoutRecordNeedsReview",
                    ));
                }
                self.resolve_checkout(&checkout.path)?;
                Ok(checkout)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                ProjectOperation::run("worktree.create", Some(self.id), Some(chat), |op| {
                    let plan = self.plan_checkout(
                        data,
                        chat,
                        None,
                        Some(self.preferences.base.as_deref().unwrap_or("HEAD")),
                        None,
                    )?;
                    self.create_checkout_locked(&state, plan, op)
                })
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) fn create_reviewed_checkout(
        &self,
        data: &Path,
        plan: CheckoutCreation,
    ) -> io::Result<Vec<Checkout>> {
        ProjectOperation::run(
            "worktree.create",
            Some(self.id),
            Some(plan.workspace.id),
            |op| {
                let state = self.checkout_state(data);
                crate::platform::create_data_dir(&state)?;
                let _lock = lock_file(&state.join("create.lock"))?;
                if self
                    .managed_checkouts(data)?
                    .iter()
                    .any(|record| record.path == plan.workspace.path)
                {
                    return Err(crate::i18n::io_message(
                        io::ErrorKind::Other,
                        "workspaceDestinationBusy",
                    ));
                }
                self.create_checkout_locked(&state, plan, op)?;
                self.visible_checkouts(data)
            },
        )
    }

    fn create_checkout_locked(
        &self,
        state: &Path,
        plan: CheckoutCreation,
        op: &mut ProjectOperation,
    ) -> io::Result<ManagedCheckout> {
        if plan.project != self.id {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "workspaceReviewWrongProject",
            ));
        }
        let repo = self.repository()?;
        let head = repo.resolve_creation(&plan.branch, plan.base.as_deref())?;
        let mut managed = plan.workspace;
        if managed.head.as_deref() != Some(&head) {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "workspaceSourceChanged",
            ));
        }
        let root = managed.path.parent().ok_or_else(|| {
            crate::i18n::io_message(io::ErrorKind::Other, "invalidCloneDestination")
        })?;
        if root.canonicalize().as_deref().ok() != Some(root)
            || fs::read_to_string(root.join(".angelos-project"))
                .as_deref()
                .ok()
                != Some(self.id.to_string().as_str())
        {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "workspaceDestinationChanged",
            ));
        }
        let id = managed.id;
        if path_occupied(&managed.path)? || state.join(format!("{id}.json")).try_exists()? {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "workspaceDestinationBusy",
            ));
        }
        op.stage("reserve");
        managed.save(state)?;
        op.stage("git_add");
        if let Err(error) = repo.add_checkout(
            &managed.path,
            &plan.branch,
            plan.base.map(|_| head.as_str()),
            &managed.creation_lock_reason(),
        ) {
            if matches!(path_occupied(&managed.path), Ok(false)) {
                let _ = fs::remove_file(state.join(format!("{id}.json")));
            }
            return Err(error);
        }
        op.stage("verify");
        if !self.finish_locked_creation(&repo, state, &mut managed)? {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "workspaceCheckoutRecordNeedsReview",
            ));
        }
        Ok(managed)
    }

    fn finish_locked_creation(
        &self,
        repo: &Repository,
        state: &Path,
        managed: &mut ManagedCheckout,
    ) -> io::Result<bool> {
        let rows = repo.checkouts()?;
        let reason = managed.creation_lock_reason();
        let Some(_row) = rows.iter().find(|row| {
            row.branch.as_deref() == Some(&managed.branch)
                && row.head == managed.head
                && row.lock_reason.as_deref() == Some(reason.as_str())
                && !row.prunable
                && row
                    .path
                    .canonicalize()
                    .is_ok_and(|path| path == managed.path)
        }) else {
            return Ok(false);
        };
        let link = Repository::discover(&managed.path)?;
        if link.common_dir != repo.common_dir || link.git_dir == repo.git_dir {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "checkoutWrongProject",
            ));
        }
        accounts::write_atomic(
            &link.git_dir.join("angelos-workspace"),
            managed.id.to_string().as_bytes(),
        )?;
        repo.unlock_checkout(&managed.path)?;
        managed.phase = CheckoutPhase::Ready;
        managed.save(state)?;
        Ok(true)
    }

    fn checkout_state(&self, data: &Path) -> PathBuf {
        data.join("worktrees").join(self.id.to_string())
    }

    pub(crate) fn managed_checkout(&self, data: &Path, id: Uuid) -> io::Result<ManagedCheckout> {
        ManagedCheckout::load(&self.checkout_state(data), id)
    }

    pub(crate) fn managed_checkout_at(
        &self,
        data: &Path,
        path: &Path,
    ) -> io::Result<Option<ManagedCheckout>> {
        Ok(self
            .managed_checkouts(data)?
            .into_iter()
            .find(|record| record.phase == CheckoutPhase::Ready && record.path == path))
    }

    /// Read the managed catalog without recovering or modifying a checkout.
    pub(crate) fn managed_checkouts(&self, data: &Path) -> io::Result<Vec<ManagedCheckout>> {
        let state = self.checkout_state(data);
        let entries = match fs::read_dir(&state) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut rows = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path
                .extension()
                .is_some_and(|extension| extension == "json")
                && let Some(id) = path
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .and_then(|name| Uuid::parse_str(name).ok())
            {
                rows.push(ManagedCheckout::load(&state, id)?);
            }
        }
        rows.sort_by_key(|row| row.id);
        Ok(rows)
    }

    pub(crate) fn recovery_list(&self, data: &Path) -> io::Result<Vec<ManagedCheckout>> {
        let state = self.checkout_state(data);
        let entries = match fs::read_dir(&state) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut records = Vec::new();
        let _lock = lock_file(&state.join("create.lock"))?;
        for entry in entries {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "json")
                && let Some(id) = path
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .and_then(|name| Uuid::parse_str(name).ok())
            {
                let mut record = ManagedCheckout::load(&state, id)?;
                self.reconcile_checkout(&state, &mut record)?;
                if record.phase == CheckoutPhase::Ready && !record.path.try_exists()? {
                    // Preview the current branch tip without replacing the last saved checkpoint.
                    record.head = record
                        .branch
                        .strip_prefix("refs/heads/")
                        .and_then(|branch| {
                            self.repository().ok()?.resolve_creation(branch, None).ok()
                        });
                    records.push(record);
                } else if record.phase == CheckoutPhase::Archived {
                    records.push(record);
                }
            }
        }
        records.sort_by(|a, b| a.branch.cmp(&b.branch));
        Ok(records)
    }

    fn reconcile_checkout(&self, state: &Path, record: &mut ManagedCheckout) -> io::Result<()> {
        match record.phase {
            CheckoutPhase::Creating
            | CheckoutPhase::Archiving
            | CheckoutPhase::Archived
            | CheckoutPhase::Restoring => {}
            CheckoutPhase::Ready => return Ok(()),
        }
        if matches!(
            record.phase,
            CheckoutPhase::Creating | CheckoutPhase::Restoring
        ) && self.finish_locked_creation(&self.repository()?, state, record)?
        {
            return Ok(());
        }
        if let Ok((_, checkout, _)) = self.archive_target(record) {
            record.head = checkout.head;
            record.phase = CheckoutPhase::Ready;
            return record.save(state);
        }
        if matches!(
            record.phase,
            CheckoutPhase::Archiving | CheckoutPhase::Restoring
        ) && !record.path.try_exists()?
        {
            let parent = record
                .path
                .parent()
                .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Other, "invalidPath"))?;
            let name = record
                .path
                .file_name()
                .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Other, "invalidPath"))?;
            let still_registered = self.checkouts()?.iter().any(|row| {
                row.path.file_name() == Some(name)
                    && row
                        .path
                        .parent()
                        .and_then(|path| path.canonicalize().ok())
                        .is_none_or(|path| path == parent)
            });
            if !still_registered {
                record.phase = CheckoutPhase::Archived;
                return record.save(state);
            }
        }
        Ok(())
    }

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

    fn archive_target(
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

    fn repository(&self) -> io::Result<Repository> {
        self.validate_repository(Repository::discover(&self.primary_checkout)?)
    }

    fn validate_repository(&self, repo: Repository) -> io::Result<Repository> {
        if repo.common_dir != self.common_dir
            || (self.repository_id.is_some() && repository_id(&repo)? != self.repository_id)
        {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "projectRepositoryChanged",
            ));
        }
        Ok(repo)
    }

    pub(crate) fn checkouts(&self) -> io::Result<Vec<Checkout>> {
        self.repository()?.checkouts()
    }

    pub(crate) fn visible_checkouts(&self, data: &Path) -> io::Result<Vec<Checkout>> {
        self.map_visible_checkouts(data, self.checkouts()?, |row, _| row)
    }

    // The primary row has no classification. A linked row carries its managed
    // record or the reason it could not be resolved for archive preview.
    fn map_visible_checkouts<T>(
        &self,
        data: &Path,
        rows: Vec<Checkout>,
        mut map: impl FnMut(Checkout, Option<io::Result<&ManagedCheckout>>) -> T,
    ) -> io::Result<Vec<T>> {
        let records = self.managed_checkouts(data)?;
        let mut ready = HashMap::new();
        for record in records
            .iter()
            .filter(|record| record.phase == CheckoutPhase::Ready)
        {
            ready.entry(record.path.as_path()).or_insert(record);
        }
        let mut visible = Vec::with_capacity(rows.len());
        let mut rows = rows.into_iter();
        if let Some(primary) = rows.next() {
            visible.push(map(primary, None));
        }
        for mut row in rows {
            let canonical = row.path.canonicalize();
            let managed = canonical
                .as_deref()
                .ok()
                .and_then(|path| ready.get(path).copied());
            let imported = canonical
                .as_ref()
                .is_ok_and(|path| self.imported_checkouts.contains(path));
            if !self.preferences.hide_external.unwrap_or(false) || managed.is_some() || imported {
                row.managed = managed.is_some();
                row.imported = imported;
                row.name = managed.and_then(|record| record.name.clone());
                let record = canonical.and_then(|_| {
                    managed.ok_or_else(|| {
                        crate::i18n::io_message(io::ErrorKind::Other, "checkoutNotManaged")
                    })
                });
                visible.push(map(row, Some(record)));
            }
        }
        Ok(visible)
    }

    pub(crate) fn apply_reviewed_change(
        &self,
        data: &Path,
        path: &Path,
        file: Option<&Path>,
        expected: &crate::git::Changes,
        action: crate::git::ChangeAction,
    ) -> io::Result<()> {
        ProjectOperation::run(
            action.audit_name(),
            Some(self.id),
            path.canonicalize()
                .ok()
                .and_then(|path| self.managed_checkout_at(data, &path).ok().flatten())
                .map(|record| record.id),
            |op| {
                let _activity = self.session_guard(data)?;
                let _lock = lock_file(&self.checkout_state(data).join("create.lock"))?;
                let checkout = self.resolve_checkout(path)?;
                op.stage("check_snapshot");
                if crate::git::changes(&checkout, file)? != *expected {
                    return Err(crate::i18n::io_message(
                        io::ErrorKind::Other,
                        "gitCheckoutStale",
                    ));
                }
                op.stage("apply");
                crate::git::apply_change(&checkout, action)
            },
        )
    }

    pub(crate) fn resolve_checkout(&self, path: &Path) -> io::Result<PathBuf> {
        let checkout = self
            .checkouts()?
            .into_iter()
            .find(|row| {
                !row.bare
                    && !row.prunable
                    && (row.path == path
                        || row
                            .path
                            .to_str()
                            .is_some_and(|row| crate::live::same_recorded_path(row, path)))
            })
            .ok_or_else(|| {
                crate::i18n::io_message(io::ErrorKind::Other, "gitCheckoutUnavailable")
            })?;
        let repo = Repository::discover(&checkout.path)?;
        if repo.common_dir != self.common_dir || repo.root != checkout.path.canonicalize()? {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "gitCheckoutPathChanged",
            ));
        }
        Ok(repo.root)
    }
}

fn safe_directory_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        && !matches!(name, "con" | "prn" | "aux" | "nul")
        && !["com", "lpt"].into_iter().any(|prefix| {
            name.strip_prefix(prefix)
                .is_some_and(|suffix| suffix.len() == 1 && suffix.as_bytes()[0].is_ascii_digit())
        })
}

fn project_directory_name(name: &str) -> String {
    let name = name
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    let name = name[..name.len().min(36)].trim_end_matches('-');
    if name.is_empty() {
        "project".to_owned()
    } else if safe_directory_name(name) {
        name.to_owned()
    } else {
        format!("project-{name}")
    }
}

const WORKTREE_ADJECTIVES: &[&str] = &[
    "amber", "ancient", "arctic", "autumn", "azure", "balanced", "bashful", "bitter", "brisk",
    "bronze", "calm", "candid", "celadon", "chalky", "chilly", "clear", "clever", "clouded",
    "cobalt", "coral", "cosmic", "crisp", "daring", "dark", "dawn", "deep", "distant", "dusty",
    "eager", "early", "earthy", "eastern", "echoing", "emerald", "even", "faint", "fair", "fast",
    "fern", "fiery", "fit", "flaky", "floral", "foggy", "forest", "frosty", "gentle", "glassy",
    "gleaming", "golden", "graceful", "grand", "green", "happy", "hardy", "hazy", "hidden",
    "hollow", "humble", "icy", "indigo", "inland", "jade", "jaunty", "joyful", "keen", "kind",
    "laughing", "leafy", "light", "lively", "lone", "lucid", "lunar", "mellow", "merry", "misty",
    "modern", "mossy", "muted", "narrow", "nimble", "noble", "northern", "novel", "oceanic",
    "ochre", "olive", "opal", "orange", "outer", "pale", "peach", "pearl", "playful", "plucky",
    "polar", "proud", "quick", "quiet", "radiant", "rapid", "rare", "ready", "red", "remote",
    "resolute", "rich", "rocky", "rosy", "round", "royal", "ruddy", "sandy", "scarlet", "serene",
    "shady", "sharp", "short", "shy", "silent", "silken", "silver", "sleepy", "slow", "smoky",
    "snowy", "solar", "soft", "solid", "sonic", "southern", "sparse", "steady", "steel", "still",
    "stony", "stormy", "subtle", "sunny", "swift", "tall", "tawny", "teal", "tender", "tidy",
    "tiny", "tranquil", "true", "twilight", "umber", "urban", "velvet", "vibrant", "violet",
    "vivid", "warm", "wavy", "western", "wild", "windy", "wise", "witty", "woody", "young",
    "zesty",
];

const WORKTREE_NOUNS: &[&str] = &[
    "acorn",
    "albatross",
    "alder",
    "almond",
    "alpaca",
    "anvil",
    "apple",
    "apron",
    "arbor",
    "arch",
    "arrow",
    "ash",
    "aspen",
    "atlas",
    "aurora",
    "badger",
    "bamboo",
    "basil",
    "bay",
    "beacon",
    "bear",
    "beaver",
    "bee",
    "birch",
    "bison",
    "blossom",
    "bluebird",
    "boat",
    "boulder",
    "brook",
    "cactus",
    "canal",
    "canyon",
    "cardinal",
    "cedar",
    "charm",
    "cherry",
    "chestnut",
    "chime",
    "cinder",
    "cloud",
    "clover",
    "coast",
    "comet",
    "coral",
    "cormorant",
    "cove",
    "crane",
    "creek",
    "crow",
    "crystal",
    "cypress",
    "dahlia",
    "dawn",
    "delta",
    "dune",
    "eagle",
    "eddy",
    "elm",
    "ember",
    "falcon",
    "fern",
    "finch",
    "fir",
    "flame",
    "fox",
    "frost",
    "galaxy",
    "garden",
    "gecko",
    "glade",
    "glacier",
    "grove",
    "gull",
    "harbor",
    "hare",
    "hawk",
    "hazel",
    "heron",
    "hill",
    "honey",
    "ibis",
    "iris",
    "island",
    "ivy",
    "jackal",
    "jasmine",
    "jay",
    "juniper",
    "kettle",
    "kite",
    "kiwi",
    "koala",
    "lake",
    "lark",
    "laurel",
    "leaf",
    "lemon",
    "lichen",
    "lilac",
    "lily",
    "linden",
    "lion",
    "lotus",
    "lynx",
    "magnolia",
    "mallard",
    "maple",
    "marble",
    "marsh",
    "meadow",
    "merlin",
    "meteor",
    "mint",
    "mist",
    "mole",
    "moon",
    "moose",
    "moss",
    "moth",
    "mountain",
    "nebula",
    "nectar",
    "newt",
    "nook",
    "oak",
    "oasis",
    "ocean",
    "olive",
    "onyx",
    "opal",
    "orca",
    "orchid",
    "osprey",
    "otter",
    "owl",
    "palm",
    "panda",
    "panther",
    "papaya",
    "pebble",
    "pelican",
    "petal",
    "pine",
    "plume",
    "pond",
    "poplar",
    "poppy",
    "prairie",
    "puffin",
    "quartz",
    "quill",
    "rabbit",
    "rain",
    "raven",
    "reef",
    "ridge",
    "river",
    "robin",
    "rose",
    "rowan",
    "sage",
    "salmon",
    "sandstone",
    "shell",
    "shore",
    "sparrow",
    "spruce",
    "star",
    "stone",
    "stream",
    "summit",
    "swan",
    "swift",
    "thistle",
    "thyme",
    "tide",
    "tiger",
    "trail",
    "trout",
    "tulip",
    "tundra",
    "valley",
    "vine",
    "violet",
    "walnut",
    "wave",
    "whale",
    "willow",
    "wolf",
    "wren",
    "yarrow",
    "yew",
    "zebra",
    "zephyr",
];

fn generated_checkout_name() -> String {
    let random = Uuid::new_v4();
    let bytes = random.as_bytes();
    let adjective = u16::from_le_bytes([bytes[0], bytes[1]]) as usize % WORKTREE_ADJECTIVES.len();
    let noun = u16::from_le_bytes([bytes[2], bytes[3]]) as usize % WORKTREE_NOUNS.len();
    format!(
        "{}-{}",
        WORKTREE_ADJECTIVES[adjective], WORKTREE_NOUNS[noun]
    )
}

fn path_occupied(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn choose_checkout_name<'a>(
    root: &Path,
    records: &'a [ManagedCheckout],
    refs: impl Iterator<Item = &'a str>,
    branch: Option<&str>,
    names: impl Iterator<Item = String>,
) -> io::Result<(String, PathBuf, String)> {
    let taken_refs: Vec<_> = refs
        .chain(records.iter().map(|record| record.branch.as_str()))
        .map(str::to_ascii_lowercase)
        .collect();
    for name in names {
        let path = root.join(&name);
        if records.iter().any(|record| record.path == path) || path_occupied(&path)? {
            continue;
        }
        let branch = match branch {
            Some(branch) => branch.to_owned(),
            None => {
                let branch = format!("angelos/{name}");
                let reference = format!("refs/heads/{branch}");
                if taken_refs.iter().any(|taken| {
                    taken == &reference
                        || taken
                            .strip_prefix(&reference)
                            .is_some_and(|rest| rest.starts_with('/'))
                        || reference
                            .strip_prefix(taken)
                            .is_some_and(|rest| rest.starts_with('/'))
                }) {
                    continue;
                }
                branch
            }
        };
        return Ok((name, path, branch));
    }
    Err(crate::i18n::io_message(
        io::ErrorKind::AlreadyExists,
        "workspaceDestinationBusy",
    ))
}

#[cfg(test)]
#[test]
fn generated_names_skip_saved_paths_live_directories_and_conflicting_refs() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    fs::create_dir(root.join("amber-falcon"))?;
    let records = [ManagedCheckout {
        id: Uuid::new_v4(),
        name: None,
        path: root.join("swift-eagle"),
        branch: "refs/heads/feature".to_owned(),
        head: None,
        phase: CheckoutPhase::Archived,
    }];
    let (name, path, branch) = choose_checkout_name(
        root,
        &records,
        ["refs/heads/Angelos/Quiet-Owl/nested"].into_iter(),
        None,
        ["amber-falcon", "swift-eagle", "quiet-owl", "azure-heron"]
            .into_iter()
            .map(str::to_owned),
    )?;
    assert_eq!(name, "azure-heron");
    assert_eq!(path, root.join(&name));
    assert_eq!(branch, "angelos/azure-heron");
    assert_eq!(project_directory_name("CON"), "project-con");
    assert_eq!(project_directory_name("Team Repo"), "team-repo");
    Ok(())
}

fn repository_id(repo: &Repository) -> io::Result<Option<Uuid>> {
    let marker = repo.common_dir.join("angelos-repository-id");
    match fs::read_to_string(marker) {
        Ok(value) => Uuid::parse_str(value.trim())
            .map(Some)
            .map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn ensure_repository_id(repo: &Repository) -> io::Result<Uuid> {
    if let Some(id) = repository_id(repo)? {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    accounts::write_atomic(
        &repo.common_dir.join("angelos-repository-id"),
        id.to_string().as_bytes(),
    )?;
    Ok(id)
}

pub(crate) fn import_checkout_in(data: &Path, id: Uuid, path: &Path) -> io::Result<Vec<Project>> {
    ProjectOperation::run("project.import_checkout", Some(id), None, |op| {
        let _lock = lock_file(&data.join("projects.lock"))?;
        let mut catalog = load(data)?;
        let project = catalog
            .projects
            .iter_mut()
            .find(|project| project.id == id)
            .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Other, "projectUnavailable"))?;
        let selected = Repository::discover(path)?;
        if selected.common_dir != project.common_dir {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "worktreeOtherRepository",
            ));
        }
        let checkout = project
            .checkouts()?
            .into_iter()
            .skip(1)
            .find(|row| {
                !row.prunable
                    && !row.bare
                    && row
                        .path
                        .canonicalize()
                        .is_ok_and(|path| path == selected.root)
            })
            .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Other, "selectLinkedWorktree"))?;
        let path = project.resolve_checkout(&checkout.path)?;
        if !project.imported_checkouts.contains(&path) {
            project.imported_checkouts.push(path);
            op.stage("persist");
            save(data, &catalog)?;
        }
        Ok(catalog.visible_projects())
    })
}

impl ManagedCheckout {
    fn creation_lock_reason(&self) -> String {
        format!("Angelos creation {}", self.id)
    }
    fn save(&self, state: &Path) -> io::Result<()> {
        accounts::write_atomic(
            &state.join(format!("{}.json", self.id)),
            &serde_json::to_vec(self)?,
        )
    }

    fn load(state: &Path, id: Uuid) -> io::Result<Self> {
        let record: Self = serde_json::from_slice(&fs::read(state.join(format!("{id}.json")))?)?;
        if record.id != id {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "invalidWorkspaceRecord",
            ));
        }
        Ok(record)
    }
}

#[derive(Deserialize, Serialize)]
struct Catalog {
    version: u32,
    projects: Vec<Project>,
}

fn load(directory: &Path) -> io::Result<Catalog> {
    match fs::read(directory.join("projects.json")) {
        Ok(bytes) => {
            let catalog: Catalog = serde_json::from_slice(&bytes)?;
            if catalog.version != 1 {
                return Err(crate::i18n::io_message(
                    io::ErrorKind::InvalidData,
                    "incompatibleProjectCatalog",
                ));
            }
            Ok(catalog)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Catalog {
            version: 1,
            projects: Vec::new(),
        }),
        Err(error) => Err(error),
    }
}

pub(crate) fn list_all() -> io::Result<Vec<Project>> {
    Ok(load(&crate::platform::data_dir()?)?.projects)
}

pub(crate) fn change_identity(
    id: Uuid,
    change: crate::project_identity::Change,
) -> io::Result<(Vec<Project>, Vec<Project>)> {
    change_identity_in(&crate::platform::data_dir()?, id, change)
}

fn change_identity_in(
    directory: &Path,
    id: Uuid,
    change: crate::project_identity::Change,
) -> io::Result<(Vec<Project>, Vec<Project>)> {
    ProjectOperation::run("project.identity", Some(id), None, |op| {
        let _lock = lock_file(&directory.join("projects.lock"))?;
        let mut catalog = load(directory)?;
        let index = catalog
            .projects
            .iter()
            .position(|project| project.id == id)
            .ok_or_else(|| {
                crate::i18n::io_message(io::ErrorKind::NotFound, "projectUnavailable")
            })?;
        let old_icon = catalog.projects[index].identity.icon.clone();
        let new_photo = change.apply(directory, &mut catalog.projects, index)?;
        let next_icon = catalog
            .projects
            .iter()
            .find(|project| project.id == id)
            .and_then(|project| project.identity.icon.as_ref());
        op.stage("persist");
        if let Err(error) = save(directory, &catalog) {
            if let Some(photo) = new_photo {
                let _ =
                    fs::remove_file(crate::project_identity::photo_path_in(directory, id, photo));
            }
            return Err(error);
        }
        if let Some(crate::project_identity::ProjectIcon::Photo(photo)) = old_icon.as_ref()
            && old_icon.as_ref() != next_icon
        {
            let _ = fs::remove_file(crate::project_identity::photo_path_in(
                directory, id, *photo,
            ));
        }
        Ok((catalog.projects.clone(), catalog.visible_projects()))
    })
}

pub(crate) fn list() -> io::Result<Vec<Project>> {
    Ok(load(&crate::platform::data_dir()?)?.visible_projects())
}

impl Catalog {
    fn visible_projects(self) -> Vec<Project> {
        self.projects
            .into_iter()
            .filter(|project| !project.hidden)
            .collect()
    }
}

#[cfg(test)]
pub(crate) fn hide_in(directory: &Path, id: Uuid) -> io::Result<Vec<Project>> {
    change_identity_in(directory, id, crate::project_identity::Change::Hidden(true))
        .map(|(_, visible)| visible)
}

pub(crate) fn register(path: &Path) -> io::Result<Project> {
    register_in(&crate::platform::data_dir()?, path)
}

pub(crate) fn clone_project(
    source: &str,
    parent: &Path,
    name: &str,
    cancelled: &std::sync::atomic::AtomicBool,
) -> io::Result<Project> {
    clone_project_in(
        &crate::platform::data_dir()?,
        source,
        parent,
        name,
        cancelled,
    )
}

pub(crate) fn clone_project_in(
    data: &Path,
    source: &str,
    parent: &Path,
    name: &str,
    cancelled: &std::sync::atomic::AtomicBool,
) -> io::Result<Project> {
    ProjectOperation::run("project.clone", None, None, |op| {
        if source.trim().is_empty()
            || name.trim().is_empty()
            || name.contains(['/', '\\', ':'])
            || matches!(name, "." | "..")
        {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "invalidRepositoryUrlOrFolder",
            ));
        }
        let destination = parent.canonicalize()?.join(name);
        crate::git::validate_checkout_root(&destination)?;
        op.stage("clone");
        crate::git::clone_repository(source, &destination, cancelled)?;
        op.stage("register");
        let project = register_in(data, &destination)
            .map_err(|error| crate::i18n::io_message(error.kind(), "cloneRegistrationFailed"))?;
        op.project = Some(project.id);
        Ok(project)
    })
}

pub(crate) fn update_preferences(
    id: Uuid,
    name: String,
    preferences: ProjectPreferences,
) -> io::Result<Vec<Project>> {
    update_preferences_in(&crate::platform::data_dir()?, id, name, preferences)
}

fn lock_file(path: &Path) -> io::Result<fs::File> {
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    lock.lock()?;
    Ok(lock)
}

fn save(directory: &Path, catalog: &Catalog) -> io::Result<()> {
    accounts::write_atomic(
        &directory.join("projects.json"),
        &serde_json::to_vec(catalog)?,
    )
}

pub(crate) fn update_preferences_in(
    directory: &Path,
    id: Uuid,
    name: String,
    preferences: ProjectPreferences,
) -> io::Result<Vec<Project>> {
    ProjectOperation::run("project.update_preferences", Some(id), None, |op| {
        if name.trim().is_empty() {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "projectNameRequired",
            ));
        }
        if let Some(path) = &preferences.worktree_root
            && !path.is_absolute()
        {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "absoluteWorktreeFolder",
            ));
        }
        let _lock = lock_file(&directory.join("projects.lock"))?;
        let mut catalog = load(directory)?;
        let project = catalog
            .projects
            .iter_mut()
            .find(|project| project.id == id)
            .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Other, "projectUnavailable"))?;
        project.name = name;
        project.preferences = preferences;
        op.stage("persist");
        save(directory, &catalog)?;
        Ok(catalog.visible_projects())
    })
}

pub(crate) fn register_in(directory: &Path, path: &Path) -> io::Result<Project> {
    ProjectOperation::run("project.register", None, None, |op| {
        let repo = Repository::discover(path)?;
        let checkouts = repo.checkouts()?;
        let primary = &checkouts[0];
        if primary.bare {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "primaryCheckoutRequired",
            ));
        }
        let primary_checkout = primary.path.canonicalize()?;
        crate::platform::create_data_dir(directory)?;
        let _lock = lock_file(&directory.join("projects.lock"))?;
        let mut catalog = load(directory)?;
        if let Some(project) = catalog
            .projects
            .iter_mut()
            .find(|project| project.common_dir == repo.common_dir)
        {
            if project.repository_id.is_some() && repository_id(&repo)? != project.repository_id {
                return Err(crate::i18n::io_message(
                    io::ErrorKind::Other,
                    "projectRepositoryChanged",
                ));
            }
            op.project = Some(project.id);
            let mut changed = project.hidden;
            project.hidden = false;
            if project.repository_id.is_none() {
                project.repository_id = ensure_repository_id(&repo).ok();
                changed |= project.repository_id.is_some();
            }
            let project = project.clone();
            if changed {
                save(directory, &catalog)?;
            }
            return Ok(project);
        }
        let repository_id = ensure_repository_id(&repo).ok();
        let project = Project {
            id: Uuid::new_v4(),
            name: primary_checkout
                .file_name()
                .unwrap_or(primary_checkout.as_os_str())
                .to_string_lossy()
                .into_owned(),
            primary_checkout,
            common_dir: repo.common_dir,
            repository_id,
            previous_primary_checkouts: Vec::new(),
            hidden: false,
            identity: Default::default(),
            imported_checkouts: Vec::new(),
            preferences: ProjectPreferences::default(),
        };
        op.project = Some(project.id);
        op.stage("persist");
        catalog.projects.push(project.clone());
        save(directory, &catalog)?;
        Ok(project)
    })
}

#[cfg(test)]
mod identity_tests {
    use super::*;
    use crate::project_identity::{Change, ProjectIcon, photo_path_in};

    #[test]
    fn project_identity_keeps_checkout_and_survives_visibility_changes() -> io::Result<()> {
        let data = tempfile::tempdir()?;
        let directory = data.path();
        let checkout = directory.join("repository");
        fs::create_dir(&checkout)?;
        let id = Uuid::new_v4();
        let catalog = serde_json::json!({
            "version": 1,
            "projects": [{ "id": id, "name": "Original",
                "primary_checkout": checkout, "common_dir": checkout.join(".git") }]
        });
        fs::write(
            directory.join("projects.json"),
            serde_json::to_vec(&catalog)?,
        )?;

        change_identity_in(directory, id, Change::Name("Renamed".into()))?;
        change_identity_in(directory, id, Change::Color(Some(0x41b878)))?;
        let (projects, _) = change_identity_in(directory, id, Change::Photo(vec![1, 2, 3]))?;
        let Some(ProjectIcon::Photo(photo)) = projects[0].identity.icon else {
            panic!("project photo was not stored");
        };
        let path = photo_path_in(directory, id, photo);
        assert!(path.is_file());
        let (_, visible) = change_identity_in(directory, id, Change::Hidden(true))?;
        assert!(visible.is_empty());
        let (_, visible) = change_identity_in(directory, id, Change::Hidden(false))?;
        assert_eq!(visible[0].id, id);
        assert_eq!(visible[0].name, "Renamed");
        assert_eq!(visible[0].primary_checkout, checkout);
        assert_eq!(visible[0].identity.icon, Some(ProjectIcon::Photo(photo)));

        let (all, visible) = change_identity_in(directory, id, Change::Remove)?;
        assert!(all.is_empty() && visible.is_empty());
        assert!(checkout.is_dir());
        assert!(!path.exists());
        Ok(())
    }
}

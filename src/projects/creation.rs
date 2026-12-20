use std::{
    fs, io,
    path::{Path, PathBuf},
};

use uuid::Uuid;

use super::{
    CheckoutCreation, CheckoutPhase, ManagedCheckout, Project, choose_checkout_name,
    generated_checkout_name, lock_file, path_occupied, project_directory_name, safe_directory_name,
};
use crate::{
    accounts,
    diagnostics::ProjectOperation,
    git::{Checkout, Repository},
};

impl Project {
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

    pub(super) fn finish_locked_creation(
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
}

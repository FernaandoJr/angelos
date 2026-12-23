use std::{fs, io, path::Path};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Project, ProjectPreferences, ensure_repository_id, lock_file, repository_id};
use crate::{accounts, diagnostics::ProjectOperation, git::Repository};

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
        if Some(&selected.common_dir) != project.common_dir.as_ref() {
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
    list_in(&crate::platform::data_dir()?)
}

pub(crate) fn list_in(data: &Path) -> io::Result<Vec<Project>> {
    Ok(load(data)?.visible_projects())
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

pub(crate) fn register_folder(path: &Path) -> io::Result<Project> {
    register_folder_in(&crate::platform::data_dir()?, path)
}

pub(crate) fn register_folder_in(directory: &Path, path: &Path) -> io::Result<Project> {
    ProjectOperation::run("project.register_folder", None, None, |op| {
        let path = super::canonical_directory(path)?;
        fs::read_dir(&path)?;
        // Git is optional for a folder. In particular, opening it never writes
        // repository metadata or replaces the requested directory with a parent.
        let git = Repository::discover(&path).ok();
        crate::platform::create_data_dir(directory)?;
        let _lock = lock_file(&directory.join("projects.lock"))?;
        let mut catalog = load(directory)?;
        if let Some(project) = catalog
            .projects
            .iter_mut()
            .find(|p| p.primary_checkout == path)
        {
            op.project = Some(project.id);
            let mut changed = project.hidden;
            project.hidden = false;
            if project.folder_backed {
                let common = git.as_ref().map(|repo| repo.common_dir.clone());
                let id = git
                    .as_ref()
                    .and_then(|repo| repository_id(repo).ok().flatten());
                changed |= project.common_dir != common || project.repository_id != id;
                project.common_dir = common;
                project.repository_id = id;
            }
            let project = project.clone();
            if changed {
                save(directory, &catalog)?;
            }
            return Ok(project);
        }
        let project = Project {
            id: Uuid::new_v4(),
            name: path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
            primary_checkout: path,
            repository_id: git
                .as_ref()
                .and_then(|repo| repository_id(repo).ok().flatten()),
            common_dir: git.map(|repo| repo.common_dir),
            folder_backed: true,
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

fn save(directory: &Path, catalog: &Catalog) -> io::Result<()> {
    accounts::write_json_atomic(&directory.join("projects.json"), catalog)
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
        if let Some(project) = catalog.projects.iter_mut().find(|project| {
            project.common_dir.as_ref() == Some(&repo.common_dir)
                && (!project.folder_backed || project.primary_checkout == primary_checkout)
        }) {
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
            common_dir: Some(repo.common_dir),
            folder_backed: false,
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
    fn plain_folder_is_persisted_and_keeps_its_id_on_reopen() -> io::Result<()> {
        let data = tempfile::tempdir()?;
        let fixture = tempfile::tempdir()?;
        let folder = fixture.path().join("pasta com acentos – ação");
        fs::create_dir(&folder)?;
        let first = register_folder_in(data.path(), &folder)?;
        assert!(!first.has_git());
        assert!(first.folder_backed);
        assert_eq!(first.primary_checkout, folder.canonicalize()?);
        assert_eq!(
            first.resolve_directory(&first.primary_checkout)?,
            first.primary_checkout
        );
        assert!(first.resolve_checkout(&first.primary_checkout).is_err());
        assert!(first.managed_checkouts(data.path())?.is_empty());
        assert!(!folder.join(".git").exists());
        hide_in(data.path(), first.id)?;
        let reopened = register_folder_in(data.path(), &folder)?;
        assert_eq!(first.id, reopened.id);
        assert_eq!(list_in(data.path())?.len(), 1);
        Ok(())
    }

    #[test]
    fn git_subfolder_keeps_its_exact_working_directory() -> io::Result<()> {
        let data = tempfile::tempdir()?;
        let repository = tempfile::tempdir()?;
        crate::git::run(repository.path(), &["init", "-q"])?;
        let folder = repository.path().join("frontend");
        fs::create_dir(&folder)?;
        let project = register_folder_in(data.path(), &folder)?;
        assert!(project.has_git());
        assert_eq!(
            project.resolve_directory(&project.primary_checkout)?,
            folder.canonicalize()?
        );
        assert_eq!(
            project.resolve_checkout(&project.primary_checkout)?,
            repository.path().canonicalize()?
        );
        assert!(
            !repository
                .path()
                .join(".git/angelos-repository-id")
                .exists()
        );
        Ok(())
    }

    #[test]
    fn git_registration_reuses_a_project_added_at_the_repository_root() -> io::Result<()> {
        let data = tempfile::tempdir()?;
        let repository = tempfile::tempdir()?;
        crate::git::run(repository.path(), &["init", "-q"])?;
        let folder = register_folder_in(data.path(), repository.path())?;
        let git = register_in(data.path(), repository.path())?;
        assert_eq!(folder.id, git.id);
        assert_eq!(list_in(data.path())?.len(), 1);
        Ok(())
    }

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

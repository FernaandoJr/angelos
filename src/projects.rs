mod archive;
mod catalog;
mod creation;

use crate::platform::lock_file;

pub(crate) use catalog::{
    change_identity, clone_project, import_checkout_in, list, list_all, list_in, register,
    register_folder, update_preferences,
};
#[cfg(test)]
pub(crate) use catalog::{
    clone_project_in, hide_in, register_folder_in, register_in, update_preferences_in,
};

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) common_dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) folder_backed: bool,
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
        let state = if self.folder_backed {
            data.join("project-activity").join(self.id.to_string())
        } else {
            self.checkout_state(data)
        };
        crate::platform::create_data_dir(&state)?;
        fs::OpenOptions::new()
            .write(true)
            .read(true)
            .create(true)
            .truncate(false)
            .open(state.join("activity.lock"))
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
        if !self.has_git() {
            return Ok(None);
        }
        Ok(self
            .managed_checkouts(data)?
            .into_iter()
            .find(|record| record.phase == CheckoutPhase::Ready && record.path == path))
    }

    /// Read the managed catalog without recovering or modifying a checkout.
    pub(crate) fn managed_checkouts(&self, data: &Path) -> io::Result<Vec<ManagedCheckout>> {
        if !self.has_git() {
            return Ok(Vec::new());
        }
        let state = self.checkout_state(data);
        let entries = match fs::read_dir(&state) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut rows = checkout_records(&state, entries).collect::<io::Result<Vec<_>>>()?;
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
        for record in checkout_records(&state, entries) {
            let mut record = record?;
            self.reconcile_checkout(&state, &mut record)?;
            if record.phase == CheckoutPhase::Ready && !record.path.try_exists()? {
                // Preview the current branch tip without replacing the last saved checkpoint.
                record.head = record
                    .branch
                    .strip_prefix("refs/heads/")
                    .and_then(|branch| self.repository().ok()?.resolve_creation(branch, None).ok());
                records.push(record);
            } else if record.phase == CheckoutPhase::Archived {
                records.push(record);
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

    pub(crate) fn has_git(&self) -> bool {
        self.common_dir.is_some()
    }

    pub(crate) fn resolve_directory(&self, path: &Path) -> io::Result<PathBuf> {
        if self.folder_backed && path == self.primary_checkout {
            return self.folder_directory();
        }
        self.resolve_checkout(path)
    }

    pub(crate) fn folder_directory(&self) -> io::Result<PathBuf> {
        let current = canonical_directory(&self.primary_checkout)?;
        if current != self.primary_checkout {
            return Err(crate::i18n::io_message(
                io::ErrorKind::NotFound,
                "projectUnavailable",
            ));
        }
        Ok(current)
    }

    fn repository(&self) -> io::Result<Repository> {
        if !self.has_git() {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Unsupported,
                "projectUnavailable",
            ));
        }
        self.validate_repository(Repository::discover(&self.primary_checkout)?)
    }

    fn validate_repository(&self, repo: Repository) -> io::Result<Repository> {
        if Some(&repo.common_dir) != self.common_dir.as_ref()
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
        if self.folder_backed && path == self.primary_checkout {
            return Ok(self.repository()?.root);
        }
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
        if Some(&repo.common_dir) != self.common_dir.as_ref()
            || repo.root != checkout.path.canonicalize()?
        {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "gitCheckoutPathChanged",
            ));
        }
        Ok(repo.root)
    }
}

pub(crate) fn canonical_directory(path: &Path) -> io::Result<PathBuf> {
    let canonical = path.canonicalize()?;
    if !fs::metadata(&canonical)?.is_dir() {
        return Err(crate::i18n::io_message(
            io::ErrorKind::NotADirectory,
            "invalidPath",
        ));
    }
    Ok(canonical)
}

fn checkout_records(
    state: &Path,
    entries: fs::ReadDir,
) -> impl Iterator<Item = io::Result<ManagedCheckout>> {
    entries.filter_map(|entry| {
        let path = match entry {
            Ok(entry) => entry.path(),
            Err(error) => return Some(Err(error)),
        };
        if path.extension()? != "json" {
            return None;
        }
        let id = Uuid::parse_str(path.file_stem()?.to_str()?).ok()?;
        Some(ManagedCheckout::load(state, id))
    })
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

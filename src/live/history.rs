use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, BufRead},
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg(windows)]
use rayon::prelude::*;
#[cfg(windows)]
use std::sync::OnceLock;

use super::read_thread_id;

#[derive(Debug, PartialEq, Eq)]
pub struct Conversation {
    pub id: String,
    pub title: String,
}

pub(crate) enum ConversationIdentity {
    Recorded(PathBuf),
    Bound {
        active: PathBuf,
        checkpoint: PathBuf,
    },
    Known(String),
}

impl ConversationIdentity {
    pub(crate) fn read(self) -> io::Result<Option<String>> {
        match self {
            Self::Recorded(path) => read_thread_id(&path),
            Self::Bound { active, checkpoint } => {
                let active = read_thread_id(&active)?;
                let checkpoint = read_thread_id(&checkpoint)?;
                Ok(active.filter(|thread| checkpoint.as_ref() == Some(thread)))
            }
            Self::Known(id) => Ok(Some(id)),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) enum ConversationTitleSource {
    Codex { binding: PathBuf, index: PathBuf },
    SessionMetadata { id: String, path: PathBuf },
}

#[derive(Default)]
pub(crate) struct ConversationTitle {
    stamp: Option<(String, SystemTime, u64)>,
    pub(crate) title: Option<String>,
}

#[derive(Default)]
pub(crate) struct ConversationTitleIndexes {
    indexes: HashMap<PathBuf, TitleIndex>,
}

struct TitleIndex {
    stamp: (SystemTime, u64),
    titles: HashMap<String, String>,
}

impl ConversationTitleIndexes {
    pub(super) fn lookup(
        &mut self,
        path: &Path,
        stamp: (SystemTime, u64),
        thread: &str,
    ) -> io::Result<Option<String>> {
        if let Some(index) = self.indexes.get(path)
            && index.stamp == stamp
        {
            return Ok(index.titles.get(thread).cloned());
        }
        let titles = read_conversation_titles(path)?;
        let title = titles.get(thread).cloned();
        self.indexes
            .insert(path.to_owned(), TitleIndex { stamp, titles });
        Ok(title)
    }
}

impl ConversationTitleSource {
    pub(crate) fn refresh(
        &self,
        state: &mut ConversationTitle,
        indexes: &mut ConversationTitleIndexes,
    ) -> io::Result<()> {
        let (thread, path) = match self {
            Self::Codex { binding, index } => {
                let Some(thread) = read_thread_id(binding)? else {
                    *state = ConversationTitle::default();
                    return Ok(());
                };
                (thread, index)
            }
            Self::SessionMetadata { id, path } => (id.clone(), path),
        };
        let metadata = match fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                *state = ConversationTitle::default();
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let stamp = (thread, metadata.modified()?, metadata.len());
        if state.stamp.as_ref() != Some(&stamp) {
            let title = match self {
                Self::Codex { .. } => indexes.lookup(path, (stamp.1, stamp.2), &stamp.0)?,
                Self::SessionMetadata { id, .. } => {
                    #[derive(Deserialize)]
                    #[serde(rename_all = "camelCase")]
                    struct Metadata {
                        session_id: String,
                        title: Option<String>,
                    }
                    let metadata: Metadata = serde_json::from_reader(fs::File::open(path)?)?;
                    (metadata.session_id == *id)
                        .then_some(metadata.title)
                        .flatten()
                }
            };
            state.title = title.filter(|title| !title.trim().is_empty());
            state.stamp = Some(stamp);
        }
        Ok(())
    }
}

pub(super) fn read_conversation_titles(index: &Path) -> io::Result<HashMap<String, String>> {
    let mut titles = HashMap::new();
    match fs::File::open(index) {
        Ok(file) => {
            for line in io::BufReader::new(file).lines() {
                let line = line?;
                if let Ok(row) = serde_json::from_str::<Value>(&line)
                    && let (Some(id), Some(title)) =
                        (row["id"].as_str(), row["thread_name"].as_str())
                {
                    titles.insert(id.to_owned(), title.to_owned());
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    Ok(titles)
}

/// A profile-owned reader that can reuse metadata across refreshes.
pub trait ConversationHistory: Send {
    fn read(&mut self, checkout: Option<&Path>) -> io::Result<Vec<Conversation>>;
}

pub(crate) struct RolloutHistory {
    home: PathBuf,
    rollouts: HashMap<PathBuf, CachedRollout>,
    title_index: Option<(Option<FileStamp>, HashMap<String, String>)>,
    generation: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    modified: SystemTime,
    created: Option<SystemTime>,
    bytes: u64,
    #[cfg(unix)]
    change: (u64, i64, i64),
}

impl FileStamp {
    fn from_metadata(metadata: &fs::Metadata) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;

        Some(Self {
            modified: metadata.modified().ok()?,
            created: metadata.created().ok(),
            bytes: metadata.len(),
            #[cfg(unix)]
            change: (metadata.ino(), metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

struct CachedRollout {
    stamp: Option<FileStamp>,
    seen_in: u64,
    metadata: Rollout,
}

struct Rollout {
    id: String,
    timestamp: String,
    checkout: Option<String>,
}

const ROLLOUT_BATCH: usize = 256;
type PendingRollout = (PathBuf, Option<FileStamp>);

#[cfg(windows)]
fn rollout_workers() -> Option<&'static rayon::ThreadPool> {
    static WORKERS: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    WORKERS
        .get_or_init(|| {
            let threads =
                std::thread::available_parallelism().map_or(2, |count| count.get().min(4));
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .ok()
        })
        .as_ref()
}

impl RolloutHistory {
    pub(crate) fn new(home: PathBuf) -> Self {
        Self {
            home,
            rollouts: HashMap::new(),
            title_index: None,
            generation: 0,
        }
    }

    fn read_titles(&mut self) -> io::Result<()> {
        let path = self.home.join("session_index.jsonl");
        let stamp = match path.metadata() {
            Ok(metadata) => FileStamp::from_metadata(&metadata),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.title_index = None;
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if stamp.is_none()
            || self
                .title_index
                .as_ref()
                .is_none_or(|(cached, _)| *cached != stamp)
        {
            let titles = read_conversation_titles(&path)?;
            self.title_index = Some((stamp, titles));
        }
        Ok(())
    }

    fn scan(&mut self) -> io::Result<()> {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let mut directories = vec![self.home.join("sessions")];
        let mut pending = Vec::with_capacity(ROLLOUT_BATCH);
        while let Some(directory) = directories.pop() {
            let entries = match fs::read_dir(directory) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            for entry in entries {
                let entry = entry?;
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    directories.push(entry.path());
                } else if kind.is_file()
                    && entry.file_name().to_str().is_some_and(|name| {
                        name.starts_with("rollout-") && name.ends_with(".jsonl")
                    })
                {
                    let stamp = match entry.metadata() {
                        Ok(metadata) => FileStamp::from_metadata(&metadata),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                        Err(error) => return Err(error),
                    };
                    let path = entry.path();
                    if let Some(cached) = self.rollouts.get_mut(&path)
                        && stamp.is_some()
                        && cached.stamp == stamp
                    {
                        cached.seen_in = generation;
                        continue;
                    }
                    pending.push((path, stamp));
                    if pending.len() == ROLLOUT_BATCH {
                        self.read_pending(&mut pending)?;
                    }
                }
            }
        }
        self.read_pending(&mut pending)?;
        self.rollouts
            .retain(|_, rollout| rollout.seen_in == generation);
        Ok(())
    }

    fn read_pending(&mut self, pending: &mut Vec<PendingRollout>) -> io::Result<()> {
        #[cfg(windows)]
        if pending.len() >= 32
            && let Some(pool) = rollout_workers()
        {
            let loaded: Vec<_> = pool.install(|| {
                pending
                    .par_drain(..)
                    .map_init(String::new, |header, (path, stamp)| {
                        let row = read_rollout(&path, header)?;
                        Ok::<_, io::Error>((path, stamp, row))
                    })
                    .collect()
            });
            for result in loaded {
                let (path, stamp, row) = result?;
                self.remember(path, stamp, row);
            }
            return Ok(());
        }

        let mut header = String::new();
        for (path, stamp) in pending.drain(..) {
            let row = read_rollout(&path, &mut header)?;
            self.remember(path, stamp, row);
        }
        Ok(())
    }

    fn remember(&mut self, path: PathBuf, stamp: Option<FileStamp>, row: Option<Rollout>) {
        if let Some(metadata) = row {
            self.rollouts.insert(
                path,
                CachedRollout {
                    stamp,
                    seen_in: self.generation,
                    metadata,
                },
            );
        }
    }
}

impl ConversationHistory for RolloutHistory {
    fn read(&mut self, checkout: Option<&Path>) -> io::Result<Vec<Conversation>> {
        let checkout = checkout.map(Path::canonicalize).transpose()?;
        self.read_titles()?;
        self.scan()?;
        let mut checkout_matches = HashMap::new();
        let mut ordered: Vec<_> = self
            .rollouts
            .iter()
            .filter_map(|(path, cached)| {
                let row = &cached.metadata;
                if let Some(checkout) = checkout.as_deref() {
                    let recorded = row.checkout.as_deref()?;
                    let matches = checkout_matches.entry(recorded).or_insert_with(|| {
                        Path::new(recorded)
                            .canonicalize()
                            .is_ok_and(|resolved| resolved == checkout)
                    });
                    if !*matches {
                        return None;
                    }
                }
                Some((path, row))
            })
            .collect();
        ordered.sort_unstable_by(|(left_path, left), (right_path, right)| {
            right
                .timestamp
                .cmp(&left.timestamp)
                .then_with(|| left_path.cmp(right_path))
        });
        let mut seen = HashSet::new();
        Ok(ordered
            .into_iter()
            .filter_map(|(_, row)| {
                if !seen.insert(row.id.as_str()) {
                    return None;
                }
                Some(Conversation {
                    title: self
                        .title_index
                        .as_ref()
                        .and_then(|(_, titles)| titles.get(&row.id))
                        .unwrap_or(&row.timestamp)
                        .clone(),
                    id: row.id.clone(),
                })
            })
            .collect())
    }
}

fn read_rollout(path: &Path, header: &mut String) -> io::Result<Option<Rollout>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    header.clear();
    if io::BufReader::new(file).read_line(header)? == 0 {
        return Ok(None);
    }
    let Ok(row) = serde_json::from_str::<Value>(header) else {
        return Ok(None);
    };
    let metadata = &row["payload"];
    if row["type"] != "session_meta" || metadata["source"].get("subagent").is_some() {
        return Ok(None);
    }
    Ok(metadata["id"]
        .as_str()
        .zip(metadata["timestamp"].as_str())
        .map(|(id, timestamp)| Rollout {
            id: id.to_owned(),
            timestamp: timestamp.to_owned(),
            checkout: metadata["cwd"].as_str().map(str::to_owned),
        }))
}

#[cfg(test)]
pub(super) fn list_conversations(
    home: &Path,
    checkout: Option<&Path>,
) -> io::Result<Vec<Conversation>> {
    RolloutHistory::new(home.to_owned()).read(checkout)
}

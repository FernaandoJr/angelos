use std::{
    ffi::{OsStr, OsString},
    fs, io,
    iter::Peekable,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use uuid::Uuid;

use crate::{diagnostics, platform};

pub(crate) const CHILD_DATA_ENV: &str = "ANGELOS_PREVIEW_DATA";
static DATA: OnceLock<PathBuf> = OnceLock::new();
static RESTARTING: AtomicBool = AtomicBool::new(false);

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Temporary(Uuid),
    Named(String),
}

pub(crate) struct Preview {
    mode: Mode,
    root: PathBuf,
}

impl Preview {
    pub(crate) fn open(mode: Mode) -> io::Result<Self> {
        let parent = platform::data_dir()?.with_file_name("angelos-previews");
        let (group, id) = match &mode {
            Mode::Temporary(id) => ("temporary", id.to_string()),
            Mode::Named(name) => ("named", format!("preview-{name}")),
        };
        let root = parent.join(group).join(id);
        let data = root.join(platform::DATA_DIRECTORY_NAME);
        platform::create_data_dir(&data)?;
        // A canonical path also gives Windows a stable identity for activation.
        let data = data.canonicalize()?;
        set_data(platform::terminal_directory(&data).to_owned())?;
        Ok(Self { mode, root })
    }

    pub(crate) fn title(&self) -> String {
        match &self.mode {
            Mode::Temporary(id) => format!("Angelos — Preview {}", &id.to_string()[..8]),
            Mode::Named(name) => format!("Angelos — Preview ({name})"),
        }
    }

    pub(crate) fn restart_args(&self) -> [OsString; 2] {
        match &self.mode {
            Mode::Temporary(id) => ["--resume-preview".into(), id.to_string().into()],
            Mode::Named(name) => ["--preview-name".into(), name.into()],
        }
    }

    pub(crate) fn clean_up(&self) {
        if !matches!(self.mode, Mode::Temporary(_)) || RESTARTING.load(Ordering::Relaxed) {
            return;
        }
        match remove_temporary_data(&self.root) {
            Ok(true) => {}
            Ok(false) => {
                diagnostics::event("process.preview_preserved_worktrees", serde_json::json!({}))
            }
            Err(error) => eprintln!(
                "Failed to remove preview data at {}: {error}",
                self.root.display()
            ),
        }
    }
}

fn remove_temporary_data(root: &Path) -> io::Result<bool> {
    // The default managed worktree directory can contain user files and Git
    // registrations in an external repository. Leave both sides intact.
    match fs::read_dir(root.join(platform::DATA_DIRECTORY_NAME).join("worktrees")) {
        Ok(mut entries) => {
            if entries.next().transpose()?.is_some() {
                return Ok(false);
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    diagnostics::close();
    match fs::remove_dir_all(root) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    Ok(true)
}

pub(crate) fn parse(
    args: &mut Peekable<impl Iterator<Item = OsString>>,
) -> io::Result<Option<Mode>> {
    let invalid = |message| io::Error::new(io::ErrorKind::InvalidInput, message);
    match args.peek().and_then(|arg| arg.to_str()) {
        Some("--preview") => {
            args.next();
            Ok(Some(Mode::Temporary(Uuid::new_v4())))
        }
        Some("--preview-name") => {
            args.next();
            let name = args
                .next()
                .and_then(|arg| arg.into_string().ok())
                .filter(|name| {
                    !name.is_empty()
                        && name.len() <= 48
                        && name
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                })
                .ok_or_else(|| {
                    invalid("--preview-name requires 1–48 letters, digits, hyphens, or underscores")
                })?;
            // A prefix keeps Windows device names such as CON from becoming directory names.
            Ok(Some(Mode::Named(name.to_ascii_lowercase())))
        }
        Some("--resume-preview") => {
            args.next();
            let id = args
                .next()
                .and_then(|arg| Uuid::try_parse(arg.to_str()?).ok())
                .ok_or_else(|| invalid("Invalid temporary preview identifier"))?;
            Ok(Some(Mode::Temporary(id)))
        }
        _ => Ok(None),
    }
}

fn set_data(path: PathBuf) -> io::Result<()> {
    DATA.set(path)
        .map_err(|_| io::Error::other("Preview data already initialized"))
}

pub(crate) fn init_child_data() -> io::Result<()> {
    if let Some(path) = std::env::var_os(CHILD_DATA_ENV) {
        let path = PathBuf::from(path);
        if !path.is_absolute()
            || path.file_name() != Some(OsStr::new(platform::DATA_DIRECTORY_NAME))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid preview data directory",
            ));
        }
        set_data(path)?;
    }
    Ok(())
}

pub(crate) fn data() -> Option<&'static Path> {
    DATA.get().map(PathBuf::as_path)
}

pub(crate) fn mark_restart() {
    if data().is_some() {
        RESTARTING.store(true, Ordering::Relaxed);
    }
}

#[cfg(windows)]
pub(crate) fn window_namespace() -> String {
    use sha2::{Digest, Sha256};
    if let Some(path) = data() {
        let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
        format!("Local\\Angelos.Preview.{digest:x}")
    } else {
        "Local\\Angelos.Desktop".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(args: &[&str]) -> io::Result<Option<Mode>> {
        parse(&mut args.iter().map(OsString::from).peekable())
    }

    #[test]
    fn temporary_previews_get_distinct_ids_and_can_resume() -> io::Result<()> {
        let first = mode(&["--preview"])?;
        let Some(Mode::Temporary(id)) = first else {
            panic!("expected temporary preview")
        };
        assert_ne!(mode(&["--preview"])?, first);
        assert_eq!(mode(&["--resume-preview", &id.to_string()])?, first);
        Ok(())
    }

    #[test]
    fn cleanup_preserves_managed_worktree_files() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let checkout = fixture
            .path()
            .join(platform::DATA_DIRECTORY_NAME)
            .join("worktrees/repo");
        fs::create_dir_all(&checkout)?;
        let file = checkout.join("uncommitted.txt");
        fs::write(&file, b"local changes")?;
        assert!(!remove_temporary_data(fixture.path())?);
        assert_eq!(fs::read(file)?, b"local changes");
        Ok(())
    }

    #[test]
    fn named_previews_normalize_case_and_reject_unsafe_names() -> io::Result<()> {
        assert_eq!(
            mode(&["--preview-name", "Dev_1"])?,
            Some(Mode::Named("dev_1".into()))
        );
        for invalid in ["", "..", "../work", r"a\b", "two words", "é"] {
            assert!(mode(&["--preview-name", invalid]).is_err());
        }
        assert!(mode(&["--preview-name"]).is_err());
        assert_eq!(mode(&["checkout"])?, None);
        Ok(())
    }
}

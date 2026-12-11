use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

pub(crate) const CODEX: &str = if cfg!(windows) { "codex.exe" } else { "codex" };

#[cfg(windows)]
pub(crate) fn data_dir() -> io::Result<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(|path| PathBuf::from(path).join("Angelos"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA indisponível"))
}

#[cfg(not(windows))]
pub(crate) fn data_dir() -> io::Result<PathBuf> {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::home_dir().map(|home| home.join(".local/share")))
        .map(|path| path.join("angelos"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Diretório pessoal indisponível"))
}

#[cfg(not(windows))]
pub(crate) fn shell() -> PathBuf {
    env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute() && path.is_file())
        .unwrap_or_else(|| PathBuf::from("/bin/sh"))
}

pub(crate) fn create_data_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

pub(crate) const CODEX: &str = if cfg!(windows) { "codex.exe" } else { "codex" };

#[cfg(windows)]
pub(crate) fn publish_directory(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

    let source: Vec<_> = source.as_os_str().encode_wide().chain([0]).collect();
    let destination: Vec<_> = destination.as_os_str().encode_wide().chain([0]).collect();
    // The buffers are null-terminated and flags of zero refuse an existing destination.
    if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) fn publish_directory(source: &Path, destination: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, source, CWD, destination, RenameFlags::NOREPLACE).map_err(Into::into)
}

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

#[cfg(windows)]
pub(crate) fn acquire_window_lock() -> io::Result<Option<std::os::windows::io::OwnedHandle>> {
    desktop_mutex("Local\\Angelos.Desktop")
}

#[cfg(windows)]
fn desktop_mutex(name: &str) -> io::Result<Option<std::os::windows::io::OwnedHandle>> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
    };

    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // The name is NUL terminated and the default security attributes are used.
    let raw = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    // This process owns its handle until the desktop event loop closes.
    let guard = unsafe { OwnedHandle::from_raw_handle(raw) };
    Ok((!existed).then_some(guard))
}

#[cfg(not(windows))]
pub(crate) fn acquire_window_lock() -> io::Result<Option<fs::File>> {
    let directory = env::home_dir()
        .ok_or_else(|| io::Error::other("Diretório pessoal indisponível."))?
        .join(".local/state/angelos");
    create_data_dir(&directory)?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("desktop.lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(all(test, windows))]
#[test]
fn desktop_mutex_is_exclusive_until_its_handle_closes() -> io::Result<()> {
    let name = format!("Local\\Angelos.Test.{}", uuid::Uuid::new_v4());
    let first = desktop_mutex(&name)?.unwrap();
    assert!(desktop_mutex(&name)?.is_none());
    drop(first);
    assert!(desktop_mutex(&name)?.is_some());
    Ok(())
}

#[cfg(windows)]
pub(crate) fn attach_kill_on_close_job(
    child: &std::process::Child,
) -> io::Result<std::os::windows::io::OwnedHandle> {
    use std::{
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        ptr,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    // The unnamed job handle belongs to this Angelos process and isn't inherited.
    let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    // A non-null CreateJobObjectW result is an owned kernel handle.
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // The limit structure lives through the call and both handles remain owned here.
    unsafe {
        if SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            ptr::from_ref(&limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
            || AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(job)
}

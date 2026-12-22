use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

/// Use a native working directory for interactive processes while keeping the
/// canonical checkout path for identity checks and persistence.
pub(crate) fn terminal_directory(path: &Path) -> &Path {
    #[cfg(windows)]
    let path = dunce::simplified(path);
    path
}

#[cfg(all(test, windows))]
#[test]
fn terminal_directory_simplifies_local_paths_when_safe() {
    let extended = Path::new(r"\\?\C:\github\projeto com acento\revisão");
    let native = Path::new(r"C:\github\projeto com acento\revisão");
    assert_eq!(terminal_directory(extended).as_os_str(), native.as_os_str());
    assert_eq!(terminal_directory(native).as_os_str(), native.as_os_str());

    let long = format!(r"\\?\C:\{}\{}", "a".repeat(150), "b".repeat(150));
    for path in [r"\\?\C:\checkout.", r"\\?\C:\AUX.txt", long.as_str()] {
        assert_eq!(terminal_directory(Path::new(path)).as_os_str(), path);
    }
}

#[cfg(test)]
#[test]
fn terminal_directory_reaches_shells_through_the_pty() {
    use gpui_terminal::{GridSize, PtyCommand, PtyTransport, TerminalBuilder};
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    let checkout = tempfile::Builder::new()
        .prefix("angelos checkout ")
        .tempdir()
        .unwrap();
    let canonical = checkout.path().canonicalize().unwrap();
    let directory = terminal_directory(&canonical);
    #[cfg(windows)]
    let shells = [
        PtyCommand::new("powershell.exe")
            .arg("-NoProfile")
            .arg("-Command")
            .arg("prompt"),
        PtyCommand::new("cmd.exe").arg("/d").arg("/c").arg("cd"),
    ];
    #[cfg(not(windows))]
    let shells = [PtyCommand::new("/bin/sh").arg("-c").arg("pwd")];

    for command in shells {
        let command = command.cwd(directory);
        let (output_tx, output_rx) = mpsc::channel();
        let terminal = TerminalBuilder::new()
            .size(GridSize {
                columns: 512,
                rows: 8,
            })
            .on_output(move |bytes| {
                let _ = output_tx.send(bytes.to_vec());
            })
            .connect(|sink| PtyTransport::spawn(&command, sink))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        let expected = directory.to_string_lossy();
        let mut output = Vec::new();
        while !String::from_utf8_lossy(&output).contains(expected.as_ref()) {
            let chunk = output_rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|error| {
                    panic!("{command:?}: {error}: {}", String::from_utf8_lossy(&output))
                });
            output.extend(chunk);
            // ConPTY asks for the cursor position before allowing a console app
            // to write. Answer here because this test has no terminal view.
            if cfg!(windows) && output.ends_with(b"\x1b[6n") {
                terminal.write(b"\x1b[1;1R").unwrap();
            }
        }
        #[cfg(windows)]
        assert!(!String::from_utf8_lossy(&output).contains(r"\\?\"));
    }
}

#[cfg(windows)]
pub(crate) fn publish_directory(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

    let source: Vec<_> = source.as_os_str().encode_wide().chain([0]).collect();
    let destination: Vec<_> = destination.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: Both buffers are NUL terminated and live through the call.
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
pub(crate) const DATA_DIRECTORY_NAME: &str = "Angelos";
#[cfg(not(windows))]
pub(crate) const DATA_DIRECTORY_NAME: &str = "angelos";

pub(crate) fn data_dir() -> io::Result<PathBuf> {
    crate::preview::data().map_or_else(default_data_dir, |path| Ok(path.to_owned()))
}

#[cfg(windows)]
fn default_data_dir() -> io::Result<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(|path| PathBuf::from(path).join(DATA_DIRECTORY_NAME))
        .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::NotFound, "localAppDataUnavailable"))
}

#[cfg(not(windows))]
fn default_data_dir() -> io::Result<PathBuf> {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::home_dir().map(|home| home.join(".local/share")))
        .map(|path| path.join(DATA_DIRECTORY_NAME))
        .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::NotFound, "homeDirectoryUnavailable"))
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
    desktop_mutex(&crate::preview::window_namespace())
}

#[cfg(windows)]
fn desktop_mutex(name: &str) -> io::Result<Option<std::os::windows::io::OwnedHandle>> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
    };

    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: The name is NUL terminated and null selects default security attributes.
    let raw = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: GetLastError takes no arguments and retrieves this thread's last error.
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    // SAFETY: The successful call transferred one owned handle to this process.
    let guard = unsafe { OwnedHandle::from_raw_handle(raw) };
    Ok((!existed).then_some(guard))
}

#[cfg(not(windows))]
pub(crate) fn acquire_window_lock() -> io::Result<Option<fs::File>> {
    let directory = match crate::preview::data() {
        Some(data) => data.to_owned(),
        None => env::home_dir()
            .ok_or_else(|| {
                crate::i18n::io_message(io::ErrorKind::Other, "homeDirectoryUnavailable")
            })?
            .join(".local/state/angelos"),
    };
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

    // SAFETY: Null pointers select default security attributes and an unnamed job.
    let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: A non-null CreateJobObjectW result is an owned kernel handle.
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: The limit structure lives through the call and both handles remain owned here.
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

pub(crate) fn lock_file(path: &Path) -> io::Result<fs::File> {
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    lock.lock()?;
    Ok(lock)
}

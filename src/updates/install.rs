use std::{
    env,
    ffi::OsString,
    fs, io,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

use gpui_pre_reqwest::{blocking::Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Asset, INSTALLED, RELEASES};
use crate::{diagnostics, platform};

pub(super) const MAX_PACKAGE_SIZE: u64 = 256 * 1024 * 1024;
const MAX_BINARY_SIZE: u64 = 512 * 1024 * 1024;
const RECEIPT: &str = "update-result.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) enum Target {
    WindowsSetup,
    WindowsPortable,
    LinuxArchive,
}

impl Target {
    pub(crate) fn detect() -> io::Result<Self> {
        let exe = env::current_exe()?;
        Self::for_executable(&exe)
    }

    fn for_executable(exe: &Path) -> io::Result<Self> {
        let parent = directory(exe)?;
        // A package manager or system administrator owns binaries outside
        // writable user locations such as a directory extracted by the user.
        if !parent.metadata()?.is_dir()
            || parent.starts_with("/usr")
            || parent.starts_with("/opt")
            || parent.starts_with("/bin")
            || parent.starts_with("/sbin")
            || parent.starts_with("/nix/store")
        {
            return Err(io::Error::other("installation is managed externally"));
        }
        let _ = tempfile::NamedTempFile::new_in(parent)?;
        if cfg!(all(windows, target_arch = "x86_64"))
            && exe
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("angelos.exe"))
        {
            let setup = fs::read_dir(parent)?.filter_map(Result::ok).any(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                name.starts_with("unins") && name.ends_with(".exe")
            });
            return Ok(if setup {
                Self::WindowsSetup
            } else {
                Self::WindowsPortable
            });
        }
        if cfg!(all(target_os = "linux", target_arch = "x86_64"))
            && exe.file_name().is_some_and(|name| name == "angelos")
        {
            return Ok(Self::LinuxArchive);
        }
        Err(io::Error::other("unsupported installation"))
    }

    pub(super) fn filename(self, version: &str) -> String {
        let suffix = match self {
            Self::WindowsSetup => "Setup.exe",
            Self::WindowsPortable => "Windows-x64.zip",
            Self::LinuxArchive => "Linux-x64.tar.gz",
        };
        format!("Angelos-{version}-{suffix}")
    }
}

pub(crate) struct Progress {
    pub(crate) received: AtomicU64,
    pub(crate) total: u64,
    pub(crate) cancelled: AtomicBool,
}

impl Progress {
    pub(crate) fn new(total: u64) -> Self {
        Self {
            received: AtomicU64::new(0),
            total,
            cancelled: AtomicBool::new(false),
        }
    }
}

pub(crate) struct StagedUpdate {
    directory: tempfile::TempDir,
    asset: Asset,
    target: Target,
    version: String,
}

pub(crate) fn download(
    tag: &str,
    asset: Asset,
    target: Target,
    progress: &Progress,
) -> io::Result<StagedUpdate> {
    let version = newer_version(tag)?;
    if asset.name != target.filename(&version) {
        return Err(io::Error::other("unexpected update package"));
    }
    let client = Client::builder()
        .https_only(true)
        .user_agent(concat!("Angelos/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(300))
        .redirect(Policy::custom(|attempt| {
            let url = attempt.url();
            if attempt.previous().len() <= 5
                && url.scheme() == "https"
                && matches!(
                    url.host_str(),
                    Some(
                        "github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                    )
                )
            {
                attempt.follow()
            } else {
                attempt.error("unexpected update redirect")
            }
        }))
        .build()
        .map_err(io::Error::other)?;
    let dir = tempfile::Builder::new()
        .prefix("angelos-update-")
        .tempdir()?;
    let response = client
        .get(format!("{RELEASES}/download/{tag}/{}", asset.name))
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(io::Error::other)?;
    let mut file = fs::File::create(dir.path().join(&asset.name))?;
    copy_verified(response, &mut file, &asset, progress)?;
    file.sync_all()?;
    Ok(StagedUpdate {
        directory: dir,
        asset,
        target,
        version,
    })
}

fn newer_version(tag: &str) -> io::Result<String> {
    if !tag.starts_with('v') {
        return Err(io::Error::other("invalid update tag"));
    }
    let version = super::parse_release_tag(tag).map_err(io::Error::other)?;
    let installed = semver::Version::parse(INSTALLED).map_err(io::Error::other)?;
    if !version.pre.is_empty()
        || !version.build.is_empty()
        || !version.cmp_precedence(&installed).is_gt()
    {
        return Err(io::Error::other("update must be a newer stable version"));
    }
    Ok(version.to_string())
}

fn copy_verified(
    mut source: impl Read,
    mut destination: impl Write,
    asset: &Asset,
    progress: &Progress,
) -> io::Result<()> {
    let expected = asset
        .expected_hash()
        .ok_or_else(|| io::Error::other("missing package SHA-256"))?;
    if asset.size == 0 || asset.size > MAX_PACKAGE_SIZE {
        return Err(io::Error::other("invalid package size"));
    }
    let mut hash = Sha256::new();
    let mut count = 0;
    let mut buf = [0; 64 * 1024];
    loop {
        if progress.cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "download cancelled",
            ));
        }
        let amount = source.read(&mut buf)?;
        if amount == 0 {
            break;
        }
        count += amount as u64;
        if count > asset.size {
            return Err(io::Error::other("package exceeds expected size"));
        }
        let bytes = &buf[..amount];
        hash.update(bytes);
        destination.write_all(bytes)?;
        progress.received.store(count, Ordering::Relaxed);
    }
    if count != asset.size || !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(expected) {
        return Err(io::Error::other("update package size or checksum mismatch"));
    }
    Ok(())
}

fn directory(path: &Path) -> io::Result<&Path> {
    path.parent()
        .ok_or_else(|| io::Error::other("path has no parent"))
}

#[derive(Deserialize, Serialize)]
struct Plan {
    executable: PathBuf,
    args: Vec<OsString>,
    version: String,
    asset: Asset,
    target: Target,
    #[cfg(windows)]
    desktop_pid: u32,
}

impl StagedUpdate {
    pub(crate) fn start(&self, args: Vec<OsString>) -> io::Result<ChildStdin> {
        self.start_from(env::current_exe()?, args)
    }

    fn start_from(&self, executable: PathBuf, args: Vec<OsString>) -> io::Result<ChildStdin> {
        let target = Target::for_executable(&executable)?;
        if target != self.target {
            return Err(io::Error::other("installation type changed"));
        }
        let plan = Plan {
            executable,
            args,
            version: self.version.clone(),
            asset: self.asset.clone(),
            target,
            #[cfg(windows)]
            desktop_pid: std::process::id(),
        };
        let staging = self.directory.path();
        let plan_file = staging.join("plan.json");
        fs::write(&plan_file, serde_json::to_vec(&plan)?)?;
        let helper = staging.join(if cfg!(windows) {
            "helper.exe"
        } else {
            "helper"
        });
        fs::copy(&plan.executable, &helper)?;
        let mut command = Command::new(&helper);
        if let Some(data) = crate::preview::data() {
            command.env(crate::preview::CHILD_DATA_ENV, data);
        } else {
            command.env_remove(crate::preview::CHILD_DATA_ENV);
        }
        let mut child = command
            .arg("--apply-update")
            .arg(&plan_file)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("update helper did not open its input pipe"))
    }

    pub(crate) fn handoff(self) {
        // The helper removes the staged files after it receives the commit byte and EOF.
        let _ = self.directory.keep();
    }
}

pub(crate) fn run_helper(path: &Path) -> io::Result<()> {
    let staging = directory(path)?;
    if path.file_name().is_none_or(|name| name != "plan.json")
        || !is_staging_path(staging)
        || env::current_exe()?
            .parent()
            .and_then(|p| p.canonicalize().ok())
            != Some(staging.canonicalize()?)
    {
        return Err(io::Error::other("unexpected update staging directory"));
    }
    let result = run_staged(path, staging);
    clean_helper(staging);
    result
}

fn run_staged(path: &Path, staging: &Path) -> io::Result<()> {
    let plan: Plan = serde_json::from_reader(fs::File::open(path)?)?;
    #[cfg(windows)]
    let desktop = desktop_process(plan.desktop_pid)?;
    let mut stdin = io::stdin().lock();
    // The desktop writes a byte to commit to shutdown, then EOF arrives
    // when the desktop process releases its end of the pipe.
    let mut signal = [0];
    stdin.read_exact(&mut signal)?;
    if signal != [1] || stdin.read(&mut signal)? != 0 {
        return Err(io::Error::other("update handoff rejected"));
    }
    #[cfg(windows)]
    wait_desktop_exit(desktop)?;
    let result = apply(&plan, staging);
    diagnostics::event(
        "workspace.updates.install.result",
        serde_json::json!({
            "ok": result.is_ok(), "version": plan.version, "error": result.as_ref().err().map(ToString::to_string),
        }),
    );
    if result.is_err() {
        let _ = write_receipt(false);
        // Relaunch the original executable if it is still available.
        let _ = Command::new(&plan.executable).args(&plan.args).spawn();
    }
    result
}

#[cfg(windows)]
fn desktop_process(pid: u32) -> io::Result<Option<std::os::windows::io::OwnedHandle>> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{Foundation::ERROR_INVALID_PARAMETER, System::Threading::OpenProcess};

    // SAFETY: OpenProcess takes a process ID and flags, with no pointer arguments.
    let handle = unsafe { OpenProcess(0x0010_0000, 0, pid) };
    if !handle.is_null() {
        // SAFETY: The successful call transferred ownership of the returned handle.
        return Ok(Some(unsafe { OwnedHandle::from_raw_handle(handle) }));
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
        return Ok(None);
    }
    Err(error)
}

#[cfg(windows)]
fn wait_desktop_exit(desktop: Option<std::os::windows::io::OwnedHandle>) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject};

    if let Some(desktop) = desktop {
        // SAFETY: The owned process handle grants SYNCHRONIZE and lives through the wait.
        if unsafe { WaitForSingleObject(desktop.as_raw_handle(), 20_000) } != WAIT_OBJECT_0 {
            return Err(io::Error::other("desktop did not exit before the update"));
        }
    }
    Ok(())
}

fn matching_version(path: &Path, version: &str) -> io::Result<()> {
    let output = Command::new(path).arg("--update-version").output()?;
    if !output.status.success() || output.stdout != version.as_bytes() {
        return Err(io::Error::other(
            "installed executable has an unexpected version",
        ));
    }
    Ok(())
}

fn apply(plan: &Plan, staging: &Path) -> io::Result<()> {
    newer_version(&format!("v{}", plan.version))?;
    if plan.asset.name != plan.target.filename(&plan.version)
        || Target::for_executable(&plan.executable)? != plan.target
    {
        return Err(io::Error::other("update does not match the installation"));
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    let lock = loop {
        if let Some(lock) = platform::acquire_window_lock()? {
            break lock;
        }
        if Instant::now() >= deadline {
            return Err(io::Error::other("Angelos is still running"));
        }
        thread::sleep(Duration::from_millis(100));
    };
    let package = staging.join(&plan.asset.name);
    copy_verified(
        fs::File::open(&package)?,
        io::sink(),
        &plan.asset,
        &Progress::new(plan.asset.size),
    )?;

    let replacement = match plan.target {
        Target::WindowsSetup => {
            let status = Command::new(package)
                .args([
                    "/VERYSILENT",
                    "/SUPPRESSMSGBOXES",
                    "/SP-",
                    "/NORESTART",
                    "/NOCLOSEAPPLICATIONS",
                    "/NORESTARTAPPLICATIONS",
                ])
                .arg({
                    let mut arg = OsString::from("/DIR=");
                    arg.push(directory(&plan.executable)?);
                    arg
                })
                .status()?;
            if !status.success() {
                return Err(io::Error::other(format!("installer exited with {status}")));
            }
            None
        }
        _ => Some(replace_portable(plan, &package)?),
    };
    drop(lock);

    let result = matching_version(&plan.executable, &plan.version)
        .and_then(|()| launch_updated(plan, staging));
    // The temporary backup is removed on successful startup.
    if let Some(backup) = replacement
        && result.is_err()
    {
        restore_backup(backup, &plan.executable)?;
    }
    result
}

fn launch_updated(plan: &Plan, staging: &Path) -> io::Result<()> {
    let marker = staging.join("desktop-ready");
    let mut child = Command::new(&plan.executable)
        .arg("--update-ready")
        .arg(&marker)
        .args(&plan.args)
        .spawn()?;
    wait_ready(&mut child, &marker, Duration::from_secs(30))
}

fn wait_ready(child: &mut Child, marker: &Path, timeout: Duration) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        if child.try_wait()?.is_some() {
            return Err(io::Error::other("updated app exited during startup"));
        }
        if marker.is_file() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            child.kill()?;
            child.wait()?;
            return Err(io::Error::other("updated app did not confirm startup"));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

pub(crate) fn confirm_startup(marker: &Path) {
    if marker
        .file_name()
        .is_some_and(|name| name == "desktop-ready")
        && directory(marker).is_ok_and(is_staging_path)
    {
        let _ = write_receipt(true);
        let _ = fs::write(marker, []);
    }
}

fn is_staging_path(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with("angelos-update-"))
        && fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_dir())
        && matches!((path.canonicalize(), env::temp_dir().canonicalize()),
            (Ok(path), Ok(temp)) if path.parent() == Some(temp.as_path()))
}

fn write_receipt(success: bool) -> io::Result<()> {
    let directory = platform::data_dir()?;
    platform::create_data_dir(&directory)?;
    crate::accounts::write_atomic(
        &directory.join(RECEIPT),
        if success { b"true" } else { b"false" },
    )
}

pub(crate) fn take_receipt() -> Option<bool> {
    let path = platform::data_dir().ok()?.join(RECEIPT);
    let success = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
    let _ = fs::remove_file(path);
    Some(success)
}

fn clean_helper(staging: &Path) {
    #[cfg(windows)]
    {
        // Windows keeps the helper executable open until exit. A child
        // running in the background removes this private staging directory.
        use std::os::windows::process::CommandExt;
        if let Ok(entries) = fs::read_dir(staging) {
            for entry in entries.flatten() {
                if entry.file_name() != "helper.exe" {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        let _ = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command",
                "Wait-Process -Id ([int]$env:ANGELOS_HELPER_PID) -ErrorAction SilentlyContinue; [IO.File]::Delete([IO.Path]::Combine($env:ANGELOS_UPDATE_DIR, 'helper.exe')); [IO.Directory]::Delete($env:ANGELOS_UPDATE_DIR)"])
            .env("ANGELOS_HELPER_PID", std::process::id().to_string())
            .env("ANGELOS_UPDATE_DIR", staging)
            .creation_flags(0x08000000)
            .spawn();
    }
    #[cfg(not(windows))]
    let _ = fs::remove_dir_all(staging);
}

fn replace_portable(plan: &Plan, package: &Path) -> io::Result<tempfile::NamedTempFile> {
    let parent = directory(&plan.executable)?;
    let mut incoming = tempfile::Builder::new()
        .suffix(env::consts::EXE_SUFFIX)
        .tempfile_in(parent)?;
    extract(
        plan.target,
        fs::File::open(package)?,
        incoming.as_file_mut(),
    )?;
    incoming
        .as_file()
        .set_permissions(fs::metadata(&plan.executable)?.permissions())?;
    incoming.as_file().sync_all()?;
    let incoming = incoming.into_temp_path();
    matching_version(&incoming, &plan.version)?;
    let backup = tempfile::NamedTempFile::new_in(parent)?;
    fs::copy(&plan.executable, backup.path())?;
    incoming
        .persist(&plan.executable)
        .map_err(|error| error.error)?;
    Ok(backup)
}

fn restore_backup(backup: tempfile::NamedTempFile, executable: &Path) -> io::Result<()> {
    backup
        .into_temp_path()
        .persist(executable)
        .map_err(|error| {
            let detail = error.error;
            let _ = error.path.keep();
            detail
        })
}

fn extract(target: Target, file: fs::File, out: &mut fs::File) -> io::Result<()> {
    match target {
        #[cfg(target_os = "linux")]
        Target::LinuxArchive => {
            let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
            let mut entries = archive.entries()?;
            {
                let mut entry = entries
                    .next()
                    .ok_or_else(|| io::Error::other("empty update archive"))??;
                if entry.path()?.as_ref() != Path::new("angelos")
                    || !entry.header().entry_type().is_file()
                {
                    return Err(io::Error::other("unexpected Linux archive entry"));
                }
                let size = entry.size();
                copy_binary(&mut entry, out, size)?;
            }
            if entries.next().is_some() {
                return Err(io::Error::other("extra Linux archive entries"));
            }
            Ok(())
        }
        #[cfg(windows)]
        Target::WindowsPortable => {
            let mut archive = zip::ZipArchive::new(file).map_err(io::Error::other)?;
            if archive.len() != 1 {
                return Err(io::Error::other("unexpected ZIP entries"));
            }
            let mut entry = archive.by_index(0).map_err(io::Error::other)?;
            if entry.name() != "angelos.exe" || !entry.is_file() || entry.is_symlink() {
                return Err(io::Error::other("unexpected Windows archive entry"));
            }
            let size = entry.size();
            copy_binary(&mut entry, out, size)
        }
        _ => Err(io::Error::other("unsupported update archive")),
    }
}

fn copy_binary(input: impl Read, out: &mut fs::File, size: u64) -> io::Result<()> {
    if size == 0 || size > MAX_BINARY_SIZE || io::copy(&mut input.take(size + 1), out)? != size {
        return Err(io::Error::other("invalid executable size"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(payload: &[u8]) -> Asset {
        Asset {
            name: "package".into(),
            size: payload.len() as u64,
            digest: Some(format!("sha256:{:x}", Sha256::digest(payload))),
        }
    }

    #[test]
    fn verifies_stream_integrity_and_reports_byte_progress() {
        let asset = asset(b"test package");
        let progress = Progress::new(asset.size);
        let mut output = Vec::new();
        copy_verified(&b"test package"[..], &mut output, &asset, &progress).unwrap();
        assert_eq!(output, b"test package");
        assert_eq!(progress.received.load(Ordering::Relaxed), asset.size);

        for invalid in ["test packag", "test packages", "Test package"] {
            assert!(copy_verified(invalid.as_bytes(), io::sink(), &asset, &progress).is_err());
        }

        progress.cancelled.store(true, Ordering::Relaxed);
        let error = copy_verified(&b"test package"[..], io::sink(), &asset, &progress).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    }

    #[cfg(all(any(windows, target_os = "linux"), target_arch = "x86_64"))]
    #[test]
    fn package_remains_available_when_preparing_the_update_helper_fails() -> io::Result<()> {
        let installation = tempfile::tempdir()?;
        let (target, name, helper) = if cfg!(windows) {
            (Target::WindowsPortable, "angelos.exe", "helper.exe")
        } else {
            (Target::LinuxArchive, "angelos", "helper")
        };
        let executable = installation.path().join(name);
        fs::write(&executable, b"fixture executable")?;
        let directory = tempfile::tempdir()?;
        let asset = asset(b"verified package");
        let package = directory.path().join(&asset.name);
        fs::write(&package, b"verified package")?;
        // A directory at the helper path deterministically causes the executable copy to fail.
        fs::create_dir(directory.path().join(helper))?;
        let staged = StagedUpdate {
            directory,
            asset,
            target,
            version: "999.0.0".into(),
        };
        assert!(staged.start_from(executable, Vec::new()).is_err());
        assert_eq!(fs::read(package)?, b"verified package");
        Ok(())
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn accepts_only_the_expected_executable_archive_entry() {
        let (target, name) = if cfg!(windows) {
            (Target::WindowsPortable, "angelos.exe")
        } else {
            (Target::LinuxArchive, "angelos")
        };
        for (entry, expected_success) in [(name, true), ("nested/angelos", false)] {
            let file = tempfile::tempfile().unwrap();
            #[cfg(windows)]
            {
                let mut zip = zip::ZipWriter::new(&file);
                zip.start_file(entry, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(b"binary").unwrap();
                zip.finish().unwrap();
            }
            #[cfg(target_os = "linux")]
            {
                let gzip = flate2::write::GzEncoder::new(&file, flate2::Compression::default());
                let mut tar = tar::Builder::new(gzip);
                let mut header = tar::Header::new_gnu();
                header.set_size(6);
                header.set_mode(0o755);
                tar.append_data(&mut header, entry, &b"binary"[..]).unwrap();
                tar.into_inner().unwrap().finish().unwrap();
            }
            use std::io::Seek as _;
            (&file).rewind().unwrap();
            let mut output = tempfile::tempfile().unwrap();
            assert_eq!(extract(target, file, &mut output).is_ok(), expected_success);
            if expected_success {
                output.rewind().unwrap();
                let mut bytes = Vec::new();
                output.read_to_end(&mut bytes).unwrap();
                assert_eq!(bytes, b"binary");
            }
        }
    }
}

//! Git discovery for local projects. Git owns the checkout catalog.

use std::{
    ffi::OsStr,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Repository {
    pub(crate) root: PathBuf,
    pub(crate) common_dir: PathBuf,
    pub(crate) git_dir: PathBuf,
}

pub(crate) fn clone_repository(
    source: &str,
    destination: &Path,
    cancelled: &AtomicBool,
) -> io::Result<()> {
    let parent = destination
        .parent()
        .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Other, "invalidCloneDestination"))?;
    if cancelled.load(Ordering::Acquire) {
        return Err(crate::i18n::io_message(io::ErrorKind::Interrupted, "cloneCancelled"));
    }
    if destination.symlink_metadata().is_ok() {
        return Err(crate::i18n::io_message(io::ErrorKind::AlreadyExists, "cloneDestinationExists"));
    }
    let staging = tempfile::Builder::new()
        .prefix(".angelos-clone-")
        .tempdir_in(parent)?;
    let folder = staging
        .path()
        .file_name()
        .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Other, "invalidCloneStaging"))?;
    let relative_checkout = Path::new(folder).join("repository");
    let checkout = parent.join(&relative_checkout);
    let source = git_argument_path(Path::new(source));
    let mut git = command(
        parent,
        &[
            OsStr::new("-c"),
            OsStr::new("protocol.ext.allow=never"),
            OsStr::new("clone"),
            OsStr::new("--"),
            source.as_os_str(),
            relative_checkout.as_os_str(),
        ],
    );
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        git.process_group(0);
    }
    let mut child = git.stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    #[cfg(windows)]
    let job = crate::platform::attach_kill_on_close_job(&child).inspect_err(|_| {
        let _ = child.kill();
        let _ = child.wait();
    })?;
    loop {
        if cancelled.load(Ordering::Acquire) {
            #[cfg(windows)]
            drop(job);
            #[cfg(target_os = "linux")]
            if let Some(group) = rustix::process::Pid::from_raw(child.id() as i32) {
                let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
            }
            let _ = child.kill();
            child.wait()?;
            return Err(crate::i18n::io_message(io::ErrorKind::Interrupted, "cloneCancelled"));
        }
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return crate::platform::publish_directory(&checkout, destination);
            }
            return Err(crate::i18n::io_message(io::ErrorKind::Other, "gitCloneFailed"));
        }
        std::thread::sleep(Duration::from_millis(75));
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Checkout {
    pub(crate) managed: bool,
    pub(crate) imported: bool,
    pub(crate) path: PathBuf,
    pub(crate) name: Option<String>,
    pub(crate) head: Option<String>,
    pub(crate) branch: Option<String>,
    pub(crate) bare: bool,
    pub(crate) locked: bool,
    pub(crate) lock_reason: Option<String>,
    pub(crate) prunable: bool,
}

fn command(cwd: &Path, args: &[impl AsRef<OsStr>]) -> Command {
    let mut command = Command::new("git");
    #[cfg(windows)]
    command.args(["-c", "core.longpaths=true"]);
    command
        .current_dir(cwd)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}

pub(crate) fn run(cwd: &Path, args: &[impl AsRef<OsStr>]) -> io::Result<Vec<u8>> {
    let output = command(cwd, args).output()?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ))
    }
}

#[derive(PartialEq, Eq)]
pub(crate) struct Changes {
    pub(crate) operation: Option<&'static str>,
    pub(crate) files: Vec<ChangedFile>,
    pub(crate) branch: BranchStatus,
    pub(crate) staged: String,
    pub(crate) unstaged: String,
    pub(crate) staged_truncated: bool,
    pub(crate) unstaged_truncated: bool,
}

#[derive(PartialEq, Eq)]
pub(crate) struct BranchStatus {
    oid: String,
    pub(crate) name: String,
    pub(crate) detached: bool,
    pub(crate) unborn: bool,
    pub(crate) upstream: Option<String>,
    pub(crate) divergence: Option<(u64, u64)>,
}

fn branch_status(path: &Path) -> io::Result<BranchStatus> {
    let bytes = run(
        path,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=no",
        ],
    )?;
    let status = String::from_utf8_lossy(&bytes);
    let header = |key: &str| status.lines().find_map(|line| line.strip_prefix(key));
    let name = header("# branch.head ").ok_or_else(invalid_output)?;
    let oid = header("# branch.oid ").ok_or_else(invalid_output)?;
    let detached = name == "(detached)";
    let divergence = header("# branch.ab ").and_then(|pair| {
        let (ahead, behind) = pair.split_once(' ')?;
        Some((
            ahead.strip_prefix('+')?.parse().ok()?,
            behind.strip_prefix('-')?.parse().ok()?,
        ))
    });
    Ok(BranchStatus {
        oid: oid.to_owned(),
        name: if detached {
            oid.chars().take(12).collect()
        } else {
            name.to_owned()
        },
        detached,
        unborn: oid == "(initial)",
        upstream: header("# branch.upstream ").map(str::to_owned),
        divergence,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineStats {
    Binary,
    Text(u64, u64),
}

#[derive(PartialEq, Eq)]
pub(crate) struct ChangedFile {
    pub(crate) stats: Option<LineStats>,
    pub(crate) path: PathBuf,
    pub(crate) previous: Option<PathBuf>,
    pub(crate) staged: bool,
    pub(crate) unstaged: bool,
    pub(crate) untracked: bool,
    pub(crate) conflicted: bool,
    rename_in_worktree: bool,
}

pub(crate) enum ChangeAction {
    Stage(PathBuf),
    StageAll,
    Unstage(PathBuf),
    Commit(String),
    Fetch,
    Push,
}

impl ChangeAction {
    pub(crate) fn audit_name(&self) -> &'static str {
        match self {
            Self::Stage(_) => "git.stage",
            Self::StageAll => "git.stage_all",
            Self::Unstage(_) => "git.unstage",
            Self::Commit(_) => "git.commit",
            Self::Fetch => "git.fetch",
            Self::Push => "git.push",
        }
    }
}

pub(crate) fn apply_change(path: &Path, action: ChangeAction) -> io::Result<()> {
    let (file, stage) = match action {
        ChangeAction::Stage(file) => (file, true),
        ChangeAction::StageAll => {
            run(path, &["add", "--all", "--"])?;
            return Ok(());
        }
        ChangeAction::Unstage(file) => (file, false),
        ChangeAction::Commit(message) => {
            if message.trim().is_empty() {
                return Err(crate::i18n::io_message(io::ErrorKind::Other, "gitCommitMessageRequired"));
            }
            run(path, &["commit", "-m", &message])?;
            return Ok(());
        }
        ChangeAction::Fetch => {
            run(path, &["fetch", "--all", "--no-tags"]).map_err(|_| {
                crate::i18n::io_message(io::ErrorKind::Other, "gitFetchFailed")
            })?;
            return Ok(());
        }
        ChangeAction::Push => return push_current(path),
    };
    if !file
        .components()
        .all(|component| matches!(component, std::path::Component::Normal(_)))
        || file.as_os_str().is_empty()
    {
        return Err(crate::i18n::io_message(io::ErrorKind::Other, "invalidGitPath"));
    }
    let args = if stage {
        vec!["--literal-pathspecs", "add", "--"]
    } else if run(path, &["rev-parse", "--verify", "HEAD"]).is_ok() {
        vec!["--literal-pathspecs", "restore", "--staged", "--"]
    } else {
        vec!["--literal-pathspecs", "rm", "--cached", "--"]
    };
    let files = changed_files(path)?;
    let previous = files
        .iter()
        .find(|row| row.path == file && (!stage || row.rename_in_worktree))
        .and_then(|row| row.previous.as_deref());
    let args = args
        .into_iter()
        .map(OsStr::new)
        .chain([file.as_os_str()])
        .chain(previous.map(Path::as_os_str))
        .collect::<Vec<_>>();
    run(path, &args)?;
    Ok(())
}

fn push_current(path: &Path) -> io::Result<()> {
    let branch = run(path, &["symbolic-ref", "--quiet", "HEAD"])
        .map_err(|_| crate::i18n::io_message(io::ErrorKind::Other, "gitPushBranchRequired"))?;
    let branch = std::str::from_utf8(&branch)
        .map_err(|_| invalid_output())?
        .trim_end_matches(['\r', '\n']);
    let upstream = run(
        path,
        &[
            "for-each-ref",
            "--format=%(upstream:remotename)%00%(upstream:remoteref)",
            "--",
            branch,
        ],
    )?;
    let upstream = std::str::from_utf8(&upstream)
        .map_err(|_| invalid_output())?
        .trim_end_matches(['\r', '\n']);
    let (remote, target) = upstream
        .split_once('\0')
        .filter(|(remote, target)| {
            !remote.is_empty() && *remote != "." && target.starts_with("refs/heads/")
        })
        .ok_or_else(|| {
            crate::i18n::io_message(io::ErrorKind::Other, "gitPushUpstreamRequired")
        })?;
    run(
        path,
        &[
            "-c",
            &format!("remote.{remote}.mirror=false"),
            "push",
            "--no-follow-tags",
            "--",
            remote,
            &format!("{branch}:{target}"),
        ],
    )
    .map_err(|_| {
        crate::i18n::io_message(io::ErrorKind::Other, "gitPushFailed")
    })?;
    Ok(())
}

fn changed_files(path: &Path) -> io::Result<Vec<ChangedFile>> {
    let records = run(
        path,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain=v1",
            "-z",
            "--find-renames",
            "--untracked-files=all",
        ],
    )?;
    parse_changed_files(&records)
}

fn parse_changed_files(records: &[u8]) -> io::Result<Vec<ChangedFile>> {
    let records = records.strip_suffix(&[0]).unwrap_or(records);
    let mut rows = records.split(|byte| *byte == 0);
    let mut files = Vec::new();
    if records.is_empty() {
        return Ok(files);
    }
    while let Some(row) = rows.next() {
        let [index, worktree, b' ', name @ ..] = row else {
            return Err(invalid_output());
        };
        let renamed = *index == b'R' || *worktree == b'R';
        let copied = *index == b'C' || *worktree == b'C';
        let origin = if renamed || copied {
            Some(native_path(rows.next().ok_or_else(invalid_output)?)?)
        } else {
            None
        };
        let conflicted = *index == b'U'
            || *worktree == b'U'
            || matches!((*index, *worktree), (b'A', b'A') | (b'D', b'D'));
        files.push(ChangedFile {
            stats: None,
            path: native_path(name)?,
            previous: origin.filter(|_| renamed),
            staged: !conflicted && !matches!(index, b' ' | b'?'),
            unstaged: *worktree != b' ',
            untracked: *index == b'?',
            conflicted,
            rename_in_worktree: *worktree == b'R',
        });
    }
    Ok(files)
}

fn pending_operation(git_dir: &Path) -> io::Result<Option<&'static str>> {
    for (marker, operation) in [
        ("rebase-merge", "Rebase"),
        ("rebase-apply", "rebase-apply"),
        ("MERGE_HEAD", "Merge"),
        ("CHERRY_PICK_HEAD", "Cherry-pick"),
        ("REVERT_HEAD", "Revert"),
        ("sequencer", "sequencer"),
        ("BISECT_START", "Bisect"),
    ] {
        if git_dir.join(marker).try_exists()? {
            return Ok(Some(operation));
        }
    }
    Ok(None)
}

fn line_stats(
    path: &Path,
    unborn: bool,
) -> io::Result<std::collections::HashMap<PathBuf, LineStats>> {
    let base = if unborn { "--cached" } else { "HEAD" };
    let output = run(
        path,
        &[
            "diff",
            "--numstat",
            "-z",
            "--find-renames",
            "--no-ext-diff",
            "--no-textconv",
            base,
            "--",
        ],
    )?;
    let mut stats = std::collections::HashMap::new();
    let mut records = output.split(|byte| *byte == 0);
    while let Some(row) = records.next().filter(|row| !row.is_empty()) {
        let mut fields = row.splitn(3, |byte| *byte == b'\t');
        let added = fields.next().ok_or_else(invalid_output)?;
        let removed = fields.next().ok_or_else(invalid_output)?;
        let mut name = fields.next().ok_or_else(invalid_output)?;
        if name.is_empty() {
            // A rename is encoded as an empty path, then old and new NUL-delimited paths.
            records.next().ok_or_else(invalid_output)?;
            name = records.next().ok_or_else(invalid_output)?;
        }
        let count = |bytes| {
            std::str::from_utf8(bytes)
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                .ok_or_else(invalid_output)
        };
        let stat = if added == b"-" && removed == b"-" {
            LineStats::Binary
        } else {
            LineStats::Text(count(added)?, count(removed)?)
        };
        stats.insert(native_path(name)?, stat);
    }
    Ok(stats)
}

pub(crate) fn changes(path: &Path, file: Option<&Path>) -> io::Result<Changes> {
    let mut files = changed_files(path)?;
    let branch = branch_status(path)?;
    if files.iter().any(|file| !file.untracked) {
        let mut stats = line_stats(path, branch.unborn)?;
        for file in &mut files {
            file.stats = stats.remove(&file.path);
        }
    }
    let previous = file
        .and_then(|file| files.iter().find(|row| row.path == file))
        .and_then(|row| row.previous.as_deref());
    let (staged, staged_truncated) = read_diff(path, true, file, previous)?;
    let (unstaged, unstaged_truncated) = read_diff(path, false, file, previous)?;
    Ok(Changes {
        operation: pending_operation(&discover_path(path, "--git-dir")?)?,
        files,
        branch,
        staged,
        unstaged,
        staged_truncated,
        unstaged_truncated,
    })
}

fn read_diff(
    path: &Path,
    staged: bool,
    file: Option<&Path>,
    previous: Option<&Path>,
) -> io::Result<(String, bool)> {
    const LIMIT: u64 = 128 * 1024;
    let mut args = [
        "--no-pager",
        "--literal-pathspecs",
        "-c",
        "core.quotePath=false",
        "diff",
        "--find-renames",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
    ]
    .map(OsStr::new)
    .to_vec();
    if staged {
        args.push(OsStr::new("--cached"));
    }
    args.push(OsStr::new("--"));
    args.extend(file.map(Path::as_os_str));
    args.extend(previous.map(Path::as_os_str));
    let mut child = command(path, &args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut output = Vec::new();
    let read = child
        .stdout
        .take()
        .expect("piped stdout")
        .take(LIMIT + 1)
        .read_to_end(&mut output);
    let truncated = output.len() as u64 > LIMIT;
    if truncated || read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    read?;
    if truncated {
        output.truncate(LIMIT as usize);
    } else if !status.success() {
        return Err(io::Error::other(crate::i18n::UiError::with_arg("gitQueryFailed", "detail", status.to_string())));
    }
    Ok((String::from_utf8_lossy(&output).into_owned(), truncated))
}

impl Repository {
    pub(crate) fn discover(path: &Path) -> io::Result<Self> {
        Ok(Self {
            root: discover_path(path, "--show-toplevel")?,
            common_dir: discover_path(path, "--git-common-dir")?,
            git_dir: discover_path(path, "--absolute-git-dir")?,
        })
    }

    pub(crate) fn checkouts(&self) -> io::Result<Vec<Checkout>> {
        parse_checkouts(&run(
            &self.root,
            &["worktree", "list", "--porcelain", "-z"],
        )?)
    }

    pub(crate) fn verify_clean_for_archive(&self) -> io::Result<()> {
        if pending_operation(&self.git_dir)?.is_some() {
            return Err(crate::i18n::io_message(io::ErrorKind::Other, "gitOperationPending"));
        }
        if !run(
            &self.root,
            &[
                "--no-optional-locks",
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--ignored=matching",
                "--ignore-submodules=none",
            ],
        )?
        .is_empty()
        {
            return Err(crate::i18n::io_message(io::ErrorKind::Other, "gitCheckoutDirty"));
        }
        Ok(())
    }

    pub(crate) fn remove_checkout(&self, path: &Path) -> io::Result<()> {
        let path = git_argument_path(path);
        run(
            &self.root,
            &[
                OsStr::new("worktree"),
                OsStr::new("remove"),
                OsStr::new("--"),
                path.as_os_str(),
            ],
        )?;
        Ok(())
    }

    pub(crate) fn resolve_creation(&self, branch: &str, base: Option<&str>) -> io::Result<String> {
        if branch.starts_with('-') || branch.starts_with("refs/") {
            return Err(crate::i18n::io_message(io::ErrorKind::Other, "invalidGitBranch"));
        }
        let reference = format!("refs/heads/{branch}");
        run(&self.root, &["check-ref-format", &reference])?;
        let oid = run(
            &self.root,
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{}^{{commit}}", base.unwrap_or(&reference)),
            ],
        )?;
        let oid = std::str::from_utf8(&oid)
            .map_err(|_| invalid_output())?
            .trim();
        if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(invalid_output());
        }
        Ok(oid.to_owned())
    }

    pub(crate) fn verify_merged_branch(
        &self,
        branch: &str,
        expected: &str,
        base: &str,
    ) -> io::Result<()> {
        if self.resolve_creation(branch, None)? != expected {
            return Err(crate::i18n::io_message(io::ErrorKind::Other, "gitArchivedBranchChanged"));
        }
        let base = self.resolve_creation(branch, Some(base))?;
        if self
            .checkouts()?
            .iter()
            .any(|row| row.branch.as_deref() == Some(&format!("refs/heads/{branch}")))
        {
            return Err(crate::i18n::io_message(io::ErrorKind::Other, "gitBranchInUse"));
        }
        run(
            &self.root,
            &["merge-base", "--is-ancestor", expected, &base],
        )
        .map_err(|_| crate::i18n::io_message(io::ErrorKind::Other, "gitArchivedCommitNotMerged"))?;
        Ok(())
    }

    pub(crate) fn delete_archived_branch(
        &self,
        id: uuid::Uuid,
        branch: &str,
        expected: &str,
        base: &str,
    ) -> io::Result<()> {
        self.verify_merged_branch(branch, expected, base)?;
        let anchor = format!("refs/angelos/archived/{id}");
        if self.resolve_creation(branch, Some(&anchor)).as_deref().ok() != Some(expected) {
            let absent = "0".repeat(expected.len());
            run(
                &self.root,
                &["update-ref", "--no-deref", &anchor, expected, &absent],
            )?;
        }
        run(&self.root, &["branch", "--delete", "--", branch])?;
        Ok(())
    }

    pub(crate) fn archived_commit(&self, id: uuid::Uuid, branch: &str) -> io::Result<String> {
        self.resolve_creation(branch, Some(&format!("refs/angelos/archived/{id}")))
    }

    pub(crate) fn add_checkout(
        &self,
        path: &Path,
        branch: &str,
        new_branch_base: Option<&str>,
        reason: &str,
    ) -> io::Result<()> {
        let path = git_argument_path(path);
        let mut args = vec![
            OsStr::new("worktree"),
            OsStr::new("add"),
            OsStr::new("--lock"),
            OsStr::new("--reason"),
            OsStr::new(reason),
        ];
        if new_branch_base.is_some() {
            args.extend(["--no-track", "-b", branch].map(OsStr::new));
        }
        args.extend([
            OsStr::new("--"),
            path.as_os_str(),
            OsStr::new(new_branch_base.unwrap_or(branch)),
        ]);
        run(&self.root, &args)?;
        Ok(())
    }

    pub(crate) fn unlock_checkout(&self, path: &Path) -> io::Result<()> {
        let path = git_argument_path(path);
        run(
            &self.root,
            &[
                OsStr::new("worktree"),
                OsStr::new("unlock"),
                OsStr::new("--"),
                path.as_os_str(),
            ],
        )?;
        Ok(())
    }
}

// Git for Windows still spawns helpers with a MAX_PATH-limited working directory.
pub(crate) fn validate_checkout_root(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    if git_argument_path(path)
        .join(".git")
        .to_string_lossy()
        .encode_utf16()
        .count()
        >= 260
    {
        return Err(crate::i18n::io_message(io::ErrorKind::InvalidInput, "gitCheckoutPathTooLong"));
    }
    #[cfg(not(windows))]
    let _ = path;
    Ok(())
}

fn git_argument_path(path: &Path) -> std::borrow::Cow<'_, Path> {
    #[cfg(windows)]
    if let Some(path) = path.to_str() {
        if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
            return std::borrow::Cow::Owned(PathBuf::from(format!(r"\\{unc}")));
        }
        if let Some(drive) = path.strip_prefix(r"\\?\")
            && drive.as_bytes().get(1) == Some(&b':')
        {
            return std::borrow::Cow::Owned(PathBuf::from(drive));
        }
    }
    std::borrow::Cow::Borrowed(path)
}

fn discover_path(cwd: &Path, flag: &str) -> io::Result<PathBuf> {
    let output = run(cwd, &["rev-parse", "--path-format=absolute", flag])?;
    let path = output.strip_suffix(b"\n").ok_or_else(invalid_output)?;
    native_path(path)?.canonicalize()
}

fn native_path(bytes: &[u8]) -> io::Result<PathBuf> {
    if bytes.is_empty() {
        return Err(invalid_output());
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(PathBuf::from(std::ffi::OsStr::from_bytes(bytes)))
    }
    #[cfg(not(unix))]
    {
        Ok(PathBuf::from(
            std::str::from_utf8(bytes).map_err(|_| invalid_output())?,
        ))
    }
}

fn invalid_output() -> io::Error {
    crate::i18n::io_message(io::ErrorKind::InvalidData, "invalidGitOutput")
}

fn parse_checkouts(output: &[u8]) -> io::Result<Vec<Checkout>> {
    if !output.ends_with(b"\0\0") {
        return Err(invalid_output());
    }
    let mut checkouts = Vec::new();
    let mut current: Option<Checkout> = None;
    for field in output.split(|byte| *byte == 0) {
        if field.is_empty() {
            checkouts.extend(current.take());
            continue;
        }
        let (key, value) = field
            .iter()
            .position(|byte| *byte == b' ')
            .map_or((field, &[][..]), |offset| {
                (&field[..offset], &field[offset + 1..])
            });
        if key == b"worktree" {
            if current.is_some() {
                return Err(invalid_output());
            }
            current = Some(Checkout {
                managed: false,
                imported: false,
                name: None,
                path: native_path(value)?,
                head: None,
                branch: None,
                bare: false,
                locked: false,
                lock_reason: None,
                prunable: false,
            });
            continue;
        }
        let checkout = current.as_mut().ok_or_else(invalid_output)?;
        match key {
            b"HEAD" => checkout.head = Some(String::from_utf8_lossy(value).into_owned()),
            b"branch" => checkout.branch = Some(String::from_utf8_lossy(value).into_owned()),
            b"bare" => checkout.bare = true,
            b"locked" => {
                checkout.locked = true;
                checkout.lock_reason =
                    (!value.is_empty()).then(|| String::from_utf8_lossy(value).into_owned());
            }
            b"prunable" => checkout.prunable = true,
            _ => {}
        }
    }
    if current.is_some() || checkouts.is_empty() {
        return Err(invalid_output());
    }
    Ok(checkouts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_checkout_recovery_revalidates_branch_destination_and_activity() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let repo = fixture.path().join("repositório");
        let data = fixture.path().join("data");
        std::fs::create_dir(&repo)?;
        run(&repo, &["init", "-q"])?;
        run(&repo, &["config", "user.name", "Fixture"])?;
        run(&repo, &["config", "user.email", "test@example.invalid"])?;
        run(&repo, &["config", "commit.gpgSign", "false"])?;
        run(&repo, &["commit", "--allow-empty", "-qm", "base"])?;
        let project = crate::projects::register_in(&data, &repo)?;
        let rows = project.create_checkout_in(&data, "recover", Some("HEAD"), Some("Teste"))?;
        let path = &rows[1].path;
        let original = project.archive_preview(&data, path)?;
        let moved = fixture.path().join("moved");
        std::fs::rename(path, &moved)?;
        let pending = &project.recovery_list(&data)?[0];
        assert!(project.restore_checkout(&data, pending).is_err());
        assert!(!path.exists());
        std::fs::rename(&moved, path)?;
        let link = Repository::discover(path)?;
        let marker = link.git_dir.join("MERGE_HEAD");
        std::fs::write(&marker, original.head.as_ref().unwrap())?;
        assert_eq!(changes(path, None)?.operation, Some("Merge"));
        assert_eq!(changes(&repo, None)?.operation, None);
        assert!(project.archive_checkout(&data, &original).is_err());
        std::fs::remove_file(marker)?;
        Repository::discover(&repo)?.remove_checkout(path)?;
        let missing = &project.recovery_list(&data)?[0];
        assert_eq!(missing.id, original.id);
        std::fs::create_dir(path)?;
        assert!(project.restore_checkout(&data, missing).is_err());
        std::fs::remove_dir(path)?;
        run(&repo, &["commit", "--allow-empty", "-qm", "next"])?;
        run(&repo, &["branch", "-f", "recover", "HEAD"])?;
        assert!(project.restore_checkout(&data, missing).is_err());
        let refreshed = &project.recovery_list(&data)?[0];
        assert_ne!(refreshed.head, missing.head);
        let session = project.session_guard(&data)?;
        assert!(project.restore_checkout(&data, refreshed).is_err());
        drop(session);
        project.restore_checkout(&data, refreshed)?;
        assert_eq!(project.archive_preview(&data, path)?.id, original.id);
        assert!(project.recovery_list(&data)?.is_empty());
        assert!(project.restore_checkout(&data, refreshed).is_err());
        Ok(())
    }

    #[test]
    fn archived_branch_requires_merge_and_can_be_restored_after_removal() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let repo = fixture.path().join("repository");
        let data = fixture.path().join("data");
        std::fs::create_dir(&repo)?;
        run(&repo, &["init", "-q"])?;
        run(&repo, &["config", "user.name", "Fixture"])?;
        run(&repo, &["config", "user.email", "test@example.invalid"])?;
        run(&repo, &["config", "commit.gpgSign", "false"])?;
        run(&repo, &["commit", "--allow-empty", "-qm", "base"])?;
        let project = crate::projects::register_in(&data, &repo)?;
        let rows = project.create_checkout_in(&data, "feature", Some("HEAD"), None)?;
        let path = &rows[1].path;
        run(path, &["commit", "--allow-empty", "-qm", "feature"])?;
        let archive = project.archive_preview(&data, path)?;
        project.archive_checkout(&data, &archive)?;
        assert!(
            project
                .remove_archived_branch(&data, archive.id, false)
                .is_err()
        );
        assert!(
            project
                .remove_archived_branch(&data, archive.id, true)
                .is_err()
        );
        run(&repo, &["merge", "--ff-only", "feature"])?;
        project.remove_archived_branch(&data, archive.id, false)?;
        run(&repo, &["rev-parse", "--verify", "refs/heads/feature"])?;
        project.remove_archived_branch(&data, archive.id, true)?;
        assert!(run(&repo, &["rev-parse", "--verify", "refs/heads/feature"]).is_err());
        project.restore_checkout(&data, &project.recovery_list(&data)?[0])?;
        assert_eq!(project.resolve_checkout(path)?, archive.path);
        assert_eq!(
            run(path, &["rev-parse", "HEAD"])?,
            run(&repo, &["rev-parse", "HEAD"])?
        );
        Ok(())
    }

    fn fixture_project(root: &Path) -> io::Result<crate::projects::Project> {
        let repo = root.join("repository");
        std::fs::create_dir(&repo)?;
        run(&repo, &["init", "-q"])?;
        run(
            &repo,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "--allow-empty",
                "-qm",
                "first",
            ],
        )?;
        crate::projects::register_in(&root.join("data"), &repo)
    }

    #[test]
    fn project_chat_checkouts_are_private_and_reused_on_retry() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let data = fixture.path().join("data");
        let project = fixture_project(fixture.path())?;
        let chat = uuid::Uuid::new_v4();
        let first = project.ensure_chat_checkout(&data, chat)?;
        let second = project.ensure_chat_checkout(&data, uuid::Uuid::new_v4())?;
        let retried = project.ensure_chat_checkout(&data, chat)?;
        assert_eq!(first.id, chat);
        assert_eq!(retried.path, first.path);
        assert_eq!(retried.name, first.name);
        assert_ne!(first.path, second.path);
        assert_ne!(first.branch, second.branch);
        assert!(first.path.starts_with(data.canonicalize()?));
        let name = first.name.as_deref().unwrap();
        assert_eq!(first.path.file_name().and_then(|file| file.to_str()), Some(name));
        assert_eq!(name.split('-').count(), 2);
        assert_eq!(first.branch, format!("refs/heads/angelos/{name}"));
        assert_eq!(first.path.parent().unwrap().file_name(), project.primary_checkout.file_name());
        assert_eq!(project.managed_checkout_at(&data, &first.path)?.unwrap().id, chat);
        std::fs::write(first.path.join("draft.txt"), "private edit")?;
        assert!(!second.path.join("draft.txt").exists());
        assert!(!project.primary_checkout.join("draft.txt").exists());
        Ok(())
    }

    #[test]
    fn concurrent_chat_creation_and_same_named_projects_keep_separate_paths() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let data = fixture.path().join("data");
        let other = fixture.path().join("other");
        std::fs::create_dir(&other)?;
        let project = fixture_project(fixture.path())?;
        let other = fixture_project(&other)?;
        let chat = uuid::Uuid::new_v4();
        let (first, retried, concurrent) = std::thread::scope(|scope| {
            let first = scope.spawn(|| project.ensure_chat_checkout(&data, chat));
            let retried = scope.spawn(|| project.ensure_chat_checkout(&data, chat));
            let concurrent = scope.spawn(|| other.ensure_chat_checkout(&data, uuid::Uuid::new_v4()));
            (first.join().unwrap(), retried.join().unwrap(), concurrent.join().unwrap())
        });
        let first = first?;
        assert_eq!(first.path, retried?.path);
        let concurrent = concurrent?;
        let roots = [first.path.parent().unwrap().file_name().unwrap(), concurrent.path.parent().unwrap().file_name().unwrap()];
        assert!(roots.contains(&std::ffi::OsStr::new("repository")));
        assert!(roots.contains(&std::ffi::OsStr::new("repository-2")));
        Ok(())
    }

    #[test]
    fn shared_chat_worktree_exposes_the_same_edits_and_blocks_archive() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let data = fixture.path().join("data");
        let project = fixture_project(fixture.path())?;
        let owner = uuid::Uuid::new_v4();
        let shared = project.ensure_chat_checkout(&data, owner)?;
        let preview = project.archive_preview(&data, &shared.path)?;
        let mut session = crate::project_sessions::ProjectSession::default();
        let first = session.new_chat("first".into(), Some(shared.id));
        let second = session.new_chat("second".into(), Some(shared.id));
        let path_for = |chat| {
            project.managed_checkout(&data, session.chats[&chat].worktree.unwrap())
                .and_then(|checkout| project.resolve_checkout(&checkout.path))
        };
        let writer = project.session_guard(&data)?;
        let reader = project.session_guard(&data)?;
        let writer_path = path_for(first)?;
        let reader_path = path_for(second)?;
        assert_eq!(writer_path, reader_path);
        assert!(project.archive_checkout(&data, &preview).is_err());

        std::fs::write(writer_path.join("shared.txt"), "visible to both chats")?;
        assert_eq!(std::fs::read_to_string(reader_path.join("shared.txt"))?, "visible to both chats");
        assert!(!project.primary_checkout.join("shared.txt").exists());
        drop((writer, reader));
        assert!(project.archive_checkout(&data, &preview).is_err());

        std::fs::remove_file(writer_path.join("shared.txt"))?;
        project.archive_checkout(&data, &preview)?;
        assert_eq!(
            project.managed_checkout(&data, shared.id)?.phase,
            crate::projects::CheckoutPhase::Archived
        );
        Ok(())
    }

    #[test]
    fn reviewed_stage_rejects_a_new_file_and_detects_binary_content() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let data = fixture.path().join("data");
        let project = fixture_project(fixture.path())?;
        let repo = &project.primary_checkout;
        std::fs::write(repo.join("document.txt"), "line\nsecond\n")?;
        let reviewed = changes(repo, None)?;
        std::fs::write(repo.join("image.bin"), b"a\0b")?;
        assert!(
            project
                .apply_reviewed_change(&data, repo, None, &reviewed, ChangeAction::StageAll)
                .is_err()
        );
        let updated = changes(repo, None)?;
        assert!(updated.files.iter().all(|file| !file.staged));
        project.apply_reviewed_change(&data, repo, None, &updated, ChangeAction::StageAll)?;
        let staged = changes(repo, None)?;
        assert_eq!(staged.files[0].stats, Some(LineStats::Text(2, 0)));
        assert_eq!(staged.files[1].stats, Some(LineStats::Binary));
        Ok(())
    }

    #[test]
    fn discovery_reports_live_branch_without_exposing_local_paths() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let root = fixture.path();
        let project = fixture_project(root)?;
        let rows = project.create_checkout_in(
            &root.join("data"),
            "feature/context",
            Some("HEAD"),
            None,
        )?;
        let link = Repository::discover(&rows[1].path)?;
        let session = uuid::Uuid::new_v4();
        let endpoint = serde_json::json!({
            "address": "ws://127.0.0.1:1", "token_file": root.join("private"),
            "workspace_session":session, "checkout":{"root":link.root,"git_dir":link.git_dir}
        });
        std::fs::write(root.join(format!("angelos-live-{session}.json")), endpoint.to_string())?;
        std::fs::write(root.join("active-thread"), "open")?;
        let dest = crate::live::Destination::capture(root, Some(session))?;
        let context = dest.context()?;
        assert_eq!(context["branch"], "feature/context");
        assert_eq!(context["repository"], "repository");
        assert_eq!(context["workspace_session"], session.to_string());
        assert_eq!(context["thread_id"], "open");
        assert!(!context.to_string().contains("private"));
        dest.check_thread(Some("open"))?;
        assert!(dest.check_thread(Some("old")).is_err());
        Ok(())
    }

    #[test]
    fn archive_rejects_late_lock_ignored_content_detached_head_and_conflicts() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let data = fixture.path().join("data");
        let project = fixture_project(fixture.path())?;
        let repo = &project.primary_checkout;
        let rows = project.create_checkout_in(&data, "topic", Some("HEAD"), None)?;
        let path = &rows[1].path;
        let approval = project.archive_preview(&data, path)?;
        run(repo, &["worktree", "lock", path.to_str().unwrap()])?;
        assert!(project.archive_checkout(&data, &approval).is_err());
        Repository::discover(repo)?.unlock_checkout(path)?;
        std::fs::write(project.common_dir.join("info/exclude"), "cache.tmp\n")?;
        std::fs::write(path.join("cache.tmp"), "preserve")?;
        assert!(project.archive_checkout(&data, &approval).is_err());
        assert_eq!(std::fs::read_to_string(path.join("cache.tmp"))?, "preserve");
        std::fs::remove_file(path.join("cache.tmp"))?;
        run(path, &["checkout", "-q", "--detach"])?;
        assert!(changes(path, None)?.branch.detached);
        assert!(project.archive_checkout(&data, &approval).is_err());
        run(path, &["checkout", "-q", "topic"])?;
        for (checkout, text) in [(repo, "base"), (path, "other")] {
            std::fs::write(checkout.join("conflict.txt"), text)?;
            run(checkout, &["add", "--", "conflict.txt"])?;
            run(
                checkout,
                &[
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "commit.gpgSign=false",
                    "commit",
                    "-qm",
                    "change",
                ],
            )?;
        }
        let head = run(repo, &["rev-parse", "HEAD"])?;
        let head = std::str::from_utf8(&head).unwrap().trim();
        assert!(
            run(
                path,
                &[
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=test@example.invalid",
                    "merge",
                    head
                ]
            )
            .is_err()
        );
        let snapshot = changes(path, None)?;
        assert_eq!(snapshot.operation, Some("Merge"));
        assert!(snapshot.files.iter().any(|file| file.conflicted));
        assert!(project.archive_preview(&data, path).is_err());
        Ok(())
    }

    #[test]
    fn archive_suggestions_are_advisory_and_project_scoped() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let data = fixture.path().join("data");
        let project = fixture_project(fixture.path())?;
        let defaults = crate::projects::ProjectPreferences {
            base: Some("main".into()),
            worktree_root: Some(data.join("custom")),
            branch_prefix: Some("work/".into()),
            hide_external: Some(true),
            ..Default::default()
        };
        let mut custom = project.clone();
        custom.preferences.hide_external = Some(false);
        custom.preferences.base = Some("dev".into());
        let resolved = custom.with_defaults(&defaults);
        assert_eq!(resolved.preferences.base.as_deref(), Some("dev"));
        assert_eq!(resolved.preferences.hide_external, Some(false));
        assert_eq!(resolved.preferences.worktree_root, defaults.worktree_root);
        assert_eq!(resolved.preferences.branch_prefix, defaults.branch_prefix);
        assert_eq!(
            project.clone().with_defaults(&defaults).preferences.base,
            defaults.base
        );
        assert!(project.preferences.base.is_none());
        assert!(!project.scan_enabled(false));
        assert!(project.scan_enabled(true));
        let second = fixture.path().join("other");
        std::fs::create_dir(&second)?;
        run(&second, &["init", "-q"])?;
        let other = crate::projects::register_in(&data, &second)?;
        let prefs = crate::projects::ProjectPreferences {
            scan_workspaces: Some(true),
            default_agent: Some("test-agent".into()),
            ..Default::default()
        };
        crate::projects::update_preferences_in(&data, project.id, project.name.clone(), prefs)?;
        let projects = crate::projects::update_preferences_in(
            &data,
            other.id,
            other.name,
            crate::projects::ProjectPreferences {
                scan_workspaces: Some(false),
                ..Default::default()
            },
        )?;
        let selected = projects.iter().find(|p| p.id == project.id).unwrap();
        assert!(selected.scan_enabled(false));
        assert_eq!(
            selected.preferences.default_agent.as_deref(),
            Some("test-agent")
        );
        let other = projects.iter().find(|p| p.id == other.id).unwrap();
        assert!(!other.scan_enabled(true));
        assert!(other.preferences.default_agent.is_none());
        let rows = selected.create_checkout_in(&data, "review", Some("HEAD"), None)?;
        assert!(rows[1].managed);
        assert_eq!(selected.archive_count(&data)?, 1);
        let guard = selected.session_guard(&data)?;
        assert_eq!(selected.archive_count(&data)?, 0);
        drop(guard);
        std::fs::write(rows[1].path.join("untracked"), "keep")?;
        assert_eq!(selected.archive_count(&data)?, 0);
        assert!(selected.recovery_list(&data)?.is_empty());
        assert!(rows[1].path.join("untracked").exists());
        Ok(())
    }

    #[test]
    fn concurrent_creation_and_archive_have_one_winner() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let data = fixture.path().join("data");
        let project = fixture_project(fixture.path())?;
        let plan = project.preview_creation(&data, "same", Some("HEAD"), None)?;
        let path = plan.workspace.path.clone();
        let race = |operation: &(dyn Fn() -> bool + Sync)| {
            let barrier = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                let run = || {
                    barrier.wait();
                    operation()
                };
                let other = scope.spawn(run);
                assert_ne!(run(), other.join().unwrap());
            });
        };
        race(&|| {
            project
                .create_reviewed_checkout(&data, plan.clone())
                .is_ok()
        });
        assert_eq!(project.checkouts()?.len(), 2);
        let reviewed = project.archive_preview(&data, &path)?;
        race(&|| project.archive_checkout(&data, &reviewed).is_ok());
        assert_eq!(project.checkouts()?.len(), 1);
        assert_eq!(project.recovery_list(&data)?.len(), 1);
        Ok(())
    }

    #[test]
    fn replacement_worktree_with_identical_branch_and_head_is_preserved() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let data = fixture.path().join("data");
        let project = fixture_project(fixture.path())?;
        let rows = project.create_checkout_in(&data, "same", Some("HEAD"), None)?;
        let path = &rows[1].path;
        let reviewed = project.archive_preview(&data, path)?;
        let repo = Repository::discover(&project.primary_checkout)?;
        repo.remove_checkout(path)?;
        repo.add_checkout(path, "same", None, "external")?;
        repo.unlock_checkout(path)?;
        assert!(project.archive_checkout(&data, &reviewed).is_err());
        assert!(path.join(".git").exists());
        assert_eq!(repo.checkouts()?.len(), 2);
        Ok(())
    }

    #[test]
    fn long_unicode_paths_support_stage_and_restore() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let data = fixture.path().join("data");
        let mut project = fixture_project(fixture.path())?;
        let mut destination = fixture.path().join("trabalho do João");
        for _ in 0..12 {
            destination.push("pasta com um nome extenso");
        }
        #[cfg(windows)]
        {
            project.preferences.worktree_root = Some(destination.clone());
            let error = project
                .create_checkout_in(&data, "unicode", Some("HEAD"), None)
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert!(!destination.exists());
            assert_eq!(project.checkouts()?.len(), 1);
        }
        project.preferences.worktree_root = Some(fixture.path().join("trabalho do João"));
        let rows = project.create_checkout_in(&data, "unicode", Some("HEAD"), None)?;
        let path = &rows[1].path;
        let file = destination
            .strip_prefix(fixture.path())
            .unwrap()
            .join("ação.txt");
        assert!(path.join(&file).to_string_lossy().len() > 260);
        std::fs::create_dir_all(path.join(&file).parent().unwrap())?;
        std::fs::write(path.join(&file), "conteúdo")?;
        apply_change(path, ChangeAction::Stage(file.clone()))?;
        assert!(changes(path, None)?.files[0].staged);
        apply_change(path, ChangeAction::Unstage(file.clone()))?;
        std::fs::remove_file(path.join(file))?;
        let reviewed = project.archive_preview(&data, path)?;
        project.archive_checkout(&data, &reviewed)?;
        project.restore_checkout(&data, &project.recovery_list(&data)?[0])?;
        assert_eq!(project.resolve_checkout(path)?, reviewed.path);
        Ok(())
    }

    #[test]
    fn batch_archive_revalidates_each_workspace_after_review() -> io::Result<()> {
        use crate::projects::ArchiveStatus;
        let fixture = tempfile::tempdir()?;
        let root = fixture.path();
        let repo = root.join("repository");
        let data = root.join("data");
        std::fs::create_dir(&repo)?;
        run(&repo, &["init", "-q"])?;
        run(
            &repo,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "--allow-empty",
                "-qm",
                "first",
            ],
        )?;
        let project = crate::projects::register_in(&data, &repo)?;
        project.create_checkout_in(&data, "keep", Some("HEAD"), Some("keep"))?;
        project.create_checkout_in(&data, "archive", Some("HEAD"), Some("archive"))?;
        let mut rows = project.archive_candidates(&data)?;
        assert_eq!(
            rows.iter()
                .filter(|row| matches!(row.status, ArchiveStatus::Ready(_)))
                .count(),
            2
        );
        let keep = rows
            .iter()
            .find(|row| row.title == "keep")
            .unwrap()
            .path
            .clone();
        std::fs::write(keep.join("late.txt"), "keep")?;
        project.archive_batch(&data, &mut rows);
        let archived = rows.iter().find(|row| row.title == "archive").unwrap();
        match &archived.status {
            ArchiveStatus::Archived => {}
            ArchiveStatus::Blocked(reason) => panic!("Clean workspace could not be archived: {reason}"),
            ArchiveStatus::Ready(_) => panic!("Clean workspace was not processed"),
        }
        assert!(
            rows.iter()
                .any(|row| row.title == "keep" && matches!(row.status, ArchiveStatus::Blocked(_)))
        );
        assert_eq!(std::fs::read_to_string(keep.join("late.txt"))?, "keep");
        assert_eq!(project.recovery_list(&data)?.len(), 1);
        Ok(())
    }

    #[test]
    fn published_clone_survives_a_catalog_failure_and_registers_once() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let source = fixture_project(fixture.path())?;
        let data = fixture.path().join("catalog");
        std::fs::create_dir_all(data.join("projects.json"))?;
        let error = crate::projects::clone_project_in(
            &data,
            source.primary_checkout.to_str().unwrap(),
            fixture.path(),
            "published",
            &AtomicBool::new(false),
        )
        .unwrap_err();
        assert!(error.to_string().contains("Adicionar projeto"), "{error}");
        let path = fixture.path().join("published");
        assert_eq!(
            run(&path, &["rev-parse", "HEAD"])?,
            run(&source.primary_checkout, &["rev-parse", "HEAD"])?
        );
        std::fs::remove_dir(data.join("projects.json"))?;
        let recovered = crate::projects::register_in(&data, &path)?;
        assert_eq!(recovered.id, crate::projects::register_in(&data, &path)?.id);
        Ok(())
    }

    #[test]
    fn cancelling_an_active_clone_leaves_the_destination_free() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let destination = fixture.path().join("destination");
        let server = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        server.set_nonblocking(true)?;
        let url = format!("git://{}/repo", server.local_addr()?);
        let cancelled = AtomicBool::new(false);
        let (connected, result) = std::thread::scope(|scope| {
            let clone = scope.spawn(|| clone_repository(&url, &destination, &cancelled));
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let connection = loop {
                match server.accept() {
                    Ok((stream, _)) => break Some(stream),
                    Err(error)
                        if error.kind() == io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break None,
                }
            };
            cancelled.store(true, Ordering::Release);
            (connection.is_some(), clone.join().unwrap())
        });
        assert!(connected);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert!(!destination.exists());
        assert_eq!(std::fs::read_dir(fixture.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn publishing_a_clone_preserves_an_existing_empty_destination() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let source = fixture.path().join("source");
        let destination = fixture.path().join("destination");
        std::fs::create_dir(&source)?;
        std::fs::create_dir(&destination)?;
        std::fs::write(source.join("marker"), "source")?;
        assert!(crate::platform::publish_directory(&source, &destination).is_err());
        assert!(source.join("marker").exists());
        assert_eq!(std::fs::read_dir(destination)?.count(), 0);
        Ok(())
    }

    #[test]
    fn worktree_creation_rejects_a_base_that_moved_after_review() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path();
        let data = path.join("data");
        run(path, &["init", "-q"])?;
        let commit = |message| {
            run(
                path,
                &[
                    "-c",
                    "user.name=Angelos",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "commit.gpgSign=false",
                    "commit",
                    "--allow-empty",
                    "-qm",
                    message,
                ],
            )
        };
        commit("first")?;
        let project = crate::projects::register_in(&data, path)?;
        let review = project.preview_creation(&data, "feature", Some("HEAD"), None)?;
        let destination = review.workspace.path.clone();
        assert!(!destination.exists());
        commit("second")?;
        assert!(project.create_reviewed_checkout(&data, review).is_err());
        assert!(!destination.exists());
        assert_eq!(project.checkouts()?.len(), 1);
        Ok(())
    }

    #[test]
    fn shows_renamed_paths_and_unstages_both_sides() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path();
        run(path, &["init", "-q"])?;
        std::fs::write(path.join("antes.txt"), "content\n")?;
        run(path, &["add", "--", "antes.txt"])?;
        run(
            path,
            &[
                "-c",
                "user.name=Angelos",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "-qm",
                "initial",
            ],
        )?;
        run(path, &["mv", "--", "antes.txt", "depois.txt"])?;
        let diff = changes(path, Some(Path::new("depois.txt")))?;
        assert_eq!(
            diff.files[0].previous.as_deref(),
            Some(Path::new("antes.txt"))
        );
        assert!(diff.staged.contains("rename from antes.txt"));
        assert_eq!(diff.files[0].stats, Some(LineStats::Text(0, 0)));
        apply_change(path, ChangeAction::Unstage("depois.txt".into()))?;
        assert!(changed_files(path)?.iter().all(|file| !file.staged));
        assert!(path.join("depois.txt").is_file());
        assert!(!path.join("antes.txt").exists());
        Ok(())
    }

    #[test]
    fn classifies_unmerged_status_rows() -> io::Result<()> {
        let rows =
            parse_changed_files(b"UU both.txt\0AA added.txt\0DD deleted.txt\0M  staged.txt\0")?;
        assert!(rows[..3].iter().all(|row| row.conflicted && !row.staged));
        assert!(rows[3].staged && !rows[3].conflicted);
        Ok(())
    }

    #[test]
    fn stage_all_includes_untracked_files_in_the_selected_checkout() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path();
        run(path, &["init", "-q"])?;
        std::fs::write(path.join("ação.txt"), "test\n")?;
        apply_change(path, ChangeAction::StageAll)?;
        let preview = changes(path, None)?;
        assert_eq!(preview.files.len(), 1);
        assert!(preview.files[0].staged);
        assert_eq!(preview.files[0].stats, Some(LineStats::Text(1, 0)));
        assert!(!preview.files[0].untracked);
        Ok(())
    }

    #[test]
    fn rejects_a_truncated_catalog() {
        assert!(parse_checkouts(b"worktree /tmp/example\0HEAD abc\0").is_err());
    }

    #[test]
    fn replacing_a_repository_at_the_same_path_invalidates_its_registration() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let checkout = fixture.path().join("checkout");
        let data = fixture.path().join("data");
        std::fs::create_dir(&checkout)?;
        run(&checkout, &["init", "-q"])?;
        run(
            &checkout,
            &[
                "-c",
                "user.name=Angelos",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "--allow-empty",
                "-qm",
                "initial",
            ],
        )?;
        let project = crate::projects::register_in(&data, &checkout)?;
        project.create_checkout_in(&data, "feature", Some("HEAD"), None)?;
        std::fs::rename(&checkout, fixture.path().join("moved"))?;
        std::fs::create_dir(&checkout)?;
        run(&checkout, &["init", "-q"])?;
        assert!(project.checkouts().is_err());
        assert!(crate::projects::register_in(&data, &checkout).is_err());
        Ok(())
    }

    #[test]
    fn linked_worktree_and_subdirectory_share_repository_identity() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let root = fixture.path().join("projeto");
        let linked = fixture.path().join("checkout ação");
        std::fs::create_dir(&root)?;
        run(&root, &["init", "-q"])?;
        run(
            &root,
            &[
                "-c",
                "user.name=Angelos",
                "-c",
                "user.email=tests@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "--allow-empty",
                "-qm",
                "initial",
            ],
        )?;
        run(
            &root,
            &[
                "worktree",
                "add",
                "-qb",
                "feature",
                linked.to_str().unwrap(),
            ],
        )?;
        let subdir = linked.join("src");
        std::fs::create_dir(&subdir)?;
        let repo = Repository::discover(&root)?;
        let linked_repo = Repository::discover(&subdir)?;
        assert_eq!(linked_repo.root, linked.canonicalize()?);
        assert_eq!(linked_repo.common_dir, repo.common_dir);
        let checkouts = repo.checkouts()?;
        assert_eq!(checkouts.len(), 2);
        assert_eq!(checkouts[1].path.canonicalize()?, linked_repo.root);
        let data = fixture.path().join("data");
        let first = crate::projects::register_in(&data, &subdir)?;
        let second = crate::projects::register_in(&data, &root)?;
        assert_eq!(first.id, second.id);
        assert_eq!(first.primary_checkout, root.canonicalize()?);
        assert!(crate::projects::hide_in(&data, first.id)?.is_empty());
        assert_eq!(repo.checkouts()?.len(), 2);
        let restored = crate::projects::register_in(&data, &root)?;
        assert_eq!(restored.id, first.id);
        let original_head = run(&root, &["symbolic-ref", "HEAD"])?;
        let created = first.create_checkout_in(&data, "work/new", Some("HEAD"), Some("Revisão"))?;
        let managed = created
            .iter()
            .find(|row| row.branch.as_deref() == Some("refs/heads/work/new"))
            .unwrap();
        assert_eq!(managed.name.as_deref(), Some("Revisão"));
        assert_eq!(
            first.resolve_checkout(&managed.path)?,
            managed.path.canonicalize()?
        );
        assert!(
            first
                .create_checkout_in(&data, "work/new", Some("HEAD"), None)
                .is_err()
        );
        assert!(
            first
                .create_checkout_in(&data, "work/new", None, None)
                .is_err()
        );
        assert!(
            first
                .create_checkout_in(&data, "feature/bad", Some("--help"), None)
                .is_err()
        );
        assert_eq!(first.checkouts()?.len(), 3);
        assert_eq!(run(&root, &["symbolic-ref", "HEAD"])?, original_head);
        std::fs::write(managed.path.join("ação.txt"), "staged line\n")?;
        run(&managed.path, &["add", "--", "ação.txt"])?;
        std::fs::write(
            managed.path.join("ação.txt"),
            "staged line\nunstaged line\n",
        )?;
        std::fs::write(managed.path.join("untracked.txt"), "untracked line\n")?;
        let preview = changes(&managed.path, None)?;
        assert_eq!(preview.branch.name, "work/new");
        assert!(
            preview
                .files
                .iter()
                .any(|file| file.path == Path::new("untracked.txt")
                    && !file.staged
                    && file.unstaged)
        );
        assert!(
            preview
                .files
                .iter()
                .any(|file| file.path == Path::new("ação.txt") && file.staged && file.unstaged)
        );
        assert!(preview.staged.contains("+staged line"));
        assert!(!preview.staged.contains("unstaged line"));
        assert!(preview.unstaged.contains("+unstaged line"));
        apply_change(&managed.path, ChangeAction::Unstage("ação.txt".into()))?;
        assert!(
            !changes(&managed.path, None)?
                .files
                .iter()
                .any(|file| file.staged)
        );
        assert!(std::fs::read_to_string(managed.path.join("ação.txt"))?.contains("unstaged line"));
        std::fs::write(managed.path.join("literal[1].txt"), "selected\n")?;
        std::fs::write(managed.path.join("literal1.txt"), "unselected\n")?;
        apply_change(&managed.path, ChangeAction::Stage("literal[1].txt".into()))?;
        let filtered = changes(&managed.path, Some(Path::new("literal[1].txt")))?;
        assert!(filtered.staged.contains("+selected"));
        assert!(!filtered.staged.contains("+unselected"));
        let preview = changes(&managed.path, None)?;
        assert!(
            preview
                .files
                .iter()
                .any(|file| file.path == Path::new("literal[1].txt") && file.staged)
        );
        assert!(
            preview
                .files
                .iter()
                .any(|file| file.path == Path::new("literal1.txt") && !file.staged)
        );
        let custom_root = fixture.path().join("workspaces personalizados");
        let preferences = crate::projects::ProjectPreferences {
            hide_external: Some(true),
            base: Some("work/new".into()),
            worktree_root: Some(custom_root.clone()),
            branch_prefix: Some("task/".into()),
            ..Default::default()
        };
        let projects = crate::projects::update_preferences_in(
            &data,
            first.id,
            "Renamed project".into(),
            preferences,
        )?;
        let changed = &projects[0];
        assert_eq!(changed.name, "Renamed project");
        assert_eq!(changed.preferences.branch_prefix.as_deref(), Some("task/"));
        let rows = changed.create_checkout_in(
            &data,
            "task/next",
            changed.preferences.base.as_deref(),
            Some("Próxima tarefa"),
        )?;
        let next = rows
            .iter()
            .find(|row| row.branch.as_deref() == Some("refs/heads/task/next"))
            .unwrap();
        assert!(
            next.path
                .canonicalize()?
                .starts_with(custom_root.canonicalize()?)
        );
        assert_eq!(next.head, managed.head);
        assert!(rows.iter().any(|row| row.path == managed.path));
        assert!(
            !rows
                .iter()
                .any(|row| row.path.canonicalize().ok() == linked.canonicalize().ok())
        );
        assert_eq!(changed.checkouts()?.len(), rows.len() + 1);
        let imported = crate::projects::import_checkout_in(&data, changed.id, &subdir)?;
        assert_eq!(imported[0].visible_checkouts(&data)?.len(), rows.len() + 1);
        assert!(imported[0].archive_preview(&data, &linked).is_err());
        let preview = changed.archive_preview(&data, &next.path)?;
        let active = changed.session_guard(&data)?;
        assert!(changed.archive_checkout(&data, &preview).is_err());
        assert!(next.path.try_exists()?);
        drop(active);
        let late_file = next.path.join("late.txt");
        std::fs::write(&late_file, "preserve me")?;
        assert!(changed.archive_checkout(&data, &preview).is_err());
        assert_eq!(std::fs::read_to_string(&late_file)?, "preserve me");
        std::fs::remove_file(&late_file)?;
        changed.archive_checkout(&data, &preview)?;
        assert!(!next.path.try_exists()?);
        let record_path = data
            .join("worktrees")
            .join(changed.id.to_string())
            .join(format!("{}.json", preview.id));
        let mut interrupted = preview.clone();
        interrupted.phase = crate::projects::CheckoutPhase::Archiving;
        crate::accounts::write_atomic(&record_path, &serde_json::to_vec(&interrupted)?)?;
        let recovered = changed.recovery_list(&data)?;
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].id, preview.id);
        assert_eq!(recovered[0].name.as_deref(), Some("Próxima tarefa"));
        assert!(run(&root, &["rev-parse", "--verify", "refs/heads/task/next"]).is_ok());
        changed.restore_checkout(&data, &recovered[0])?;
        assert_eq!(changed.resolve_checkout(&next.path)?, preview.path);
        assert!(
            changed
                .visible_checkouts(&data)?
                .iter()
                .any(|row| row.name.as_deref() == Some("Próxima tarefa"))
        );
        changed.archive_checkout(&data, &preview)?;
        interrupted.phase = crate::projects::CheckoutPhase::Restoring;
        crate::accounts::write_atomic(&record_path, &serde_json::to_vec(&interrupted)?)?;
        repo.add_checkout(
            &preview.path,
            "task/next",
            None,
            &format!("Angelos creation {}", preview.id),
        )?;
        assert!(changed.recovery_list(&data)?.is_empty());
        assert_eq!(
            changed.archive_preview(&data, &next.path)?.phase,
            crate::projects::CheckoutPhase::Ready
        );
        assert!(changed.archive_preview(&data, &linked).is_err());
        let recovery_id = uuid::Uuid::new_v4();
        let legacy_root = custom_root.join(changed.id.to_string());
        std::fs::create_dir_all(&legacy_root)?;
        let recovery_path = legacy_root.canonicalize()?.join(recovery_id.to_string());
        let head = repo.resolve_creation("recover/checkout", Some("HEAD"))?;
        let operation = crate::projects::ManagedCheckout {
            id: recovery_id,
            name: None,
            path: recovery_path.clone(),
            branch: "refs/heads/recover/checkout".into(),
            head: Some(head.clone()),
            phase: crate::projects::CheckoutPhase::Creating,
        };
        let recovery_record = record_path.with_file_name(format!("{recovery_id}.json"));
        crate::accounts::write_atomic(&recovery_record, &serde_json::to_vec(&operation)?)?;
        repo.add_checkout(
            &recovery_path,
            "recover/checkout",
            Some(&head),
            &format!("Angelos creation {recovery_id}"),
        )?;
        changed.recovery_list(&data)?;
        assert_eq!(
            changed.archive_preview(&data, &recovery_path)?.phase,
            crate::projects::CheckoutPhase::Ready,
        );
        run(&root, &["branch", "already-created"])?;
        let rows = changed.create_checkout_in(&data, "already-created", None, None)?;
        assert!(
            rows.iter()
                .any(|row| row.branch.as_deref() == Some("refs/heads/already-created"))
        );
        let remote = fixture.path().join("remote.git");
        run(
            fixture.path(),
            &[
                OsStr::new("clone"),
                OsStr::new("--bare"),
                root.as_os_str(),
                remote.as_os_str(),
            ],
        )?;
        let cancelled = AtomicBool::new(false);
        assert!(apply_change(&managed.path, ChangeAction::Push).is_err());
        run(&root, &["config", "user.name", "Angelos"])?;
        run(&root, &["config", "user.email", "tests@example.invalid"])?;
        run(&root, &["config", "commit.gpgSign", "false"])?;
        run(
            &root,
            &["remote", "add", "fixture", remote.to_str().unwrap()],
        )?;
        run(&managed.path, &["push", "-u", "fixture", "work/new"])?;
        let tracking = branch_status(&managed.path)?;
        assert_eq!(tracking.upstream.as_deref(), Some("fixture/work/new"));
        assert_eq!(tracking.divergence, Some((0, 0)));
        apply_change(
            &managed.path,
            ChangeAction::Commit("test: stage only".into()),
        )?;
        apply_change(&managed.path, ChangeAction::Push)?;
        apply_change(&managed.path, ChangeAction::Fetch)?;
        assert_eq!(
            run(&managed.path, &["rev-parse", "HEAD"])?,
            run(&remote, &["rev-parse", "refs/heads/work/new"])?
        );
        assert!(
            changes(&managed.path, None)?
                .files
                .iter()
                .any(|file| file.path == Path::new("literal1.txt")
                    && !file.staged
                    && file.unstaged)
        );
        let clone = crate::projects::clone_project_in(
            &data,
            remote.to_str().unwrap(),
            fixture.path(),
            "clonado",
            &cancelled,
        )?;
        assert_ne!(clone.id, first.id);
        assert_eq!(
            clone.primary_checkout,
            fixture.path().join("clonado").canonicalize()?
        );
        assert!(
            crate::projects::clone_project_in(
                &data,
                remote.to_str().unwrap(),
                fixture.path(),
                "clonado",
                &cancelled,
            )
            .is_err()
        );
        cancelled.store(true, Ordering::Release);
        assert!(
            crate::projects::clone_project_in(
                &data,
                remote.to_str().unwrap(),
                fixture.path(),
                "cancelado",
                &cancelled,
            )
            .is_err()
        );
        assert!(!fixture.path().join("cancelado").exists());
        assert_eq!(checkouts[1].branch.as_deref(), Some("refs/heads/feature"));
        Ok(())
    }
}

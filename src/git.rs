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
        return Err(crate::i18n::io_message(
            io::ErrorKind::Interrupted,
            "cloneCancelled",
        ));
    }
    if destination.symlink_metadata().is_ok() {
        return Err(crate::i18n::io_message(
            io::ErrorKind::AlreadyExists,
            "cloneDestinationExists",
        ));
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
            return Err(crate::i18n::io_message(
                io::ErrorKind::Interrupted,
                "cloneCancelled",
            ));
        }
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return crate::platform::publish_directory(&checkout, destination);
            }
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "gitCloneFailed",
            ));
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
                return Err(crate::i18n::io_message(
                    io::ErrorKind::Other,
                    "gitCommitMessageRequired",
                ));
            }
            run(path, &["commit", "-m", &message])?;
            return Ok(());
        }
        ChangeAction::Fetch => {
            run(path, &["fetch", "--all", "--no-tags"])
                .map_err(|_| crate::i18n::io_message(io::ErrorKind::Other, "gitFetchFailed"))?;
            return Ok(());
        }
        ChangeAction::Push => return push_current(path),
    };
    if !file
        .components()
        .all(|component| matches!(component, std::path::Component::Normal(_)))
        || file.as_os_str().is_empty()
    {
        return Err(crate::i18n::io_message(
            io::ErrorKind::Other,
            "invalidGitPath",
        ));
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
        .ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Other, "gitPushUpstreamRequired"))?;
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
    .map_err(|_| crate::i18n::io_message(io::ErrorKind::Other, "gitPushFailed"))?;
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
        return Err(io::Error::other(crate::i18n::UiError::with_arg(
            "gitQueryFailed",
            "detail",
            status.to_string(),
        )));
    }
    Ok((String::from_utf8_lossy(&output).into_owned(), truncated))
}

const ARCHIVE_STATUS: &[&str] = &[
    "--no-optional-locks",
    "status",
    "--porcelain=v1",
    "-z",
    "--untracked-files=all",
    "--ignored=matching",
    "--ignore-submodules=none",
];

fn verify_archive_status(output: &[u8]) -> io::Result<()> {
    if output.is_empty() {
        Ok(())
    } else {
        Err(crate::i18n::io_message(
            io::ErrorKind::Other,
            "gitCheckoutDirty",
        ))
    }
}

impl Repository {
    pub(crate) fn discover_for_preview(path: &Path) -> io::Result<Self> {
        let output = run(
            path,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--show-toplevel",
                "--git-common-dir",
                "--absolute-git-dir",
            ],
        )?;
        let mut paths = output
            .strip_suffix(b"\n")
            .ok_or_else(invalid_output)?
            .split(|&byte| byte == b'\n');
        let (Some(root), Some(common_dir), Some(git_dir), None) =
            (paths.next(), paths.next(), paths.next(), paths.next())
        else {
            // A path can itself contain a newline. Read each result separately.
            return Self::discover(path);
        };
        Ok(Self {
            root: native_path(root)?.canonicalize()?,
            common_dir: native_path(common_dir)?.canonicalize()?,
            git_dir: native_path(git_dir)?.canonicalize()?,
        })
    }

    pub(crate) fn inspect_archive_preview(
        path: &Path,
        preflight: impl Fn(&Path) -> bool,
        verify_identity: impl Fn(&Self) -> io::Result<()>,
    ) -> io::Result<()> {
        if std::env::var_os("GIT_TRACE_SETUP").is_none()
            && let Some(git_dir) = Self::linked_git_dir(path)
            && preflight(&git_dir)
        {
            let output = command(path, ARCHIVE_STATUS)
                .env("GIT_TRACE_SETUP", "1")
                .output()?;
            if output.status.success()
                && let Some(repo) = Self::from_status_setup(&output.stderr)
                && repo.git_dir == git_dir
                && verify_identity(&repo).is_ok()
            {
                repo.verify_no_pending_archive_operation()?;
                return verify_archive_status(&output.stdout);
            }
        }

        let repo = Self::discover_for_preview(path)?;
        verify_identity(&repo)?;
        repo.verify_clean_for_archive()
    }

    fn linked_git_dir(path: &Path) -> Option<PathBuf> {
        let gitfile_path = path.join(".git");
        if !gitfile_path.is_file() {
            return None;
        }
        let entry = std::fs::File::open(gitfile_path).ok()?;
        let mut gitfile = Vec::new();
        entry.take(16_385).read_to_end(&mut gitfile).ok()?;
        if gitfile.len() > 16_384 {
            return None;
        }
        let target = gitfile.strip_prefix(b"gitdir: ")?;
        let target = target.strip_suffix(b"\n").unwrap_or(target);
        let target = target.strip_suffix(b"\r").unwrap_or(target);
        path.join(native_path(target).ok()?).canonicalize().ok()
    }

    fn from_status_setup(trace: &[u8]) -> Option<Self> {
        // The trace format is diagnostic. Use it only when the start of stderr
        // matches a complete setup from the Git process that ran status.
        let mut lines = trace.split(|&byte| byte == b'\n');
        let mut field = |label: &[u8]| {
            let line = lines.next()?;
            let (_, data) = line.split_at(line.windows(7).position(|part| part == b"setup: ")? + 7);
            native_path(data.strip_prefix(label)?).ok()
        };
        let git_dir = field(b"git_dir: ")?;
        let common_dir = field(b"git_common_dir: ")?;
        let root = field(b"worktree: ")?;
        let cwd = field(b"cwd: ")?;
        if !root.is_absolute()
            || !cwd.is_absolute()
            || root != cwd
            || field(b"prefix: ")?.as_os_str() != "(null)"
        {
            return None;
        }
        Some(Self {
            root: root.canonicalize().ok()?,
            common_dir: cwd.join(common_dir).canonicalize().ok()?,
            git_dir: cwd.join(git_dir).canonicalize().ok()?,
        })
    }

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
        self.verify_no_pending_archive_operation()?;
        verify_archive_status(&run(&self.root, ARCHIVE_STATUS)?)
    }

    fn verify_no_pending_archive_operation(&self) -> io::Result<()> {
        if pending_operation(&self.git_dir)?.is_some() {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "gitOperationPending",
            ));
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
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "invalidGitBranch",
            ));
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
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "gitArchivedBranchChanged",
            ));
        }
        let base = self.resolve_creation(branch, Some(base))?;
        if self
            .checkouts()?
            .iter()
            .any(|row| row.branch.as_deref() == Some(&format!("refs/heads/{branch}")))
        {
            return Err(crate::i18n::io_message(
                io::ErrorKind::Other,
                "gitBranchInUse",
            ));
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
        return Err(crate::i18n::io_message(
            io::ErrorKind::InvalidInput,
            "gitCheckoutPathTooLong",
        ));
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
mod tests;

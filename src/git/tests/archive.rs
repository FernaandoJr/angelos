use super::*;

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

#[test]
#[ignore = "timing comparison using real Git worktrees"]
fn benchmark_archive_preview() -> io::Result<()> {
    use std::time::Instant;

    let fixture = tempfile::tempdir()?;
    let data = fixture.path().join("data");
    let project = fixture_project(fixture.path())?;
    let mut existing = 0;
    for count in [1, 8, 24] {
        for index in existing..count {
            project.create_checkout_in(&data, &format!("preview-{index}"), Some("HEAD"), None)?;
        }
        existing = count;
        assert_eq!(project.archive_count(&data)?, count);
        for _ in 0..3 {
            let start = Instant::now();
            assert_eq!(project.archive_count(&data)?, count);
            println!("{count} managed worktrees: {:?}", start.elapsed());
        }
    }
    Ok(())
}

#[test]
fn archive_preview_rejects_incomplete_status_setup_traces() {
    for trace in [
        b"warning: unable to open configuration\n".as_slice(),
        b"trace.c:316 setup: git_dir: .git\ntrace.c:317 setup: git_common_dir: .git\n",
    ] {
        assert!(Repository::from_status_setup(trace).is_none());
    }
}

#[test]
fn archive_preview_matches_explicit_discovery_for_clean_and_dirty_worktrees() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let data = fixture.path().join("data");
    let project = fixture_project(fixture.path())?;
    let rows = project.create_checkout_in(&data, "parity", Some("HEAD"), None)?;
    let path = &rows[1].path;
    let expected = Repository::discover(path)?;
    let check = |fast| {
        Repository::inspect_archive_preview(
            path,
            |git_dir| fast && git_dir == expected.git_dir,
            |repo| {
                assert_eq!(repo, &expected);
                Ok(())
            },
        )
    };
    check(true)?;
    check(false)?;
    std::fs::write(path.join("untracked"), "preserve")?;
    let regular = check(false).unwrap_err();
    let fast = check(true).unwrap_err();
    assert_eq!(fast.kind(), regular.kind());
    assert_eq!(fast.to_string(), regular.to_string());
    std::fs::remove_file(path.join("untracked"))?;
    let dependency = fixture.path().join("dependency");
    std::fs::create_dir(&dependency)?;
    let dependency = fixture_project(&dependency)?.primary_checkout;
    let dependency = git_argument_path(&dependency);
    run(
        path,
        &[
            OsStr::new("-c"),
            OsStr::new("protocol.file.allow=always"),
            OsStr::new("submodule"),
            OsStr::new("add"),
            OsStr::new("--"),
            dependency.as_os_str(),
            OsStr::new("dependency"),
        ],
    )?;
    run(
        path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "-qm",
            "Add submodule",
        ],
    )?;
    check(true)?;
    check(false)?;
    std::fs::write(path.join("dependency/new.txt"), "submodule change")?;
    assert_eq!(
        check(true).unwrap_err().to_string(),
        check(false).unwrap_err().to_string()
    );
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
        project
            .managed_checkout(&data, session.chats()[&chat].worktree.unwrap())
            .and_then(|checkout| project.resolve_checkout(&checkout.path))
    };
    let writer = project.session_guard(&data)?;
    let reader = project.session_guard(&data)?;
    let writer_path = path_for(first)?;
    let reader_path = path_for(second)?;
    assert_eq!(writer_path, reader_path);
    assert!(project.archive_checkout(&data, &preview).is_err());

    std::fs::write(writer_path.join("shared.txt"), "visible to both chats")?;
    assert_eq!(
        std::fs::read_to_string(reader_path.join("shared.txt"))?,
        "visible to both chats"
    );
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
    std::fs::write(
        project.common_dir.as_ref().unwrap().join("info/exclude"),
        "cache.tmp\n",
    )?;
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
    let ignored = project.create_checkout_in(&data, "ignored", Some("HEAD"), Some("ignored"))?;
    let ignored = ignored
        .iter()
        .find(|row| row.name.as_deref() == Some("ignored"))
        .unwrap();
    std::fs::write(ignored.path.join(".gitignore"), "local-only\n")?;
    run(&ignored.path, &["add", ".gitignore"])?;
    run(
        &ignored.path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "-qm",
            "Ignore local file",
        ],
    )?;
    std::fs::write(ignored.path.join("local-only"), "preserve")?;
    let external = root.join("external");
    run(
        &repo,
        &[
            OsStr::new("worktree"),
            OsStr::new("add"),
            OsStr::new("--detach"),
            external.as_os_str(),
        ],
    )?;
    let mut rows = project.archive_candidates(&data)?;
    assert_eq!(rows.len(), 5);
    assert!(matches!(rows[0].status, ArchiveStatus::Blocked(_)));
    assert!(
        rows.iter()
            .any(|row| row.title == "ignored" && matches!(row.status, ArchiveStatus::Blocked(_)))
    );
    let external = external.canonicalize()?;
    assert!(rows.iter().any(|row| {
        row.path.canonicalize().is_ok_and(|path| path == external)
            && matches!(row.status, ArchiveStatus::Blocked(_))
    }));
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
    assert!(external.is_dir());
    assert_eq!(
        std::fs::read_to_string(ignored.path.join("local-only"))?,
        "preserve"
    );
    assert_eq!(project.recovery_list(&data)?.len(), 1);
    Ok(())
}

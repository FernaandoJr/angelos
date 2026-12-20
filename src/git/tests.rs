mod archive;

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

#[cfg(unix)]
#[test]
fn preview_discovery_preserves_newlines_in_checkout_paths() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let project = fixture_project(fixture.path())?;
    let linked = fixture.path().join("linked\ncheckout");
    run(
        &project.primary_checkout,
        &[
            OsStr::new("worktree"),
            OsStr::new("add"),
            OsStr::new("--detach"),
            linked.as_os_str(),
        ],
    )?;
    assert_eq!(
        Repository::discover_for_preview(&linked)?,
        Repository::discover(&linked)?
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
    assert_eq!(
        first.path.file_name().and_then(|file| file.to_str()),
        Some(name)
    );
    assert_eq!(name.split('-').count(), 2);
    assert_eq!(first.branch, format!("refs/heads/angelos/{name}"));
    assert_eq!(
        first.path.parent().unwrap().file_name(),
        project.primary_checkout.file_name()
    );
    assert_eq!(
        project.managed_checkout_at(&data, &first.path)?.unwrap().id,
        chat
    );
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
        (
            first.join().unwrap(),
            retried.join().unwrap(),
            concurrent.join().unwrap(),
        )
    });
    let first = first?;
    assert_eq!(first.path, retried?.path);
    let concurrent = concurrent?;
    let roots = [
        first.path.parent().unwrap().file_name().unwrap(),
        concurrent.path.parent().unwrap().file_name().unwrap(),
    ];
    assert!(roots.contains(&std::ffi::OsStr::new("repository")));
    assert!(roots.contains(&std::ffi::OsStr::new("repository-2")));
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
fn preview_keeps_staged_and_unstaged_changes_on_an_unborn_branch() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    run(repo.path(), &["init"])?;
    let name = "first.txt";
    std::fs::write(repo.path().join(name), "staged line\n")?;
    run(repo.path(), &["add", "--", name])?;
    std::fs::write(repo.path().join(name), "working tree line\n")?;

    let preview = changes(repo.path(), Some(Path::new(name)))?;
    assert!(preview.branch.unborn);
    assert_eq!(preview.files.len(), 1);
    assert!(preview.files[0].staged && preview.files[0].unstaged);
    assert!(preview.staged.contains("+staged line"));
    assert!(preview.unstaged.contains("+working tree line"));
    Ok(())
}

#[test]
fn preview_reports_submodule_changes_without_entering_its_worktree() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let repo = fixture.path().join("repo");
    let source = fixture.path().join("source");
    std::fs::create_dir(&repo)?;
    std::fs::create_dir(&source)?;
    for path in [&repo, &source] {
        run(path, &["init"])?;
        run(
            path,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-m",
                "fixture",
                "--allow-empty",
            ],
        )?;
    }
    run(
        &repo,
        &[
            OsStr::new("-c"),
            OsStr::new("protocol.file.allow=always"),
            OsStr::new("submodule"),
            OsStr::new("add"),
            source.as_os_str(),
            OsStr::new("module"),
        ],
    )?;
    run(
        &repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "add submodule",
        ],
    )?;
    let module = repo.join("module");
    run(
        &module,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "update module",
            "--allow-empty",
        ],
    )?;

    let preview = changes(&repo, Some(Path::new("module")))?;
    assert_eq!(preview.files.len(), 1);
    assert_eq!(preview.files[0].path, Path::new("module"));
    assert!(preview.files[0].unstaged);
    assert!(preview.unstaged.contains("Subproject commit"));
    Ok(())
}

#[test]
fn discovery_reports_live_branch_without_exposing_local_paths() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    let project = fixture_project(root)?;
    let rows =
        project.create_checkout_in(&root.join("data"), "feature/context", Some("HEAD"), None)?;
    let link = Repository::discover(&rows[1].path)?;
    let session = uuid::Uuid::new_v4();
    let endpoint = serde_json::json!({
        "address": "ws://127.0.0.1:1", "token_file": root.join("private"),
        "workspace_session":session, "checkout":{"root":link.root,"git_dir":link.git_dir}
    });
    std::fs::write(
        root.join(format!("angelos-live-{session}.json")),
        endpoint.to_string(),
    )?;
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
    let rows = parse_changed_files(b"UU both.txt\0AA added.txt\0DD deleted.txt\0M  staged.txt\0")?;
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
            .any(|file| file.path == Path::new("untracked.txt") && !file.staged && file.unstaged)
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
            .any(|file| file.path == Path::new("literal1.txt") && !file.staged && file.unstaged)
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

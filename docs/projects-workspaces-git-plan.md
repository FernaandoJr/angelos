# Projects, workspaces, and Git in Angelos

## Outcome

Register a local repository, see its primary checkout and linked worktrees, and create a workspace on a selected Git branch. Open an agent or terminal in that checkout, inspect its changes, restart Angelos, and recover the same project, workspace, and conversation. Workspace cleanup must show what it will remove and preserve recoverable work.

Target Windows and Linux desktops. Preserve the existing standalone workflow and support one Git repository per project initially. Each account still has its own Codex login, profile directory, and provider limits.

## What the Orca source shows

Reviewed Orca snapshot `7eb1a597`. Its local registration validates the repository, resolves the Git root, compares the submitted and resolved paths, checks the real path, and recognizes a linked worktree whose primary checkout is already registered. It checks again before adding the record because another registration can finish while metadata is loading. Cloning separately locks the destination, supports cancellation, and tracks which directory the operation claimed. [Registration](https://github.com/stablyai/orca/blob/7eb1a597/src/main/ipc/repos/local-repo-registration.ts) · [Clone lifecycle](https://github.com/stablyai/orca/blob/7eb1a597/src/main/ipc/repos/repo-clone-lifecycle.ts)

Orca stores project metadata and preferences separately from Git facts. It reads the worktree catalog from Git, attaches application metadata and ownership, and versions the catalog around creation. Creation distinguishes checking out an existing branch from creating a new branch from a resolved base. The new branch avoids tracking the base by default. Setup approval is a separate entry point. [Project record](https://github.com/stablyai/orca/blob/7eb1a597/src/shared/repository/repo-types.ts) · [Worktree catalog](https://github.com/stablyai/orca/blob/7eb1a597/src/main/git/worktrees/catalog/worktree-list-reader.ts) · [Creation handler](https://github.com/stablyai/orca/blob/7eb1a597/src/main/ipc/worktrees/create/register-worktree-create-handlers.ts) · [Git creation](https://github.com/stablyai/orca/blob/7eb1a597/src/main/git/worktrees/creation/worktree-add.ts)

Project settings override defaults for base ref, worktree location, external worktree visibility, and cleanup. The source-control pane refreshes status in response to workspace and Git activity. Cleanup scans candidates, evaluates policy, and checks live terminal and other activity again near removal. It avoids forced removal in the cleanup path and can preserve the branch when removing the checkout. [Project worktree defaults](https://github.com/stablyai/orca/blob/7eb1a597/src/renderer/src/components/settings/repository/worktrees/RepositoryWorktreeDefaultsSection.tsx) · [Project cleanup policy](https://github.com/stablyai/orca/blob/7eb1a597/src/renderer/src/components/settings/repository/workspace-cleanup/RepositoryWorkspaceCleanupSection.tsx) · [Git refresh](https://github.com/stablyai/orca/blob/7eb1a597/src/renderer/src/components/right-sidebar/source-control/sync/git-status-refresh-scheduler.ts) · [Checked cleanup](https://github.com/stablyai/orca/blob/7eb1a597/src/main/workspaces/cleanup/workspace-cleanup-checked-deletion.ts)

## Architecture

| Record | Responsibility |
| --- | --- |
| Project | Stable ID, display name, local repository identity, primary checkout locator, and preference overrides. |
| Workspace | Stable ID, project ID, checkout identity and path, ownership, display name, and last activity. Track primary, Angelos-created, and imported checkouts explicitly. |
| Session binding | Workspace ID, account ID, and Codex thread ID. A standalone session has no workspace ID. |
| Git snapshot | Current branch or detached HEAD, commit, lock and availability status, upstream, and file changes. Refresh from Git on demand. |
| Pending operation | Operation ID, intended target, stage, and enough identity evidence to reconcile an interrupted create or archive. |

Use installed Git via Rust process APIs and pass arguments separately. Centralize command execution, output limits, cancellation, and error mapping. Keep reads asynchronous. Serialize conflicting Git mutations per repository, including requests from a second Angelos window or process under the same data root. External Git tools can still change the repository, so check fresh state at the point of mutation.

Use a versioned catalog under the existing platform data directory and reuse the existing atomic write pattern. Commit project, workspace, preferences, and pending-operation changes as one catalog snapshot initially. Treat a failed scan differently from a confirmed missing checkout. A failed or stale scan keeps the stored identity and surfaces an error. Keep branch names and paths mutable, with stable application IDs backing restored tabs and sessions.

The current Angelos runtime keys agent tabs and the app-server lock by account and keeps a profile-level last-thread checkpoint. Retain one live session per account in the first release. Multiple accounts can work in the same workspace, or in different workspaces. Moving an account to a different workspace is an explicit action that checks for work in progress and restores that workspace's own thread. Preserve old profile checkpoints as standalone sessions on migration. Keep the MCP bound to the target's live session and add workspace context to discovery and diagnostics so a same-name agent or stale session cannot cause an unintended handoff.

## Delivery sequence

### 0. Prove checkout context end to end

Use a disposable Git repo with two worktrees on Windows and Linux. Verify the checkout used by the Codex app-server, its remote TUI, new threads, resumed threads, and delegated turns. Verify the directory through an actual command in the conversation. Open an ordinary terminal with the existing PTY working-directory support. This establishes the launch contract before any migration or sidebar changes.

**Acceptance:** two distinct profiles run in their correct directories, the profile limit remains isolated, and a restored conversation continues in the original checkout. If a checkout has disappeared, offer recovery without silently opening the conversation elsewhere.

### 1. Register projects and show the catalog

Add a **Projects** area with **Add repository** and a directory picker. Accept a selected root, a subdirectory, or a linked worktree. Resolve the working tree root, Git directory, and common Git directory through Git. Normalize native paths and deduplicate registrations by repository identity, including when the user first selects a linked checkout. Use Git's registered worktree list to identify the primary and linked checkouts.

Show project → workspace → session, including branch, availability, and provenance. Offer import or hide for external checkouts. Removing a project from the sidebar changes Angelos registration only. Provide a relink flow for a moved project that verifies the new repository before reusing its workspace and session associations. Keep plain folders, bare repositories, and initialization of new repositories as later extensions of the catalog.

**Acceptance:** selecting the same repo through a subdirectory, linked worktree, or path alias produces one project. Opening an existing checkout makes no Git changes. Restart restores the selected project and workspace, and an unavailable folder shows a recoverable status.

### 2. Create worktrees and bind sessions

The new workspace form shows the project, display name, destination, branch, and start point. Support a fresh branch from the selected base first, then opening an existing local branch when Git allows it. Resolve the base to a commit at creation time, show the resolved source, and keep the primary checkout's branch and files intact. Report unavailable bases, branches checked out elsewhere, existing destinations, and repositories without a first commit. Explicit Fetch can refresh remote refs, and a local base remains usable offline.

Reserve the destination and record the operation before running Git. After Git succeeds, inspect the registered worktree before marking it ready. On cancellation or failure, reconcile the exact checkout and branch if they were created. Offer recovery for partial results and leave any files or branch whose ownership cannot be proven. Session launch failure can be retried against the existing workspace.

**Acceptance:** retrying a create request cannot produce two worktrees for the same intended target. An interrupted create recovers on restart. Terminal, Codex and delegated turns use the intended checkout, and project switching preserves existing conversations.

### 3. Add the Git panel

Start with branch or detached state, upstream and ahead/behind when available, and staged, unstaged, untracked, renamed, and conflicted files. Provide per-file and summary diffs, including clear treatment of binary and oversized files. Use Git's machine-readable formats and test paths containing spaces, Unicode, and leading dashes. Display binary or truncated content explicitly.

Refresh on workspace selection, agent turn completion, and manual refresh. Add debounced file watching once useful. Stale responses must not overwrite status for another workspace or a more recent refresh. Add explicit stage, unstage, commit, fetch, and push after read-only status and diffs are reliable. Report authentication failure, divergent branches, and merges in progress with actionable messages. Keep force push and destructive discard out of the first Git panel.

**Acceptance:** changing files outside Angelos updates the targeted workspace. Staged and unstaged diffs remain distinct, and every write acts only on the checkout and files shown in the UI.

### 4. Project preferences and repository cloning

Global defaults apply unless a project supplies an override. Show the effective value and the source of inheritance, and provide a reset to inherit. Start with project name and presentation, base branch, worktree directory, branch prefix, external-worktree visibility, default agent for new sessions, and cleanup policy. Changes to defaults affect new workspaces. Existing paths and conversations remain where they are unless the user explicitly relocates them.

Add **Clone repository** with Git's installed credential flow, destination preflight, progress, and cancellation. Reserve a new directory, or use explicit consent for an empty destination, and persist the project only after verifying the checkout. Cleanup after a cancelled clone may touch only the directory proven to belong to that operation, after Git and its children have stopped. Avoid recording credentials or private remote URLs in progress logs. Offer **Open in editor** and **Open in file manager** as project actions. Defer automatic setup hooks until the exact command and trust decision can be reviewed and audited.

**Acceptance:** changing preferences on Project A leaves Project B and existing worktrees unchanged. Cancelling or retrying a clone preserves preexisting files and avoids duplicate registration.

### 5. Archive and clean up workspaces

Start with a manual review screen, then add optional scheduled scans. Show eligible workspaces, the reason for each suggestion or block, the checkout, and what happens to the branch and conversation history. **Archive** initially preserves the branch and workspace metadata while removing an eligible checkout. Restoring recreates the checkout from the retained branch and relinks the workspace. **Hide** is an organizational action that leaves the checkout intact. Branch deletion is a separate explicit action after Git proves the branch is merged into the chosen base.

Protect the primary checkout and externally owned worktrees. Treat locked worktrees, dirty files, untracked or ignored data, in-progress Git operations, active agents, pending delegation, running terminals, and unverifiable state as blockers for cleanup. If HEAD is detached, retain the checkout until its commit has a verified durable reference. A missing checkout gets a separate recovery or registration-removal flow, keeping its branch or recorded commit information.

Approval captures an operation plan with workspace ID, checkout identity, path, branch, and HEAD. Acquire the repository mutation guard, re-read Git and runtime state, and reject the action if the target changed. Verify the path still resolves to the expected checkout inside the allowed root. Use Git's non-forced worktree removal, confirm the result, and then update the catalog. Keep the previous metadata if verification fails. Batch cleanup revalidates each item and reports successes, blocks, and failures independently. Automated deletion can follow only after the manual path and its recovery cases are proven.

**Acceptance:** a late file edit, terminal launch, lock, or replacement checkout prevents a previously approved removal. Cleanup retains branch and conversation history by default. Partial failures remain visible and retryable.

## Verification and release gates

| Level | Coverage |
| --- | --- |
| Unit tests | Git output parsers, native path identity, settings inheritance and migration, catalog generations, session binding, operation recovery, and cleanup decisions. |
| Real Git integration tests | Temporary repositories and local bare remotes. Register and deduplicate, clone, create, restart, import, archive, and restore. Cover empty repos, detached HEAD, dirty/staged/untracked/ignored data, rename and conflicts, missing/locked checkouts, offline refs, permissions, and worktree path replacement. |
| Race and interruption tests | Concurrent create, late updates after selection switches, process/window restart between Git and persistence, catalogue write failure, external checkout changes between preview and removal, and duplicate removal requests. Prove recovery with repeated attempts. |
| Desktop smoke tests | Windows and Linux. Navigate project settings, create two workspaces, start and resume two account sessions, verify PTY and delegated turn directories, open diffs, review cleanup, and confirm preserved history. Cover accented names and long Windows paths. |
| CI and logs | Run the real Git suite with platform-specific fixtures. Log operation ID, project/workspace/account IDs, stage, duration, and outcome, with sensitive paths and contents omitted or redacted. Keep release packaging on version-tag pushes. |

Working implementation stays on `dev`, with focused Conventional Commits in English. The first release candidate is ready when a user can register an existing repo, create an isolated checkout, work in that directory with the intended account, inspect changes, and resume the same context after restart. Cloning and write actions extend that foundation. Cleanup has its own acceptance gate before it can be enabled.

### Validation completed

- The locked Cargo test suite passed on Windows and Ubuntu. Both tag-triggered packaging scripts run the suite before producing release artifacts.
- On Ubuntu, a desktop smoke test opened a linked worktree from the sidebar, verified the integrated shell's working directory, and staged a file through the right Git panel. The primary checkout's index stayed unchanged.
- On Windows, two authenticated Codex profiles opened sessions in different checkouts of a temporary repository. The sender called the Angelos MCP tool, and the receiver completed the delegated turn in its open conversation. Both original thread IDs, checkout paths, and replies were present after restarting Angelos.
- In an isolated Linux desktop, a click on the file's plus icon staged the expected file. Saving the external worktree visibility override removed the external card from the sidebar while both checkouts remained registered with Git.
- Temporary repositories cover concurrent creation and archiving, replacement checkouts at the same branch and commit, late locks, ignored files, detached HEAD, real merge conflicts, and stale stage requests. A Windows fixture stages and unstages a Unicode file beyond 260 characters, then archives and restores the checkout. The Windows checkout root itself still needs to fit the Git helper limit.
- The MCP integration test starts the Angelos executable with temporary profiles and a local WebSocket fixture. It verifies branch discovery, rejection of stale thread IDs, delivery to the open thread, and retrieval of both immediate and queued replies.

## Operating details

The hourly archive scan is off by default. When enabled it runs on startup and after project configuration changes. It only counts eligible workspaces. Opening the count starts a fresh review, and each confirmed removal checks Git and runtime activity again. An active session conservatively blocks cleanup across its project.

Use the project menu for recovery. An absent managed checkout can be recreated from the reviewed branch tip when Git has released the original registration. If Git still registers a moved or disconnected checkout, reconnect it or resolve its registration before retrying. Uncommitted files from a missing folder cannot be recovered from the branch.

## Decisions proposed for this phase

- One local Git repository per project. Multiple linked checkouts per project.
- Existing Git credentials and CLI. Repository access and Codex account selection stay independent.
- Main checkout stays in place. New worktrees live under a configurable root, grouped by project.
- One live session per Codex account initially, with separate saved conversation bindings per workspace.
- No automatic project command execution in the first release. Manual cleanup before scheduled deletion.
- SSH hosts, WSL orchestration, multi-repo projects, hosted PR integration, and hooks can extend the local model in later work.

Git command contracts and machine-readable formats are documented in [git-rev-parse](https://git-scm.com/docs/git-rev-parse), [git-worktree](https://git-scm.com/docs/git-worktree), and [git-status](https://git-scm.com/docs/git-status).

# Background terminal host plan

## Goal

Keep local terminals and commands alive while Angelos is updated, restarted, temporarily disconnected, or affected by a renderer failure. The desktop must reconnect to the same sessions with their profile, project, working directory, terminal size, and recent output intact.

A host reboot, forced power loss, kernel panic, or explicit session termination still ends a process. That boundary must be visible to the user.

## Current implementation

- `src/workspace.rs` creates terminals through `PtyTransport::spawn` from the desktop process.
- The GPUI terminal entity owns the visual connection and PTY transport together.
- Windows children use `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` through `platform::attach_kill_on_close_job`.
- `src/workspace/update_flow.rs` starts the installer handoff and calls `cx.quit()` after the handoff gate is ready.
- Navigation state is persisted, but there is no terminal-host handoff or reconnect protocol.
- A new Angelos process cannot adopt a PTY already owned by an old process.
- Provider sessions have separate lifecycle paths and require an explicit audit.

## Orca reference

Orca uses a background terminal daemon as the PTY owner. The application reconnects to that daemon after a restart and rehydrates terminal layout and scrollback. The daemon survives normal application close, while a host reboot ends its processes. See [Orca session restore](https://github.com/stablyai/orca/blob/main/docs/site/content/docs/model/session-restore.mdx).

Orca also defers installation when a live or launching terminal could be terminated. See [Orca update behavior](https://github.com/stablyai/orca/blob/main/docs/site/content/docs/install.mdx).

## Proposed architecture

### Terminal host

Add a separate process that owns terminal sessions. A private `--terminal-host` mode can start the work, but a separate host binary is preferred for Windows replacement and process isolation.

The host owns PTY or ConPTY creation, shells and child processes, input and output, resize, signals, session IDs, bounded replay buffers, liveness, and explicit termination. The desktop owns rendering, project and profile selection, layout, update UX, and reconnect state.

The host must stay outside the desktop kill-on-close Job Object. An explicit session close must still terminate that session's complete process tree.

### Local IPC

Use a local authenticated transport.

- Windows uses a named pipe with a user-only security descriptor.
- Linux uses a Unix domain socket with mode `0600`.
- A random per-user capability authenticates the connection.
- The host uses named pipes on Windows and Unix domain sockets on Linux.
- The endpoint is published atomically. Use the desktop's data directory to
  keep normal launches and independent preview environments isolated.

Versioned messages should cover `host_status`, `create_session`, `attach_session`, `list_sessions`, `input`, `resize`, `request_replay`, `send_signal`, `close_session`, `shutdown_host`, `session_output`, `session_exit`, and `host_error`.

Each output event has a monotonically increasing sequence. The desktop rejects stale responses and requests replay after a sequence gap.

### Session record

Persist a versioned record per session with `session_id`, `profile_id`, `project_id`, optional `chat_id`, `working_directory`, shell, startup command, environment policy, rows, columns, timestamps, and host generation. Never persist credentials, raw prompts, environment values, or terminal output in this record. Keep replay buffers bounded by bytes and lines.

## Update lifecycle

1. Download and verify the package.
2. Ask the host for active sessions and process states.
3. Save navigation and terminal layout.
4. Detach the desktop connection while leaving the host running.
5. Start the installer and exit only the desktop.
6. Start the new desktop and reconnect to the same host.
7. Validate session ID, profile, project, directory, and output sequence.
8. Show restored, exited, unavailable, or reconnecting state for every session.

The UI must distinguish closing the window, restarting the desktop, closing one terminal, stopping all sessions, installing now, and postponing an update.

### Compatibility transition

Terminals created by a pre-host version cannot be safely adopted after that process already owns their PTY. The first host-enabled release must defer restart while legacy terminals are active or clearly warn that those legacy terminals will be interrupted. All terminals created afterward use the host.

## Implementation phases

### Phase 0 — contracts and instrumentation

- [ ] Add lifecycle events with session ID, profile ID, project ID, host generation, and elapsed time.
- [ ] Redact commands, environment values, prompts, credentials, and output.
- [ ] Define versioned IPC messages and protocol rejection behavior.
- [ ] Add a fake host fixture without a real PTY.
- [ ] Measure current startup, update, reconnect, and memory baselines on Windows and Linux.

### Phase 1 — host and IPC

- [ ] Start, authenticate, monitor, and shut down the host.
- [ ] Implement Windows named pipes and Linux Unix sockets.
- [ ] Implement create, input, resize, output, exit, replay, and close.
- [ ] Add bounded replay and sequence-gap recovery.
- [ ] Keep the host outside the desktop kill-on-close boundary.
- [ ] Ensure explicit close terminates only the selected process tree.

### Phase 2 — desktop integration

- [ ] Route all new terminals through the host.
- [ ] Reconnect host sessions during startup.
- [ ] Restore project, directory, splits, dimensions, and replay output.
- [ ] Avoid duplicate shells after IPC disconnects.
- [ ] Preserve ABNT2, AltGr, paste framing, search, selection, resize, and terminal colors.
- [ ] Keep provider-specific capabilities at the provider boundary.

### Phase 3 — update handoff

- [ ] Add host preflight to the update flow.
- [ ] Save state and detach without stopping the host.
- [ ] Reconnect after install and validate expected sessions.
- [ ] Add postpone and stop-session choices.
- [ ] Add reconnecting, restored, exited, and unavailable states.
- [ ] Cover download, installer, and reconnect failure without deleting sessions.

### Phase 4 — provider audit

- [ ] Inventory provider children and their current Job Object or child guard.
- [ ] Verify commands launched inside host shells inherit host ownership.
- [ ] Decide which direct provider sessions migrate in the first release.
- [ ] Preserve account and conversation isolation after reconnect.
- [ ] Confirm an active turn is not duplicated after restart.

### Phase 5 — migration and hardening

- [ ] Document and test the legacy-terminal policy.
- [ ] Add protocol migration tests and stale-record cleanup.
- [ ] Add explicit user-controlled host shutdown.
- [ ] Document data files, permissions, diagnostics, and recovery.
- [ ] Measure startup, reconnect, input latency, throughput, and memory.

## Use-case checklist

- [ ] Run `npm run dev`, install an update, and reconnect to the same process.
- [ ] Run a long compilation during desktop restart.
- [ ] Run a rapidly repainting TUI during reconnect.
- [ ] Keep split terminals in different projects during update.
- [ ] Close and reopen Angelos without stopping a shell.
- [ ] Open two windows and attach to the same permitted session.
- [ ] Switch profiles and reject cross-profile attachment.
- [ ] Switch projects and keep the old session in its original project.
- [ ] Close one terminal and stop only its process tree.
- [ ] Stop the host and report controlled session exits.
- [ ] Kill the desktop and verify the host and shell remain alive.
- [ ] Kill the host and report sessions as lost.
- [ ] Start the desktop while the host is starting.
- [ ] Start the host while the desktop is already open.
- [ ] Corrupt a session record and recover safely.
- [ ] Change a project directory and reject unsafe reattachment.
- [ ] Exercise PowerShell, CMD, `/bin/sh`, and the configured shell.
- [ ] Test ABNT2, AltGr, dead keys, accents, paste, Ctrl+C, and resize.
- [ ] Install with an active provider turn and preserve current confirmation policy.
- [ ] Fail download, installation, or reconnect without deleting sessions.
- [ ] Reboot and report that pre-reboot processes ended.

## Test matrix

### Unit tests

- [ ] IPC encoding, decoding, version negotiation, and size limits.
- [ ] Authentication and unauthorized connection rejection.
- [ ] Session record migration and validation.
- [ ] Output sequence, replay truncation, and gap detection.
- [ ] Profile, project, chat, and directory ownership checks.
- [ ] Stale generation rejection and update state transitions.

### Fake-host integration tests

- [ ] Create, attach, input, resize, replay, and close.
- [ ] Reconnect after simulated desktop restart.
- [ ] Duplicate attach handling.
- [ ] Host restart and session-loss reporting.
- [ ] Delayed readiness and malformed messages.
- [ ] IPC disconnect during input and output.
- [ ] Older protocol record migration.
- [ ] Update handoff with idle and active sessions.

### Windows tests

- [ ] Named-pipe ACL rejects another user.
- [ ] Host stays outside the desktop Job Object.
- [ ] Explicit close kills the shell process tree.
- [ ] PowerShell, CMD, ConPTY resize, Ctrl+C, EOF, and Unicode.
- [ ] Installer replaces the desktop while the host remains alive.

### Linux tests

- [ ] Socket mode is `0600`.
- [ ] Host survives desktop restart.
- [ ] Shell process group receives explicit termination.
- [ ] `/bin/sh` and configured shell reconnect.
- [ ] PTY resize, signals, EOF, Unicode, and package replacement.

### End-to-end desktop tests

- [ ] Restore terminal tabs, splits, project directories, and replay output.
- [ ] Display reconnect and update status correctly.
- [ ] Avoid duplicate agent turns.
- [ ] Preserve source-control and sidebar state.

## Code quality requirements

- [ ] Keep IPC and process ownership outside GPUI rendering code.
- [ ] Keep blocking process and filesystem work off the UI thread.
- [ ] Use typed protocol enums and versioned records.
- [ ] Make child-handle ownership explicit and avoid unnecessary clones.
- [ ] Return actionable errors from host operations.
- [ ] Revalidate profile, project, chat, and directory before attaching.
- [ ] Reject stale generations and late async results.
- [ ] Bound replay buffers, message sizes, and reconnect retries.
- [ ] Never log secrets, prompts, environment values, or terminal output.
- [ ] Test every transition that can leave a process running.
- [ ] Document platform-specific handle and process-group behavior.
- [ ] Measure representative workloads before claiming performance improvements.
- [ ] Run formatting, locked tests, Clippy, and Windows/Linux smoke tests per phase.

## Acceptance criteria

- Updating Angelos does not stop a host-owned terminal or running command.
- Restarting reconnects to the same session IDs.
- Restored sessions keep profile, project, directory, size, and recent output.
- Explicit closure stops only the selected process tree.
- Host or IPC failure is visible and recoverable without duplicate commands.
- Windows and Linux enforce local-only authenticated IPC.
- Existing profile, chat, Git, provider, and update isolation remains intact.
- The legacy-terminal transition policy is tested and documented.

## Open decisions

- Separate host executable versus private mode of the Angelos executable.
- One host for all profiles versus one host per profile.
- Multiple-window attachment and input arbitration.
- Replay buffer size and disk persistence policy.
- Whether direct provider sessions migrate in the first release.
- Exact legacy-session behavior during the first host-enabled update.

## Implementation checklist

- [x] Use native local IPC on Windows and Linux.
- [x] Move project shell startup and IPC writes off the desktop thread.
- [x] Bind reconnect to the original project, terminal ID, and working directory.
- [x] Hold the project activity lock for the lifetime of the hosted session.
- [x] Capture startup output before the desktop attaches and bound live delivery.
- [x] Release the input lease on detach. Close a tab by terminating its hosted PTY.
- [x] Save standalone shells, project shells, and split panes with their layout.
- [ ] Qualify the visual restore of all tab types through a desktop restart.
- [ ] Surface all attach, loss, and recovery states and allow an explicit new shell.
- [x] Add a confirmed host shutdown action and clean up unused executable copies.
- [ ] Move provider runtime ownership and verify profile, project, chat, and thread identity.
- [ ] Add update preflight for registered host sessions, legacy terminals, and provider sessions.
- [ ] Replace a desktop build while a long-lived command is active and reattach to the same process.
- [ ] Verify the final Windows and Linux CI jobs, cross-user access rules, and manual input matrix.
- [ ] Record representative performance measurements.

The installer preflight checks the IDs of attached hosted terminals. It saves
navigation before starting the helper and retains the staged update when the
preflight fails. When an update would close local terminals or provider
sessions, the desktop asks for confirmation. A saved hosted terminal attaches
to an existing session. Its restoration path does not launch a replacement if
the host no longer has the session.

On the first launch after updating from a version that owned its PTYs in the
desktop process, the old PTYs have already ended with that process. A saved
project terminal with no `terminal_hosted` flag opens a fresh shell in its
saved checkout and registers it with the host. The desktop retains its tab ID
for navigation. Subsequent launches request attachment to the registered shell.
The update confirmation lists the interruption before restarting when the
running desktop knows it still owns local sessions.

## Provider ownership audit

An isolated named preview exercises desktop reattachment through the normal
project-chat launch path. The chat record stores the host's runtime
instance alongside its profile, thread, and worktree. A saved instance requests
reattachment and reports a connection failure if the runtime is unavailable.
The preview keeps this behavior on reopen. Account rotation and worktree
movement stop the host-owned runtime before using the existing local provider
handoff path. Sign-in and account deletion use an explicit host stop request
before removing the saved binding.

The desktop currently creates the full provider runtime in
[project_chat_launch.rs](../src/workspace/project_chat_launch.rs). The retained
`AgentSession` owns resources that the PTY alone cannot preserve.

| Provider path | Resources that must live with the session |
| --- | --- |
| Codex | App server, relay, session lock, token file, conversation binding, and checkout guard. Dropping `LiveSession` stops the server, joins the relay, and removes its registration. [LiveSession](../src/live.rs) |
| Claude Code | Profile lease, hook runtime, and saved conversation binding. Hook cleanup belongs to the active owner. [Claude adapter](../src/provider/claude.rs), [hook runtime](../src/provider/claude_live.rs) |
| OpenCode | Server child, Windows job, generated terminal plugin and configuration, and active relay registration. [Server](../src/provider/opencode/server.rs), [terminal runtime](../src/provider/opencode/terminal.rs) |
| ACP-backed adapters | Profile lock, conversation ID, provider-specific resource, and checkout guard. A local ACP client owns its own child process and Windows job. [ACP session](../src/provider/acp/session.rs), [ACP client](../src/provider/acp.rs) |

Move runtime creation and the retained session to the host together. The IPC
request should identify an existing project and chat. The host should resolve
the saved profile and workspace through the existing catalog, then verify the
expected conversation before claiming the session. Keep the existing command,
authentication, and recovery behavior inside the provider adapters. Desktop
polling needs a bounded state snapshot for turn status, conversation identity,
approvals, and quota signals. Operations that stop, move, or hand off a
conversation need explicit results keyed to the session and its generation.

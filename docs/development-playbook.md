# Development playbook

## Where to start

| Change | Entry points and supporting code |
| --- | --- |
| Navigation, tabs, and settings | [ui.rs](../src/ui.rs), [settings.rs](../src/settings.rs), [workspace.rs](../src/workspace.rs), and [project_dialog.rs](../src/project_dialog.rs) |
| Profiles, login, and saved state | [accounts.rs](../src/accounts.rs), [workspace.rs](../src/workspace.rs), and [platform.rs](../src/platform.rs) |
| Providers (contract, registry, adapters) | [provider/mod.rs](../src/provider/mod.rs), [codex.rs](../src/provider/codex.rs), and [claude.rs](../src/provider/claude.rs) |
| Codex conversations and history | [live.rs](../src/live.rs) and [history.rs](../src/live/history.rs) |
| MCP and usage | [mcp.rs](../src/mcp.rs), [delegations.rs](../src/delegations.rs), [usage.rs](../src/usage.rs), and [usage_ui.rs](../src/usage_ui.rs) |
| Projects, Git, and worktrees | [projects.rs](../src/projects.rs), [git.rs](../src/git.rs), and the [workspace design notes](projects-workspaces-git-plan.md) |
| Terminal | [The vendored GPUI terminal](../vendor/gpui-terminal), [theme.rs](../src/theme.rs), and [welcome.rs](../src/welcome.rs) for chords reserved for the host |
| Installers and updates | [Release workflow](../.github/workflows/release.yml), [packaging scripts](../scripts), and [updates.rs](../src/updates.rs) |

## Test loop

Run commands from the repository root with the toolchain described in [CONTRIBUTING.md](../CONTRIBUTING.md).

```sh
cargo check --locked --tests
cargo test --locked -- --test-threads=4
cargo test --locked --test mcp_workspace
cargo build --locked
git diff --check
```

The Git tests use real temporary repositories. The MCP integration test starts the Angelos executable in server mode with temporary profiles and a local WebSocket fixture. It exercises turn routing, stale destination rejection, queued replies, and usage without provider credentials. The desktop run still matters for visible focus, resize, keyboard handling, and end-to-end login.

The vendored dependency's own tests are separate from the app suite. For terminal changes, run `cargo test --manifest-path vendor/gpui-terminal/Cargo.toml` where its GPUI test dependencies are available. Run the desktop input checks below even if the grid tests pass.

| Area | Smoke test |
| --- | --- |
| Profiles and sessions | Use a disposable profile and authorized test login. Verify the browser opens, the selected account supplies the quota, and reopening the app resumes the original thread. Check that a second profile stays independent. |
| MCP | Send to an open receiver and confirm the request appears in its current conversation. Record source, destination, thread, and result. Check stale thread rejection and queued status. Verify the usage response identifies the caller and distinguishes stale or absent data. |
| Git and workspace | Create a local repo and linked worktree. Verify the terminal and Git panel target the selected checkout. Stage a file there and confirm the primary index is unaffected. In archive tests, change a file after review and confirm the action is rejected. |
| Terminal | Test ABNT2 on Windows with `/`, `?`, AltGr, dead keys, accented text, and paste. Check selection while the TUI captures the mouse, search of wrapped output, Ctrl+C, and Ctrl+Shift+C. Divide the panel, verify both working directories, drag the divider, and close the auxiliary shell while the original keeps running. Repeat shared behavior in a graphical Linux session. |
| Layout and dialogs | Test a normal and narrow window. Verify focus enters a dialog, Esc closes it when allowed, and the original terminal can receive input again afterward. |

## Adding a provider

Implement `ProviderAdapter` in `src/provider/<name>.rs` and add it to `Registry::builtin`. CLI discovery, launch arguments, auth isolation and protocol translation stay in the adapter. Declare each capability as `Supported` or `Unsupported(reason)` and return the matching interface (`usage()`, `delegation()`, and so on) only when it is real; `assert_capabilities_are_honest` checks that the two agree. Shared code must not branch on provider names. The fake provider in `src/provider/tests.rs` shows the minimum surface and proves shared account, session, delegation and usage flows need no other edits. Verify any machine-readable interface against the real CLI before declaring it supported.

`Delegation` describes whether the provider can receive a task in its open conversation. Claude Code can use the Angelos MCP tools as a sender. Its terminal does not provide a verified delivery and reply protocol for incoming tasks. Use a supported native channel for future inbound delivery, and test session identity and reply correlation before advertising the capability. [Claude Code channels](https://code.claude.com/docs/en/channels-reference)

Claude activity hooks use explicit argument vectors and a bounded per-launch snapshot. The main session's `SessionStart` updates the saved binding for its working directory. The snapshot records the current turn status and session binding. Diagnostic logs contain operation metadata. Test authentication through the installed CLI using disposable configuration directories. [Claude Code hooks](https://code.claude.com/docs/en/hooks) · [Authentication and credential use](https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use)

## Isolated desktop runs

Windows uses `%LOCALAPPDATA%\Angelos`. Linux uses `$XDG_DATA_HOME/angelos` or defaults to `~/.local/share/angelos`. Use a unique temporary data root to avoid modifying real accounts or conversations. The app enforces a single desktop window per user session even with a different data root. A process that exits shortly after launch may have found an existing instance. Check what is running and gracefully close the authorized preview before replacing it.

For a Windows preview, use Developer PowerShell in a dedicated process or terminal so the environment override stays scoped to the test run.

```powershell
$angelosPreviewRoot = Join-Path ([IO.Path]::GetTempPath()) ("angelos-preview-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $angelosPreviewRoot | Out-Null
$angelosOriginalLocalData = $env:LOCALAPPDATA
try {
    $env:LOCALAPPDATA = $angelosPreviewRoot
    Start-Process -FilePath (Resolve-Path 'target/debug/angelos.exe').Path
} finally {
    $env:LOCALAPPDATA = $angelosOriginalLocalData
}
```

For Linux, run `XDG_DATA_HOME="$(mktemp -d)" ./target/debug/angelos` in a graphical session. An isolated Xvfb display is useful for repeatable mouse, focus, and resize tests where the graphics stack supports it. Use temporary fixtures and avoid sending test prompts from the user's live conversations.

## Desktop previews

Run a temporary preview while the installed app is open.

```powershell
cargo build --locked
.\target\debug\angelos.exe --preview
.\target\debug\angelos.exe --preview-name development
```

On Linux, use `./target/debug/angelos` with the same flags. Place the
flag before any positional startup directories. Both flags work with debug
and release builds.

- Each `--preview` launch opens its own window with fresh data. Restarting
  from the app menu keeps that data. A normal exit removes the data, including
  logs. Angelos preserves the directory if it contains managed Git worktrees.
  An interrupted process can also leave its directory behind.
- `--preview-name development` reopens a persistent environment. Names are
  case-insensitive and accept up to 48 ASCII letters, digits, hyphens, or
  underscores. A second launch with the same name keeps the existing window
  and requests activation on Windows.
- Preview data lives in the `angelos-previews` directory beside the normal
  application data directory, under `named` or `temporary`. Previews start with
  empty profiles. Sign in with a test profile when testing a provider.
- The executable and real repository files are shared if you choose the same
  paths. Use a disposable Git worktree for tests that edit files or the index.
  The preview cannot install Angelos updates.
- Windows keeps running executables open. To rebuild while a preview is open,
  launch it from a separate copy of the executable.

```powershell
$previewExe = Join-Path ([IO.Path]::GetTempPath()) ("angelos-preview-" + [guid]::NewGuid() + ".exe")
Copy-Item -LiteralPath .\target\debug\angelos.exe -Destination $previewExe
Start-Process -FilePath $previewExe -ArgumentList '--preview'
```

For a smoke test, keep the normal window open and launch several temporary
previews and two differently named previews. Verify the titles and data
directories, launch the same named preview twice, restart one preview from
the app menu, and close each temporary preview. Check that its directory
disappears and the remaining windows stay open. Reopen a named preview to
verify persistence. For delegation, use test profiles and verify that each
MCP server lists only projects and chats from its own environment.

## Terminal input by CLI

The shared terminal view accepts a `PromptInput` profile from the code that launches a CLI. The Codex launcher supplies its newline sequence, multiline paste behavior, and file and image capabilities. Ordinary shells keep their own input behavior. A future provider declares its supported capabilities at launch. Verify these against the provider's real CLI before enabling them.

A local PTY has a bounded FIFO input queue. Keep each bracketed paste in one message and attach the writer to the specific terminal. Sending to the queue and delivering bytes to the child are distinct events. Async write failures are surfaced by the original view. Inputs up to 1 MiB are accepted by the transport, with room for framing. A shell without bracketed-paste support rejects multiline insertion.

The agent's file and screenshot actions insert paths in the prompt. A clipboard image is saved to a private temporary file owned by the view. Keep it available until the session closes. The clipboard setting for OSC 52 covers writes only and is off by default. Test paste on a split terminal to confirm it targets the focused pane, and verify that adding an attachment or inserting a saved prompt leaves the text ready for review.

## Windows terminal repaint check

Run `pwsh -File scripts/test-terminal-repaint.ps1 -AppProcessId <pid> -EraseTestInput` and focus an empty prompt in a disposable shell or Codex session. The probe sends native text events and samples the window while input is active. It never presses Enter. Report the number of text events, samples, and visual updates. Keep the window uncovered and avoid other activity during the sample. To reproduce sustained macro input, add `-Pattern 123456789 -IntervalMs 5`. The Codex launcher disables paste-burst detection because the terminal explicitly frames clipboard paste. This detects stalls during simulated repeat. For regressions involving the physical keyboard, repeat the check by holding a key in the same prompt.

## Experimental WhatsApp self-chat

Build with `cargo build --locked --features whatsapp`. Use a fresh Angelos data root, a dedicated test number, and a disposable Codex profile and repository. Open a Codex project chat and send a local prompt to establish its thread. Open **Settings → WhatsApp**, read the disclosure before pairing, and bind the current chat. In **Message yourself**, send `/angelos` followed by a short test request. Verify the reply appears once and the matching turn is visible in the existing Codex conversation.

Repeat after restarting the desktop. A message sent while the desktop was disconnected, an echo of the reply, a direct conversation with someone else, and a message without the command must leave the bound agent untouched. Switch the thread or check out another branch in the same worktree and confirm that delivery is refused. Pause or clear the binding during a running turn and verify that the result stays in the desktop chat. Check **Unlink device** on desktop and verify the device is gone in WhatsApp. Remove it on the phone if desktop revocation is unconfirmed.

Use `cargo test --locked --features whatsapp whatsapp` for gateway regression tests and `cargo test --locked --test mcp_workspace` for the shared delegation path. Live qualification uses real phones on Windows and Linux. Keep the QR, phone number, prompt contents, and session files out of screenshots, test output, and issue comments.

## Diagnose from logs

Each desktop and MCP process writes structured events under the app data directory's `logs` folder. Match the time and PID to the reproduction. Search for an action event and its result before assuming where the workflow failed.

- A click with no visible result can be traced from `workspace.*` events to the handler and any background operation. Check that the view was notified and that stale results were discarded.
- For a Git operation, follow `projects.operation` by operation ID. Check stage, outcome, elapsed time, and error kind. Use `projects.git.preview` and `projects.git.index` for the panel.
- For delivery problems, correlate `mcp.request` and `mcp.result` and check the sender, chosen recipient, and destination thread. Use `workspace.session.start_result` around session startup.
- For login and usage, look for `workspace.login.finished` and `usage.refresh`. Usage can be absent or stale when a profile is offline.

Keep diagnostics useful without logging credentials, authorization URLs, raw chat text, or terminal output. Redact sensitive data before sharing excerpts. When reporting a completed change, include the command results, smoke tests actually performed, and any known platform limitations.

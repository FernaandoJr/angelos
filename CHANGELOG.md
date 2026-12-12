# Changelog

## Unreleased

- Add Grok Build, GitHub Copilot CLI, Gemini CLI, Qwen Code, and Google Antigravity previews in **Settings > Providers**. Each uses the installed vendor CLI and a separate local profile. Availability depends on the connector and the installed CLI.
- Show Grok Build's reported quota and reset time, and GitHub Copilot CLI's recorded conversation tokens. Copilot's account quota is unavailable.

- Show Gemini CLI conversation tokens in the usage footer and MCP. Angelos uses Gemini's session events to keep each profile's transcript and counters separate.

- Open OpenCode conversations in the native terminal through a local server scoped to their Angelos profile and workspace. Closing the agent session stops its server. Other Angelos agents can delegate to the conversation selected in the OpenCode tab and receive its reply through MCP. The usage footer and MCP report tokens for the selected conversation when OpenCode supplies them.

- Add Claude Code profiles under Settings > Providers. The installed CLI handles sign-in, each profile uses a separate configuration directory, and saved conversations reopen in their own checkout. Claude sessions can send tasks to Codex through Angelos MCP. The UI reports that Claude usage, inbound delegation, and the conversation picker are unavailable.
- Adjust a focused terminal with Ctrl+Plus, Ctrl+Minus, and Ctrl+0. Each split pane keeps its own font zoom until it closes.
- Set persistent interface zoom in Appearance. The same shortcuts adjust the interface when focus is outside a terminal.

- Configure prompt input capabilities per CLI. Codex supports multiline input and can insert dropped file paths or paths to temporary clipboard images.
- Search terminal output as you type, with case sensitivity, regular expressions, and keyboard navigation.
- Split terminals beside or below the current pane, switch focus with a shortcut, and expand one pane temporarily.
- Save commands and prompts globally or per project and insert them from the terminal context menu.
- Queue input for each PTY off the UI thread. Terminal settings also offer optional OSC 52 clipboard writes.

## v0.0.3

Angelos now organizes repositories, worktrees, and agent conversations into projects. The right-hand Git panel follows the selected workspace.

### Added

- **Check for updates.** Angelos checks GitHub at startup and shows a notification when a newer stable release is available. Settings shows the installed version and lets you check again or open the release notes.
- **Projects and worktrees.** Register or clone repositories from the sidebar. Expand a project to see its checkouts and branch names. Select a checkout to open or focus its terminal. Use the project menu to create a worktree or configure its base ref, worktree folder, branch prefix, and external worktree visibility.
- **Workspace cards.** See the branch, checkout type, and saved agent sessions together. Pick a default agent per project or follow the current primary agent. Click a session to return to that conversation.
- **Project defaults.** Choose a base ref, worktree directory, branch prefix, and external worktree visibility in General. Project settings can override these defaults. Existing checkouts stay in place.
- **Worktree creation review.** Give the workspace a display name and review its branch, destination, and source commit before creating it.
- **Safe clone cancellation.** Clones are prepared in a temporary directory and moved into place only on success. Cancelling keeps the requested destination available for a retry.
- **Moved repositories.** Locate the original repository at its new path to keep its project and conversation associations. Angelos asks Git to reconnect linked worktrees that remain at their registered paths.
- **Git changes.** The right sidebar follows the active checkout and refreshes when a Codex turn completes there. Review branch tracking and per-file diffs, stage individual files or all changes, commit the index, fetch remotes, and push the current branch to its upstream.
- **Workspace archiving.** Archive eligible Angelos-created worktrees individually or after a batch review. The review explains blocked entries, and eligible workspaces can be restored at their original paths with their branch and conversation history.
- **Optional archive suggestions.** Enable hourly checks globally or per project. A sidebar count opens a fresh review. Only explicit confirmation starts archiving.
- **Missing workspaces.** Review the branch tip and original destination before recreating a missing managed checkout. Angelos preserves its conversation binding and refuses to overwrite a replacement directory or clear a stale Git registration.
- **Merged branch cleanup.** Review and remove a merged local branch from an archived workspace while retaining the archived commit and the option to restore the workspace.

### Improved

- Create workspaces, clone repositories, edit project preferences, and review archive or restore actions in centered dialogs.
- Open and collapse Git with the control on the right edge. The panel targets the selected workspace or the project's primary checkout.
- The welcome screen links to project and workspace creation and shows workspace navigation shortcuts.
- Project operations log their stage, elapsed time, and outcome to help diagnose failures.

- The Git panel checks for external edits every ten seconds while open. It shows line counts, binary files, ongoing Git operations, and diverging branches. Write actions recheck the displayed snapshot before running.
- MCP discovery includes the open thread and Git context when available. Both immediate and queued delegations accept an expected thread ID and reject a changed destination.
- Git commands on Windows enable long file paths per process. If the checkout root itself exceeds the Git helper limit, Angelos asks for a shorter folder before creating a branch.

- Codex conversations retain separate checkpoints for each account and checkout. The history picker filters results to the active checkout, and delegation verifies the target checkout before sending.
- The desktop opens a single window per user session, including when launches specify different data directories.

### Fixed

- If a clone finishes before project registration fails, retrying can register the completed repository without overwriting or duplicating it.

### Downloads

- **Windows x64 installer** (`Angelos-0.0.3-Setup.exe`)
- **Windows x64 portable ZIP** (`Angelos-0.0.3-Windows-x64.zip`)
- **Linux x64 portable archive** (`Angelos-0.0.3-Linux-x64.tar.gz`), built on Ubuntu 24.04
- **SHA-256 checksums** (`SHA256SUMS.txt`)

[Compare v0.0.2...v0.0.3](https://github.com/FernaandoJr/angelos/compare/v0.0.2...v0.0.3)

## v0.0.2

Angelos now runs on **Windows and Linux x64**. This release adds a dedicated Settings screen, per-account Codex usage, conversation search, and asynchronous delegation. It also fixes `/`, `?`, and other Unicode input in the Windows terminal.

### Added

- **Linux x64 support.** Angelos finds `codex` on your PATH, opens your configured shell in the integrated terminal, and stores profiles, conversations, and logs in the standard Linux data directory.
- **Searchable settings.** Manage provider accounts, startup behavior, appearance, terminal preferences, notifications, and diagnostics in one place. Settings search matches terms with or without accents.
- **Per-account Codex usage.** Open the compact status bar to see each account's limit windows and reset times. Switch between percentages used and remaining, and see token counts for the active conversation.
- **Conversation search.** Search by title, account, or conversation ID and reopen a conversation with the account that started it.
- **Asynchronous MCP delegation.** Agents can queue work, check its status, retrieve the result, or cancel before the request is sent. Agents can also send a request and wait for the answer.
- **Notifications.** Choose whether to receive alerts for completed or failed delegations and pending Codex approvals.

### Improved

- Select PowerShell or Command Prompt for standalone terminals on Windows. Font size changes apply to terminals that are already open.
- Choose whether to restore unpinned agent tabs at startup. Pinned agent tabs reopen automatically.
- Check the Codex CLI version, login status, and agent discovery from provider settings.
- Follow MCP requests in the diagnostic logs from the sending profile to the destination and outcome.

### Fixed

- **Windows keyboard input.** The terminal now uses native Windows text input and forwards it as UTF-8. This fixes missing `/` and `?` on ABNT2 keyboards and preserves accented letters, symbols, emoji, and other Unicode characters.
- **Switching conversations in an open profile.** Selecting the current conversation reuses its session. Angelos coordinates the session handoff when you open a different conversation and prompts you to retry after an active turn finishes.
- **Delegation queue cleanup.** Cancelled or failed requests release their place in the queue so the next request can proceed.
- **Usage and session restore.** Rate limits stay with their account, token counts stay with their conversation, and partial updates preserve known limit windows. A newly opened conversation preserves the previous restore point until Codex saves its history.

### Downloads

- **Windows x64 installer** — `Angelos-0.0.2-Setup.exe`
- **Windows x64 portable ZIP** — `Angelos-0.0.2-Windows-x64.zip`
- **Linux x64 portable archive** — `Angelos-0.0.2-Linux-x64.tar.gz`, built on Ubuntu 24.04
- **SHA-256 checksums** — `SHA256SUMS.txt` covers all three packages.

[Compare v0.0.1...v0.0.2](https://github.com/FernaandoJr/angelos/compare/v0.0.1...v0.0.2)

## v0.0.1

- Initial Windows x64 release with an installer, portable ZIP, and SHA-256 checksums.

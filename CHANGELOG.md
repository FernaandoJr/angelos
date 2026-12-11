# Changelog

## Unreleased

### Added

- **Check for updates.** Angelos checks GitHub at startup and shows a notification when a newer stable release is available. Settings shows the installed version and lets you check again or open the release notes.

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

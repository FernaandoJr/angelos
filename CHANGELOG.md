# Changelog

## Unreleased

### Fixed

- Preserve the terminal cursor across split redraws while an active chat streams output.

## v0.14.4

Angelos 0.14.4 fixes repeated Codex account switches and makes recovery more reliable.

### Fixed

- Update an older copy of the same Codex conversation when rotating back to a previous profile. Preserve divergent histories and keep the original session open.
- Skip reserve accounts with an exhausted weekly allowance. The five-hour window still determines when to switch and how to rank available reserves.
- Serialize competing handoffs to the same reserve. Restore the source chat after a failed switch without retrying on each quota refresh.
- Check saved turn history when a continuation reply is lost. Preserve the chat, thread, and worktree and avoid sending a duplicate continuation.

### Downloads

- Windows x64 installer and portable ZIP.
- Linux x64 tarball.
- SHA-256 checksums for all three packages.

### Contributors

- Safe return to a previously used account by @FernaandoJr in [#56](https://github.com/FernaandoJr/angelos/pull/56).
- Reserve eligibility, handoff recovery, and continuation checks by @FernaandoJr in [#57](https://github.com/FernaandoJr/angelos/pull/57).

## v0.14.3

### Improved

- Speed up CI and release packaging with Rust build caching and without duplicate release tests.

### Contributors

- Rust build caching and release workflow improvements by @FernaandoJr in [#53](https://github.com/FernaandoJr/angelos/pull/53).

## v0.14.2

### Added

- Add any local folder as a project. Open chats and terminals in the selected directory and show source control only when Git is available.

### Contributors

- Local folder projects by @FernaandoJr in [#51](https://github.com/FernaandoJr/angelos/pull/51).


## v0.14.1

Angelos 0.14.1 fixes clipped letters and distorted accents in the terminal.

### Fixed

- Keep the lower strokes of letters such as g and y visible by using a consistent baseline across terminal text.
- Keep accented characters at a consistent size across text colors, font weights, and links. Preserve the original text when copying.

### Downloads

- Windows x64 installer and portable ZIP.
- Linux x64 tarball.
- SHA-256 checksums for all three packages.

### Contributors

- Terminal glyph alignment by @FernaandoJr in [#49](https://github.com/FernaandoJr/angelos/pull/49).

## v0.14.0

Angelos 0.14.0 restores the visual distinction between regular text, dim details, and bold output across the terminal.

### Added

- Adjust secondary text intensity, regular and bold font weights, and bright ANSI colors for bold text in Terminal settings.
- Set optional secondary text, selection text, and cursor text colors in the theme editor while keeping your existing palette.

### Fixed

- Render ANSI dim, bright bold, and concealed text throughout the terminal, including Codex command details and tool output.

### Downloads

- Windows x64 installer and portable ZIP.
- Linux x64 tarball.
- SHA-256 checksums for all three packages.

### Contributors

- Terminal text appearance by @FernaandoJr in [#47](https://github.com/FernaandoJr/angelos/pull/47).

## v0.13.0

Angelos 0.13.0 adds isolated desktop previews so you can test local builds while keeping the installed app and its conversations open.

### Added

- Open an independent temporary window with `--preview`, or reuse a named environment with `--preview-name development`.
- Preview windows have separate settings, profiles, conversations, and logs. Restarting keeps the same preview, and closing a temporary preview cleans up its data while preserving its default managed worktree directory when it contains files.

### Downloads

- Windows x64 installer and portable ZIP.
- Linux x64 tarball.
- SHA-256 checksums for all three packages.

### Contributors

- Isolated desktop previews by @FernaandoJr in [#45](https://github.com/FernaandoJr/angelos/pull/45).

## v0.12.1

Angelos 0.12.1 simplifies automatic Codex account rotation.

### Improved

- Configure automatic Codex account rotation once for the provider. Rank eligible accounts by five-hour quota remaining or nearest five-hour reset.
- Make the rotation percentage field easier to read and edit.
- Migrate existing settings to the five-hour policy while preserving the provider toggle, threshold, and saved chats. Queue order becomes Most quota remaining.

### Downloads

- Windows x64 installer and portable ZIP.
- Linux x64 tarball.
- SHA-256 checksums for all three packages.

### Contributors

- Provider-wide Codex account rotation by @FernaandoJr in [#43](https://github.com/FernaandoJr/angelos/pull/43).

## v0.12.0

Angelos 0.12.0 resumes pending Codex work after automatic account rotation.

### Improved

- Send one continuation message after a successful account switch when Codex reports pending work. The project chat, conversation history, and worktree stay with the session.
- Leave the chat ready for input when the previous task has finished.

### Fixed

- Keep a new Codex chat open until its first turn is saved when the account is already at the rotation threshold.

### Downloads

- Windows x64 installer and portable ZIP.
- Linux x64 tarball.
- SHA-256 checksums for all three packages.

### Contributors

- Codex account rotation and continuation by @FernaandoJr in [#42](https://github.com/FernaandoJr/angelos/pull/42).

## v0.11.0

Angelos 0.11.0 adds an experimental WhatsApp self-chat integration for builds that enable the optional `whatsapp` feature.

### Added

- In WhatsApp-enabled builds, send an explicit `/angelos` request in Message yourself to a bound, open Codex project chat and receive its reply in the same self-chat.
- WhatsApp settings provide a pre-pairing disclosure, device pairing, binding, pause, and unlink controls. The integration starts only after opt-in.

### Fixed

- Release the Copilot session probe lock explicitly so inherited descriptors cannot keep an idle profile locked.

### Downloads

- Windows x64 installer and portable ZIP.
- Linux x64 tarball.
- SHA-256 checksums for all three packages.
- The standard packages use the default Cargo features. Build from source with `cargo build --locked --features whatsapp` to try the experimental integration.

## v0.10.0

Angelos 0.10.0 makes routine profile and project changes less disruptive and keeps Git panel state tied to the current checkout. It includes the conversation history and batch archive improvements documented in 0.9.0.

### Improved

- Save routine desktop preferences and create or rename provider profiles in the background.
- Show a newly saved provider profile without rereading the profile directory.
- Reuse shared project settings, icon pickers, and provider setup components.

### Fixed

- Keep Git file filters and commit drafts scoped to the current checkout when switching projects.
- Remove the settings panel for the retired workspace editor menu. Saved editor preferences remain in the layout file.
- Read the release version from Windows checkouts and keep the Linux packaging script compatible with WSL.

### Downloads

- Windows x64 installer and portable ZIP.
- Linux x64 tarball.
- SHA-256 checksums for all three packages.

## v0.9.0

Angelos 0.9.0 speeds up local conversation history and batch archive previews, and makes desktop navigation saves more responsive.

### Improved

- Reuse conversation metadata when refreshing large Codex histories. On Windows, the benchmark for 50,000 rollout files fell from 6.57 s to 3.02 s on the initial scan and 361 ms on a refresh with a populated index.
- Prepare batch archive previews with fewer Git subprocesses. Confirmation still revalidates each worktree before removal and preserves branches and conversation history.
- Move routine navigation saves off the desktop thread and reduce copying when staging tab changes.
- Wake idle usage polling on demand and refresh up to four profiles concurrently.

### Fixed

- Coordinate quota snapshot writes across processes and report unreadable snapshots.
- Keep the MCP server responsive to subsequent requests after rejecting an oversized input line.

### Downloads

- Windows x64 installer and portable ZIP.
- Linux x64 tarball.
- SHA-256 checksums for all three packages.

## v0.8.0

### Added

- Configure a shared Codex rotation queue, quota threshold, and account selection strategy in Providers. Refreshing usage through MCP can evaluate the policy immediately.

- Let a Codex project chat resume with a designated reserve profile when the current account reaches its usage limit.
- Sign in to a saved Codex profile in the browser from Settings → Providers, and confirm account changes before replacing its saved credentials.

### Improved

- Increase the size of the app logo in the title bar.

### Fixed

- Allow Codex account fallback after a successful turn exhausts the active quota window.
- Use consistent padding around project rows in the sidebar.

## v0.7.1

### Improved

- **Readable worktree paths.** New managed checkouts use a repository folder and a generated two-word name. Private chat branches use the same name, while stable IDs continue to identify sessions internally.
- **Project icons and navigation.** Projects use the GitHub owner's avatar by default when available. Choose from Lucide icons, search a scrollable emoji catalog, upload an image, or look up a website favicon. Expanded projects group their chats in one card. Hide and delete actions sit at the bottom of chat menus.
- **Cross-project delegation.** MCP callers can opt in to opening a closed destination chat in the background. The chat resumes its saved conversation or starts its first one using the configured provider account and worktree.

### Fixed

- **Codex session isolation.** Concurrent project chats can use the same account while retaining separate conversations. Concurrent delegations to one chat receive replies from their own turns.
- **Terminal connection on Windows.** The Codex terminal relay retries startup connections and records handshake failures with the chat ID.
- **Project settings.** Opening the icon picker avoids a stack overflow. Scrolling the emoji grid keeps the settings page in place.

## v0.7.0

### Added

- **Project-scoped agents and tabs.** Choose which provider accounts belong to each repository. Each project restores its own conversations, active tab, and terminal directories. Switch projects while agents keep working.
- **Isolated Git worktrees.** New project chats start in private worktrees created on demand. Agents can share a checkout while keeping independent conversations. The sidebar shows the chats under each project.
- **Project identity and visibility.** Rename projects, choose initials, a Lucide icon, or an emoji, and set a custom color. Use the GitHub repository owner's avatar or import a local image. Hide and restore projects from Settings, and hide or remove individual chats from their menus.
- **Cross-project MCP delegation.** Discover projects, chats, and managed worktrees using stable IDs. Delegate to an exact chat across projects. Angelos verifies the destination conversation and checkout before sending.

### Improved

- **Window layout.** Session tabs share the title bar with the window controls. History arrows revisit tabs within the current project, and the title-bar button toggles source control.
- **Project navigation.** Project actions are available next to the name, and Settings lists projects as individual sidebar items. Agent chats use compact tree indentation and rounded selection states.

### Fixed

- **Worktree creation on Windows.** Closing the creation dialog no longer attempts to translate an empty title. Localization diagnostics tolerate a failed write to stderr.
- **OpenCode reply collection.** Transient polling timeouts retry the read without resubmitting the turn.
- **Terminal rendering.** Full-screen terminal backgrounds fill the surrounding gutters. Sent Codex prompts use the same light-mode background as the composer.

## v0.6.1

### Maintenance

- Patch release for testing in-app updates from v0.6.0 on Windows and Linux.

## v0.6.0

### Added

- **In-app updates for Windows and Linux.** Download stable releases from Settings or the update notification, see progress, and cancel before installation. Angelos verifies the package size and SHA-256 before offering to install and restart.
- **Portable update recovery.** Windows ZIP and Linux tar.gz installations restore the previous executable if the new version fails to start. Windows installer builds update through Inno Setup.

### Downloads

- Windows x64 installer and portable ZIP
- Linux x86-64 portable archive
- SHA-256 checksums for all packages

Install v0.6.0 manually if your current version predates the in-app updater.

## v0.5.4

### Fixed

- **Grok Build conversation titles.** Tabs show the title saved by Grok Build and update after a conversation is renamed.

## v0.5.3

### Fixed

- **Windows startup.** Angelos opens without a separate console window. MCP continues to use redirected standard input and output.

## v0.5.2

### Improved

- **Provider usage.** The account panel opens above the status bar. Refresh an individual provider and see quota columns labeled by the periods its accounts report.
- **Grok Build setup.** Install the official CLI from provider settings. Angelos can find the new installation without waiting for the shell to reload its PATH.
- **Welcome screen.** The selected app icon is larger and displayed without an outer frame.

### Fixed

- **Grok Build startup and delegation.** Register Angelos MCP before opening the session, keep Claude hook imports out of managed Grok sessions, and pass Angelos delegation instructions to the interactive terminal.

### Downloads

- Windows x64 installer and portable ZIP
- Linux x86-64 portable archive
- SHA-256 checksums for all packages

## v0.5.1

### Improved

- **Usage popover.** The footer now groups accounts by provider. Open a provider submenu to see each account's reported limits, reset times, or conversation token totals where available.

### Fixed

- **Windows taskbar icon.** Angelos uses an icon sized for the taskbar and the current monitor's display scale. This keeps the icon sharp and refreshes it when the window moves between monitors with different scaling.

### Downloads

- Windows x64 installer and portable ZIP
- Linux x86-64 portable archive
- SHA-256 checksums for all packages

## v0.5.0

Angelos has a new logo and a built-in app icon picker.

### Added

- **App icon picker.** Open Settings > Appearance and use the carousel at the bottom to browse 35 icons across Default, Glass, Normal, and Dark styles. The black-background icon is the default, and the light-background version is available beside it. Angelos remembers the selected icon across restarts.

### Improved

- **Angelos branding.** The welcome screen, title bar, and repository banner use the new mark. On Windows, the selection also updates the running window and system tray. The Windows executable and installer use the black-background icon by default. On Linux, the selection applies inside the app.

### Downloads

- Windows x64 installer and portable ZIP
- Linux x86-64 portable archive
- SHA-256 checksums for all packages

## v0.4.0

Angelos can keep your Windows workspace running in the system tray after you close its window.

### Added

- **Windows system tray.** Closing the window keeps the existing workspace, agent sessions, terminals, and scheduled usage checks running by default. Change this behavior in Settings > General.
- **Tray actions.** Open Angelos, check for updates, or quit from the system tray. Angelos asks for confirmation before quitting while an agent turn is active.

### Improved

- **Single-instance reopening on Windows.** Opening Angelos again from its shortcut restores the existing window and workspace.

### Platform notes

- The system tray integration is available on Windows. Linux keeps its existing close behavior.

### Downloads

- Windows x64 installer and portable ZIP
- Linux x86-64 portable archive
- SHA-256 checksums for all packages

## v0.3.0

Design separate light and dark themes for Angelos and ask a connected agent to draft a palette.

### Added

- **Custom theme library.** Create, edit, duplicate, and delete themes in Settings > Appearance. Import and export versioned JSON files to share palettes.
- **Independent light and dark palettes.** Pick a theme for each mode. System follows the OS and applies the matching palette.
- **Theme editor.** Choose a light or dark base in the editor, then adjust colors in a two-column grid with a workspace preview. Reset individual colors to their inherited values, or customize the terminal palette separately.
- **AI theme proposals.** Choose a connected agent and describe the theme you want. Angelos MCP returns a draft for review in the theme editor.

### Improved

- **Appearance settings.** Theme cards preview their palette, and the mode selector appears beside its label. Agent permissions also use a segmented selector.
- **Profile settings.** Name and email changes save automatically after a short pause or when you leave the field. Email validation remains active.

### Fixed

- **Theme editor layout.** The color form scrolls independently, and the terminal palette switch has room for its focus outline.
- **Theme consistency.** Custom palettes style component states such as selection and hover. The shared terminal renderer improves text contrast in light themes.

### Also included since v0.2.0

- Built-in light and dark desktop themes and a System option.
- A shared approval preference for managed agent sessions, applied through each provider's CLI.
- A segmented usage display and a rewritten quick start covering providers and MCP delegation.

### Downloads

- Windows x64 installer and portable ZIP
- Linux x86-64 portable archive
- SHA-256 checksums for all packages

## v0.2.1

Angelos adds desktop themes and a shared permission preference for managed agent sessions.

### Added

- **Desktop themes.** Choose Light, Dark, High Contrast, or System in Settings > Appearance. The choice applies immediately and persists across launches. System follows the operating system's appearance.
- **Agent permissions.** Set an approval preference for newly opened or reopened sessions. Each supported CLI uses its native permission options, subject to provider policies.

### Improved

- **Terminal appearance.** Terminals can follow the desktop theme or keep the independent dark palette.
- **Usage display settings.** Switch between Remaining and Used with a segmented control that animates the active indicator.
- **Project documentation.** The README now includes a quick start, provider capabilities, and an MCP delegation example.

### Fixed

- **Light terminal contrast.** The shared renderer adjusts low-contrast CLI text while preserving backgrounds. The Codex prompt styled by Angelos also uses the light palette.

### Downloads

- Windows x64 installer and portable ZIP
- Linux x86-64 portable archive
- SHA-256 checksums for all packages

## v0.2.0

Angelos is now available in ten languages. Use the flag above your profile in the left sidebar to switch languages while you work.

### Added

- **Ten interface languages.** Choose English, Portuguese (Brazil), French, Italian, Spanish, Russian, German, Japanese, Simplified Chinese, or Indonesian. The system default uses a supported system language when available and falls back to English.
- **Language menu.** The sidebar shows the active language's flag. The menu shows a 4:3 flag next to each language name and marks the active choice. Angelos remembers your selection across restarts.

### Improved

- **Translated desktop flows.** Settings, provider and account controls, workspace and Git dialogs, usage, terminal controls, notifications, and app-generated errors use the selected language. Settings search accepts queries typed without accents.
- **Locale-aware counts.** Usage numbers, token counts, changed files, and batch archive counts follow the selected language's number and plural rules.
- **Live language switching.** Open tabs, provider sessions, and existing terminal output stay available when the interface changes language.

### Fixed

- **Provider session locks.** Ending an ACP-backed session explicitly releases its profile lock so the same conversation can reopen even if another process still holds a reference to the lock file.
- **Terminal zoom controls.** Both stepper icons stay visible in the localized control, and each click still adjusts zoom in steps of ten percentage points.
- **Error details.** Startup, conversation resume, and workspace errors retain their technical details alongside a message in the selected language.

### Platform notes

- Japanese and Simplified Chinese require a system font that covers those scripts.
- Some accessibility labels supplied by GPUI Kit are still in English.

## v0.1.0

Angelos now brings six coding-agent CLIs into one workspace, with account management in **Settings > Providers**.

### Added

- **Claude Code.** Sign in through the browser, resume a saved conversation in its workspace, and delegate tasks through Angelos MCP. Angelos can install Claude Code from Settings on Windows and Linux.
- **OpenCode.** Connect through the native CLI, resume saved conversations, and receive delegated work in the conversation already open in the terminal. Angelos can report conversation tokens supplied by OpenCode.
- **Grok Build preview.** Sign in through the browser, resume a conversation, and view the subscription quota and reset time reported by Grok.
- **GitHub Copilot CLI preview.** Sign in through GitHub, resume conversations, and view conversation token counts.
- **Google Antigravity preview.** Connect through the CLI with profile-scoped MCP registration. Authenticated session resume and model-initiated MCP calls are pending validation.

### Improved

- **Provider settings.** Provider cards show capabilities, documentation, and expandable accounts. Add accounts in a dialog, rename them inline, and check a profile from its header. Email addresses appear for providers that report them.
- **Local account removal.** A confirmation dialog displays progress while Angelos removes the selected local profile, including stored credentials, conversations, and account preferences.
- **Usage popover.** Switch between remaining and used quota in the header, or open Provider settings through **Manage accounts**.
- **Zoom.** Set interface and terminal zoom directly with numeric inputs or adjust them in 10-percentage-point steps.

### Fixed

- **Codex five-hour windows.** When enabled, the automatic check can start an idle window in the background at startup or during use, including with the account's chat closed. It checks the current quota before sending.
- **Workspace terminal paths.** Terminal processes use native paths, avoiding verbose Windows and PowerShell path prefixes.
- **Terminal rendering.** Adjacent cells share pixel-aligned edges, reducing gaps and uneven vertical bars at fractional scaling.

### Provider preview notes

Codex and OpenCode can receive delegations in an open conversation. Claude Code, Grok Build, and Copilot CLI can send through Angelos MCP. Independent subscription quotas for the new connectors still need two-account validation.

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

# Changelog

## Unreleased

## v0.14.7

### Get started with a workspace of your own

First launch now guides you from a native welcome to a workspace you can use. Try an appearance, open any local folder or launch a terminal, and connect an agent whenever you are ready.

#### New in this release

- **Interactive welcome.** A short, native animation introduces Angelos. Start right away, skip setup, or resume where you left off.
- **Live appearance preview.** Try System, Light, or Dark and see the difference in a sample workspace and terminal before saving your choice.
- **Open a folder or terminal.** Start with any local folder, including folders without Git, or open a local shell directly. Agent setup is optional.
- **Replay and reduced motion.** Revisit the welcome from Settings or the profile menu. Settings also lets you reduce motion in the welcome.

#### Bug fixes

- Expanding a project with no visible chats keeps the next row in place.
- The agent setup and workspace actions are aligned in the onboarding flow.

#### Upgrade notes

Existing workspaces open as usual after the update. To try the welcome, choose **Replay welcome** in Settings.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.14.7/Angelos-0.14.7-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.14.7/Angelos-0.14.7-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.14.7/Angelos-0.14.7-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.14.7/SHA256SUMS.txt)

#### Credits

- @FernaandoJr in [#59](https://github.com/FernaandoJr/angelos/pull/59)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.14.6...v0.14.7)

## v0.14.6

### Restore Codex account rotation in background chats

- **Codex account rotation.** When a profile reaches the configured five-hour limit or threshold, Angelos can switch to an eligible reserve in the same conversation, tab, and checkout. Unfinished work gets one continuation request. by @FernaandoJr in #60
- **Terminal cursor.** Keep the cursor visible when a split terminal redraws during streamed output. by @FernaandoJr in [96a37cb](https://github.com/FernaandoJr/angelos/commit/96a37cb224739008ac35e0a44a864c4ff2891096)

#### Upgrading from v0.14.5

After updating, finish any work running in background terminals. In the profile menu, choose **Stop background terminals**. Close the old project chat tab and reopen the saved conversation from the sidebar. This starts the updated terminal host and preserves the conversation and checkout.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.14.6/Angelos-0.14.6-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.14.6/Angelos-0.14.6-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.14.6/Angelos-0.14.6-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.14.6/SHA256SUMS.txt)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.14.5...v0.14.6)

## v0.14.5

### Keep terminals running while Angelos restarts

Close and reopen Angelos while a background terminal is running a command. When you return, the terminal reconnects to the same process and shows its recent output.

#### New in this release

- **Background terminals.** Reopen a workspace and pick up where you left off, with terminal tabs and split panes restored.
- **Project chats.** Reconnect to an active chat in the same conversation and checkout, with recent terminal output available.
- **Connection status.** See when a terminal is restored and retry the connection from the terminal panel.

#### Bug fixes

- If an update fails to start, Angelos keeps the verified download so you can retry.

#### Upgrade notes

- **Upgrading from v0.14.4 or earlier?** Finish any running commands before your first restart. Terminals opened in those versions end when the old desktop exits.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.14.5/Angelos-0.14.5-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.14.5/Angelos-0.14.5-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.14.5/Angelos-0.14.5-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.14.5/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#55](https://github.com/FernaandoJr/angelos/pull/55)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.14.4...v0.14.5)

## v0.14.4

### Recover Codex chats more reliably after account rotation

Codex rotation handles previously used accounts and failed handoffs more safely, keeping the saved conversation tied to its workspace.

#### Bug fixes

- Update an older copy of the same Codex conversation when rotating back to a previous profile. Preserve divergent histories and keep the original session open.
- Skip reserve accounts with an exhausted weekly allowance. The five-hour window still determines when to switch and how to rank available reserves.
- Serialize competing handoffs to the same reserve. Restore the source chat after a failed switch without retrying on each quota refresh.
- Check saved turn history when a continuation reply is lost. Preserve the chat, thread, and worktree and avoid sending a duplicate continuation.

#### Changed

- This release keeps the Windows and Linux packaging improvements introduced in v0.14.3.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.14.4/Angelos-0.14.4-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.14.4/Angelos-0.14.4-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.14.4/Angelos-0.14.4-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.14.4/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#53](https://github.com/FernaandoJr/angelos/pull/53), [#56](https://github.com/FernaandoJr/angelos/pull/56), [#57](https://github.com/FernaandoJr/angelos/pull/57), [#58](https://github.com/FernaandoJr/angelos/pull/58)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.14.3...v0.14.4)

## v0.14.3

### Speed up Windows and Linux release builds

Release packaging reuses compiled Rust artifacts and avoids running the same full test suite a second time.

#### Changed

- The Windows and Linux workflows cache Cargo dependencies and build artifacts.
- Pull requests and pushes to dev still run the full validation suite before packages are built.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.14.3/Angelos-0.14.3-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.14.3/Angelos-0.14.3-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.14.3/Angelos-0.14.3-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.14.3/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#53](https://github.com/FernaandoJr/angelos/pull/53), [#54](https://github.com/FernaandoJr/angelos/pull/54)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.14.2...v0.14.3)

## v0.14.2

### Open any local folder as a project

Add the directory you want to work in, including an ordinary folder or a subdirectory of a Git checkout.

#### New in this release

- Use Add project to register a folder and reopen its chats and terminals in that exact directory.
- Conversations in ordinary folders can still receive delegated work through their existing project and chat bindings.

#### Changed

- Source Control and worktree actions appear when Git is available for the project.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.14.2/Angelos-0.14.2-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.14.2/Angelos-0.14.2-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.14.2/Angelos-0.14.2-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.14.2/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#51](https://github.com/FernaandoJr/angelos/pull/51), [#52](https://github.com/FernaandoJr/angelos/pull/52)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.14.1...v0.14.2)

## v0.14.1

### Keep terminal accents and descenders readable

Terminal glyphs share a consistent baseline, keeping letters such as g and y visible and accented text legible.

#### Bug fixes

- Lower strokes stay inside their terminal row, including in links and bold or colored text.
- Composed and combining accents render at the intended size. Copying still uses the original text.
- Long underlined URLs remain readable as they wrap across terminal rows.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.14.1/Angelos-0.14.1-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.14.1/Angelos-0.14.1-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.14.1/Angelos-0.14.1-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.14.1/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#49](https://github.com/FernaandoJr/angelos/pull/49), [#50](https://github.com/FernaandoJr/angelos/pull/50)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.14.0...v0.14.1)

## v0.14.0

### Give terminal details, bold text, and links clearer contrast

Adjust how the terminal displays regular, dim, bold, selected, and cursor text, including the details shown by Codex.

#### New in this release

- Adjust secondary text intensity, regular and bold font weights, and bright ANSI colors for bold text in Terminal settings.
- Set optional secondary text, selection text, and cursor text colors in the theme editor while keeping your existing palette.

#### Bug fixes

- Render ANSI dim, bright bold, and concealed text throughout the terminal, including Codex command details and tool output.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.14.0/Angelos-0.14.0-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.14.0/Angelos-0.14.0-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.14.0/Angelos-0.14.0-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.14.0/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#47](https://github.com/FernaandoJr/angelos/pull/47), [#48](https://github.com/FernaandoJr/angelos/pull/48)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.13.0...v0.14.0)

## v0.13.0

### Open isolated previews beside your installed app

Test a local Angelos build in a separate window while keeping the installed app and its conversations open.

#### New in this release

- Open an independent temporary window with `--preview`, or reuse a named environment with `--preview-name development`.
- Preview windows have separate settings, profiles, conversations, and logs. Restarting keeps the same preview, and closing a temporary preview cleans up its data while preserving its default managed worktree directory when it contains files.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.13.0/Angelos-0.13.0-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.13.0/Angelos-0.13.0-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.13.0/Angelos-0.13.0-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.13.0/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#45](https://github.com/FernaandoJr/angelos/pull/45), [#46](https://github.com/FernaandoJr/angelos/pull/46)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.12.1...v0.13.0)

## v0.12.1

### Configure Codex rotation once for the provider

Set one Codex rotation policy in provider settings, using the available quota or reset time in the five-hour window.

#### Changed

- Configure automatic Codex account rotation once for the provider. Rank eligible accounts by five-hour quota remaining or nearest five-hour reset.
- Make the rotation percentage field easier to read and edit.
- Migrate existing settings to the five-hour policy while preserving the provider toggle, threshold, and saved chats. Queue order becomes Most quota remaining.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.12.1/Angelos-0.12.1-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.12.1/Angelos-0.12.1-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.12.1/Angelos-0.12.1-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.12.1/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#43](https://github.com/FernaandoJr/angelos/pull/43), [#44](https://github.com/FernaandoJr/angelos/pull/44)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.12.0...v0.12.1)

## v0.12.0

### Continue pending Codex work after account rotation

When a Codex account runs out of quota, the chat can resume its pending work on the reserve profile after a successful switch.

#### Bug fixes

- Keep a new Codex chat open until its first turn is saved when the account is already at the rotation threshold.

#### Changed

- Send one continuation message after a successful account switch when Codex reports pending work. The project chat, conversation history, and worktree stay with the session.
- Leave the chat ready for input when the previous task has finished.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.12.0/Angelos-0.12.0-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.12.0/Angelos-0.12.0-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.12.0/Angelos-0.12.0-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.12.0/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#42](https://github.com/FernaandoJr/angelos/pull/42)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.11.0...v0.12.0)

## v0.11.0

### Try experimental WhatsApp self-chat delegation

A source build with the optional WhatsApp feature can forward an explicit self-chat request to a bound Codex project chat and return its reply.

#### New in this release

- In WhatsApp-enabled builds, send an explicit `/angelos` request in Message yourself to a bound, open Codex project chat and receive its reply in the same self-chat.
- WhatsApp settings provide a pre-pairing disclosure, device pairing, binding, pause, and unlink controls. The integration starts only after opt-in.

#### Bug fixes

- Release the Copilot session probe lock explicitly so inherited descriptors cannot keep an idle profile locked.

#### Platform notes

- The standard downloads use the default Cargo features. To try the integration, build from source with `cargo build --locked --features whatsapp`.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.11.0/Angelos-0.11.0-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.11.0/Angelos-0.11.0-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.11.0/Angelos-0.11.0-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.11.0/SHA256SUMS.txt)

#### Credits

- @Linslk · [#28](https://github.com/FernaandoJr/angelos/pull/28)
- @FernaandoJr · [#41](https://github.com/FernaandoJr/angelos/pull/41)
- Recorded AI co-authorship · [Claude Sonnet 5.5](https://github.com/FernaandoJr/angelos/commit/7ddb03d419d123b29906db013ce0cc47374b9985)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.10.0...v0.11.0)

## v0.10.0

### Keep Git state tied to the current checkout

Profile changes and workspace navigation are less disruptive, and Git filters and drafts stay with the checkout where you entered them.

#### Bug fixes

- Keep Git file filters and commit drafts scoped to the current checkout when switching projects.
- Remove the settings panel for the retired workspace editor menu. Saved editor preferences remain in the layout file.
- Read the release version from Windows checkouts and keep the Linux packaging script compatible with WSL.

#### Changed

- Save routine desktop preferences and create or rename provider profiles in the background.
- Show a newly saved provider profile without rereading the profile directory.
- Reuse shared project settings, icon pickers, and provider setup components.
- This public release includes the history and archive improvements from the v0.9.0 tag. Large Codex histories reuse saved metadata on refresh, and batch archive review does less repeated Git work.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.10.0/Angelos-0.10.0-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.10.0/Angelos-0.10.0-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.10.0/Angelos-0.10.0-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.10.0/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#37](https://github.com/FernaandoJr/angelos/pull/37), [#39](https://github.com/FernaandoJr/angelos/pull/39), [#40](https://github.com/FernaandoJr/angelos/pull/40)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.8.0...v0.10.0)

## v0.9.0

### Faster conversation history and archive previews

This tagged build improves large local histories, batch archive reviews, and navigation saves.

> Git tag only. This build was incorporated into v0.10.0.

#### Bug fixes

- Coordinate quota snapshot writes across processes and report unreadable snapshots.
- Keep the MCP server responsive to subsequent requests after rejecting an oversized input line.

#### Changed

- Reuse conversation metadata when refreshing large Codex histories. On Windows, the benchmark for 50,000 rollout files fell from 6.57 s to 3.02 s on the initial scan and 361 ms on a refresh with a populated index.
- Prepare batch archive previews with fewer Git subprocesses. Confirmation still revalidates each worktree before removal and preserves branches and conversation history.
- Move routine navigation saves off the desktop thread and reduce copying when staging tab changes.
- Wake idle usage polling on demand and refresh up to four profiles concurrently.

#### Credits

- @FernaandoJr · [#37](https://github.com/FernaandoJr/angelos/pull/37), [#38](https://github.com/FernaandoJr/angelos/pull/38)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.8.0...v0.9.0)

## v0.8.0

### Switch Codex accounts when quota runs out

Configure reserve profiles for Codex project chats and sign in again to a saved account from provider settings.

#### New in this release

- Configure a shared Codex rotation queue, quota threshold, and account selection strategy in Providers. Refreshing usage through MCP can evaluate the policy immediately.
- Let a Codex project chat resume with a designated reserve profile when the current account reaches its usage limit.
- Sign in to a saved Codex profile in the browser from Settings → Providers, and confirm account changes before replacing its saved credentials.

#### Bug fixes

- Allow Codex account fallback after a successful turn exhausts the active quota window.
- Use consistent padding around project rows in the sidebar.

#### Changed

- Increase the size of the app logo in the title bar.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.8.0/Angelos-0.8.0-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.8.0/Angelos-0.8.0-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.8.0/Angelos-0.8.0-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.8.0/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#35](https://github.com/FernaandoJr/angelos/pull/35), [#36](https://github.com/FernaandoJr/angelos/pull/36)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.7.1...v0.8.0)

## v0.7.1

### Readable worktree names and more reliable chat delegation

New managed worktrees are easier to identify on disk, and delegated work can reopen a saved chat in the background.

#### Bug fixes

- **Codex session isolation.** Concurrent project chats can use the same account while retaining separate conversations. Concurrent delegations to one chat receive replies from their own turns.
- **Terminal connection on Windows.** The Codex terminal relay retries startup connections and records handshake failures with the chat ID.
- **Project settings.** Opening the icon picker avoids a stack overflow. Scrolling the emoji grid keeps the settings page in place.

#### Changed

- **Readable worktree paths.** New managed checkouts use a repository folder and a generated two-word name. Private chat branches use the same name, while stable IDs continue to identify sessions internally.
- **Project icons and navigation.** Projects use the GitHub owner's avatar by default when available. Choose from Lucide icons, search a scrollable emoji catalog, upload an image, or look up a website favicon. Expanded projects group their chats in one card. Hide and delete actions sit at the bottom of chat menus.
- **Cross-project delegation.** MCP callers can opt in to opening a closed destination chat in the background. The chat resumes its saved conversation or starts its first one using the configured provider account and worktree.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.7.1/Angelos-0.7.1-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.7.1/Angelos-0.7.1-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.7.1/Angelos-0.7.1-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.7.1/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#34](https://github.com/FernaandoJr/angelos/pull/34)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.7.0...v0.7.1)

## v0.7.0

### Keep chats, terminals, and worktrees organized by project

Give each project its own agents and tabs, then choose private or shared Git worktrees for the conversations you start.

#### New in this release

- **Project-scoped agents and tabs.** Choose which provider accounts belong to each repository. Each project restores its own conversations, active tab, and terminal directories. Switch projects while agents keep working.
- **Isolated Git worktrees.** New project chats start in private worktrees created on demand. Agents can share a checkout while keeping independent conversations. The sidebar shows the chats under each project.
- **Project identity and visibility.** Rename projects, choose initials, a Lucide icon, or an emoji, and set a custom color. Use the GitHub repository owner's avatar or import a local image. Hide and restore projects from Settings, and hide or remove individual chats from their menus.
- **Cross-project MCP delegation.** Discover projects, chats, and managed worktrees using stable IDs. Delegate to an exact chat across projects. Angelos verifies the destination conversation and checkout before sending.

#### Bug fixes

- **Worktree creation on Windows.** Closing the creation dialog no longer attempts to translate an empty title. Localization diagnostics tolerate a failed write to stderr.
- **OpenCode reply collection.** Transient polling timeouts retry the read without resubmitting the turn.
- **Terminal rendering.** Full-screen terminal backgrounds fill the surrounding gutters. Sent Codex prompts use the same light-mode background as the composer.

#### Changed

- **Window layout.** Session tabs share the title bar with the window controls. History arrows revisit tabs within the current project, and the title-bar button toggles source control.
- **Project navigation.** Project actions are available next to the name, and Settings lists projects as individual sidebar items. Agent chats use compact tree indentation and rounded selection states.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.7.0/Angelos-0.7.0-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.7.0/Angelos-0.7.0-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.7.0/Angelos-0.7.0-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.7.0/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#32](https://github.com/FernaandoJr/angelos/pull/32), [#33](https://github.com/FernaandoJr/angelos/pull/33)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.6.1...v0.7.0)

## v0.6.1

### Try the in-app update from v0.6.0

This maintenance release provides a stable update target for the updater introduced in v0.6.0.

#### Changed

- In v0.6.0, open Settings → Updates, download the update, and choose Install and restart after verification.
- The included provider documentation records the Grok Build workflows that were verified.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.6.1/Angelos-0.6.1-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.6.1/Angelos-0.6.1-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.6.1/Angelos-0.6.1-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.6.1/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#31](https://github.com/FernaandoJr/angelos/pull/31)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.6.0...v0.6.1)

## v0.6.0

### Install stable updates from inside Angelos

Download, verify, and install stable Windows and Linux updates from the desktop app.

#### New in this release

- **In-app updates on Windows and Linux.** Download stable releases from Settings or the update notification, see progress, and cancel before installation.
- **Install and restart.** Angelos verifies the package size and SHA-256 before running Inno Setup on Windows or replacing the executable in portable Windows and Linux installations.
- **Portable update recovery.** Angelos restores the previous executable if the new version fails to start.

#### Upgrade notes

- If your current version predates the in-app updater, download and install this version manually once.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.6.0/Angelos-0.6.0-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.6.0/Angelos-0.6.0-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.6.0/Angelos-0.6.0-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.6.0/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#29](https://github.com/FernaandoJr/angelos/pull/29), [#30](https://github.com/FernaandoJr/angelos/pull/30)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.5.4...v0.6.0)

## v0.5.4

### Show saved Grok conversation titles in tabs

Grok Build tabs use the native conversation title and follow title changes while the session is open.

#### Bug fixes

- **Grok Build conversation titles.** Tabs show the title saved by Grok Build and update after a conversation is renamed.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.5.4/Angelos-0.5.4-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.5.4/Angelos-0.5.4-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.5.4/Angelos-0.5.4-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.5.4/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#25](https://github.com/FernaandoJr/angelos/pull/25), [#26](https://github.com/FernaandoJr/angelos/pull/26)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.5.3...v0.5.4)

## v0.5.3

### Open Angelos without a separate Windows console

Starting the Windows desktop app now opens only the workspace window.

#### Bug fixes

- **Windows startup.** Angelos opens without a separate console window. MCP continues to use redirected standard input and output.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.5.3/Angelos-0.5.3-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.5.3/Angelos-0.5.3-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.5.3/Angelos-0.5.3-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.5.3/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#24](https://github.com/FernaandoJr/angelos/pull/24)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.5.2...v0.5.3)

## v0.5.2

### Refresh usage by provider and install Grok Build

Refresh the provider you want to inspect and install the official Grok Build CLI directly from provider settings.

#### Bug fixes

- **Grok Build startup and delegation.** Register Angelos MCP before opening the session, keep Claude hook imports out of managed Grok sessions, and pass Angelos delegation instructions to the interactive terminal.

#### Changed

- **Provider usage.** The account panel opens above the status bar. Refresh an individual provider and see quota columns labeled by the periods its accounts report.
- **Grok Build setup.** Install the official CLI from provider settings. Angelos can find the new installation without waiting for the shell to reload its PATH.
- **Welcome screen.** The selected app icon is larger and displayed without an outer frame.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.5.2/Angelos-0.5.2-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.5.2/Angelos-0.5.2-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.5.2/Angelos-0.5.2-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.5.2/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#22](https://github.com/FernaandoJr/angelos/pull/22), [#23](https://github.com/FernaandoJr/angelos/pull/23)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.5.1...v0.5.2)

## v0.5.1

### Browse usage by provider

Open the usage footer and pick a provider to see its accounts together. Windows taskbar icons stay sharp when the window moves between displays.

#### Bug fixes

- **Windows taskbar icon.** Angelos uses an icon sized for the taskbar and the current monitor's display scale. This keeps the icon sharp and refreshes it when the window moves between monitors with different scaling.

#### Changed

- **Usage popover.** The footer now groups accounts by provider. Open a provider submenu to see each account's reported limits, reset times, or conversation token totals where available.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.5.1/Angelos-0.5.1-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.5.1/Angelos-0.5.1-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.5.1/Angelos-0.5.1-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.5.1/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#20](https://github.com/FernaandoJr/angelos/pull/20), [#21](https://github.com/FernaandoJr/angelos/pull/21)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.5.0...v0.5.1)

## v0.5.0

### Choose a new Angelos app icon

Angelos has a redesigned logo and a picker for choosing the icon you see in the app.

#### New in this release

- **App icon picker.** Open Settings > Appearance and use the carousel at the bottom to browse 35 icons across Default, Glass, Normal, and Dark styles. The black-background icon is the default, and the light-background version is available beside it. Angelos remembers the selected icon across restarts.

#### Changed

- **Angelos branding.** The welcome screen, title bar, and repository banner use the new mark. On Windows, the selection also updates the running window and system tray. The Windows executable and installer use the black-background icon by default. On Linux, the selection applies inside the app.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.5.0/Angelos-0.5.0-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.5.0/Angelos-0.5.0-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.5.0/Angelos-0.5.0-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.5.0/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#18](https://github.com/FernaandoJr/angelos/pull/18), [#19](https://github.com/FernaandoJr/angelos/pull/19)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.4.0...v0.5.0)

## v0.4.0

### Keep Angelos running in the Windows system tray

Close the window and return from the tray to the same workspace while its agents and terminals continue running.

#### New in this release

- **Windows system tray.** Closing the window keeps the existing workspace, agent sessions, terminals, and scheduled usage checks running by default. Change this behavior in Settings > General.
- **Tray actions.** Open Angelos, check for updates, or quit from the system tray. Angelos asks for confirmation before quitting while an agent turn is active.

#### Changed

- **Single-instance reopening on Windows.** Opening Angelos again from its shortcut restores the existing window and workspace.

#### Platform notes

- The system tray integration is available on Windows. Linux keeps its existing close behavior.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.4.0/Angelos-0.4.0-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.4.0/Angelos-0.4.0-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.4.0/Angelos-0.4.0-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.4.0/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#17](https://github.com/FernaandoJr/angelos/pull/17)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.3.0...v0.4.0)

## v0.3.0

### Create, share, and preview custom themes

Build a palette in the theme editor, select separate light and dark themes, or ask a connected agent to draft colors for review.

#### New in this release

- **Custom theme library.** Create, edit, duplicate, and delete themes in Settings > Appearance. Import and export versioned JSON files to share palettes.
- **Independent light and dark palettes.** Pick a theme for each mode. System follows the OS and applies the matching palette.
- **Theme editor.** Choose a light or dark base in the editor, then adjust colors in a two-column grid with a workspace preview. Reset individual colors to their inherited values, or customize the terminal palette separately.
- **AI theme proposals.** Choose a connected agent and describe the theme you want. Angelos MCP returns a draft for review in the theme editor.

#### Bug fixes

- **Theme editor layout.** The color form scrolls independently, and the terminal palette switch has room for its focus outline.
- **Theme consistency.** Custom palettes style component states such as selection and hover. The shared terminal renderer improves text contrast in light themes.

#### Changed

- **Appearance settings.** Theme cards preview their palette, and the mode selector appears beside its label. Agent permissions also use a segmented selector.
- **Profile settings.** Name and email changes save automatically after a short pause or when you leave the field. Email validation remains active.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.3.0/Angelos-0.3.0-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.3.0/Angelos-0.3.0-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.3.0/Angelos-0.3.0-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.3.0/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#15](https://github.com/FernaandoJr/angelos/pull/15), [#16](https://github.com/FernaandoJr/angelos/pull/16)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.2.1...v0.3.0)

## v0.2.1

### Desktop themes and shared approval preferences

Choose a desktop theme and set a shared approval preference for managed agent sessions.

#### New in this release

- **Desktop themes.** Choose Light, Dark, High Contrast, or System in Settings > Appearance. The choice applies immediately and persists across launches. System follows the operating system's appearance.
- **Agent permissions.** Set an approval preference for newly opened or reopened sessions. Each supported CLI uses its native permission options, subject to provider policies.

#### Bug fixes

- **Light terminal contrast.** The shared renderer adjusts low-contrast CLI text while preserving backgrounds. The Codex prompt styled by Angelos also uses the light palette.

#### Changed

- **Terminal appearance.** Terminals can follow the desktop theme or keep the independent dark palette.
- **Usage display settings.** Switch between Remaining and Used with a segmented control that animates the active indicator.
- **Project documentation.** The README now includes a quick start, provider capabilities, and an MCP delegation example.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.2.1/Angelos-0.2.1-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.2.1/Angelos-0.2.1-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.2.1/Angelos-0.2.1-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.2.1/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [7c5ef4a](https://github.com/FernaandoJr/angelos/commit/7c5ef4a5746c63a38f8f406101fdb63d38267983)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.2.0...v0.2.1)

## v0.2.0

### Use Angelos in ten languages

Change the desktop language from the sidebar and keep working in your open terminals and conversations.

#### New in this release

- **Ten interface languages.** Choose English, Portuguese (Brazil), French, Italian, Spanish, Russian, German, Japanese, Simplified Chinese, or Indonesian. The system default uses a supported system language when available and falls back to English.
- **Language menu.** The sidebar shows the active language's flag. The menu shows a 4:3 flag next to each language name and marks the active choice. Angelos remembers your selection across restarts.

#### Bug fixes

- **Provider session locks.** Ending an ACP-backed session explicitly releases its profile lock so the same conversation can reopen even if another process still holds a reference to the lock file.
- **Terminal zoom controls.** Both stepper icons stay visible in the localized control, and each click still adjusts zoom in steps of ten percentage points.
- **Error details.** Startup, conversation resume, and workspace errors retain their technical details alongside a message in the selected language.

#### Changed

- **Translated desktop flows.** Settings, provider and account controls, workspace and Git dialogs, usage, terminal controls, notifications, and app-generated errors use the selected language. Settings search accepts queries typed without accents.
- **Locale-aware counts.** Usage numbers, token counts, changed files, and batch archive counts follow the selected language's number and plural rules.
- **Live language switching.** Open tabs, provider sessions, and existing terminal output stay available when the interface changes language.

#### Platform notes

- Japanese and Simplified Chinese require a system font that covers those scripts.
- Some accessibility labels supplied by GPUI Kit are still in English.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.2.0/Angelos-0.2.0-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.2.0/Angelos-0.2.0-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.2.0/Angelos-0.2.0-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.2.0/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#13](https://github.com/FernaandoJr/angelos/pull/13), [#14](https://github.com/FernaandoJr/angelos/pull/14)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.1.0...v0.2.0)

## v0.1.0

### Use Claude Code and more coding agents alongside Codex

The provider settings bring six coding-agent CLIs into the same workspace, with account management and capabilities shown for each provider.

#### New in this release

- **Claude Code.** Sign in through the browser, resume a saved conversation in its workspace, and delegate tasks through Angelos MCP. Angelos can install Claude Code from Settings on Windows and Linux.
- **OpenCode.** Connect through the native CLI, resume saved conversations, and receive delegated work in the conversation already open in the terminal. Angelos can report conversation tokens supplied by OpenCode.
- **Grok Build preview.** Sign in through the browser, resume a conversation, and view the subscription quota and reset time reported by Grok.
- **GitHub Copilot CLI preview.** Sign in through GitHub, resume conversations, and view conversation token counts.
- **Google Antigravity preview.** Connect through the CLI with profile-scoped MCP registration. Authenticated session resume and model-initiated MCP calls are pending validation.

#### Bug fixes

- **Codex five-hour windows.** When enabled, the automatic check can start an idle window in the background at startup or during use, including with the account's chat closed. It checks the current quota before sending.
- **Workspace terminal paths.** Terminal processes use native paths, avoiding verbose Windows and PowerShell path prefixes.
- **Terminal rendering.** Adjacent cells share pixel-aligned edges, reducing gaps and uneven vertical bars at fractional scaling.

#### Changed

- **Provider settings.** Provider cards show capabilities, documentation, and expandable accounts. Add accounts in a dialog, rename them inline, and check a profile from its header. Email addresses appear for providers that report them.
- **Local account removal.** A confirmation dialog displays progress while Angelos removes the selected local profile, including stored credentials, conversations, and account preferences.
- **Usage popover.** Switch between remaining and used quota in the header, or open Provider settings through **Manage accounts**.
- **Zoom.** Set interface and terminal zoom directly with numeric inputs or adjust them in 10-percentage-point steps.
- The provider catalog removes the legacy Gemini CLI and Qwen Code connectors.

#### Platform notes

Codex and OpenCode can receive delegations in an open conversation. Claude Code, Grok Build, and Copilot CLI can send through Angelos MCP. Independent subscription quotas for the new connectors still need two-account validation.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.1.0/Angelos-0.1.0-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.1.0/Angelos-0.1.0-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.1.0/Angelos-0.1.0-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.1.0/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#10](https://github.com/FernaandoJr/angelos/pull/10), [#12](https://github.com/FernaandoJr/angelos/pull/12)
- @eduardo-alves-neto · [#9](https://github.com/FernaandoJr/angelos/pull/9)
- Recorded AI co-authorship · [Claude Opus 5.5](https://github.com/FernaandoJr/angelos/commit/8e3d78d3b46c48b507848c60aff044b99c1a8481)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.0.5...v0.1.0)

## v0.0.5

### A local profile and clearer Codex usage

The new profile menu brings common actions together, while the footer shows Codex usage by account and the sidebar shows which chats are working.

#### New in this release

- **Local profile.** Set your name, optional email, and photo under Settings → Profile. The profile menu brings together settings, keyboard shortcuts, project links, update checks, and app restart.
- **Codex usage by account.** The footer opens a compact account list with five-hour and weekly usage, remaining or used percentages, and time until renewal. Account email and plan appear when Codex provides them.
- **Automatic usage windows.** In Settings → Providers, open an account's clock menu to send a short background message after its previous window expires or set a daily target time. The scheduled mode checks at window-length intervals leading up to the target and records each result. Automation is off by default and requires the account's agent session to be open.
- **Agent turn status.** See a yellow spinner while an agent is working and a green check after a successful response. The latest status is saved per conversation and restored when the conversation reopens.

#### Bug fixes

- Fixed a crash when opening the usage popover caused by duplicate hover styling.
- Kept the usage popover anchored at the left edge when switching between Remaining and Used.
- Corrected clipped profile avatars, sidebar row alignment, and close-button placement on tabs with long titles.

#### Changed

- **Workspace navigation.** A fixed left rail opens the workspace list, with the profile menu at the bottom. A separate right rail opens Git for the selected checkout.
- **Conversation tabs.** Tabs show conversation titles with provider icons and truncate long titles on one line. Hover over a truncated title to read it in full.
- **Layout consistency.** Standardized spacing across navigation rails, sidebar rows, settings, the terminal toolbar, and popovers. The installed version appears in the bottom-right corner.
- **Usage refresh.** Codex limits refresh in the background every minute, including for configured profiles with closed terminals.
- **In-place updates.** Checking for updates from the profile menu keeps the current screen open and shows the result in a notification.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.0.5/Angelos-0.0.5-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.0.5/Angelos-0.0.5-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.0.5/Angelos-0.0.5-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.0.5/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#8](https://github.com/FernaandoJr/angelos/pull/8)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.0.4...v0.0.5)

## v0.0.4

### Search, split, and customize your terminals

The embedded terminal gains search, split panes, font controls, and more reliable prompt editing. Agents can coordinate work from any profile.

#### New in this release

- **Terminal search, selection, and split panes.** Search terminal output, select text with the mouse, and open an auxiliary shell beside or below the current terminal. The split has a close control.
- **Terminal links.** Hover over a web link to see the underline and pointer. Click to show actions for copying the URL, opening the system browser, or opening terminal link settings. Ctrl+click opens the browser directly, and Settings lets you choose the default click behavior.
- **Terminal fonts and zoom.** Search installed fonts marked as monospaced and see each name rendered in its own font. Terminal and interface zoom have independent percentage controls. Terminal shortcuts adjust only the focused pane.
- **Per-profile Codex usage in MCP.** Agents can query usage for individual profiles, including their own. Available data includes the five-hour and weekly windows, reset times, and token usage.
- **Workspace editors.** Configure which editors appear in a workspace's Open in menu under Settings → General → Open in.

#### Bug fixes

- Sustained typing and rapid repeated input now let the terminal repaint while keys are arriving.
- Modified Enter reaches Codex correctly on Windows for multiline input.
- Accented letters retain their size when they fit their grid cells. Emoji, divider lines, and prompt edges render within the pane more reliably.
- The cursor blinks in the focused terminal, stays visible during typing, and respects requests from the CLI to stay steady or hidden.

#### Changed

- **Agent coordination.** Any agent can delegate to another without assigning a primary agent.
- **Account sign-in and usage visibility.** Adding a Codex account opens the browser while the login command runs in the background. The usage bar also appears in Settings.
- **Terminal editing.** Use word-editing shortcuts, insert line breaks in the Codex prompt, and paste multiple lines together. Mouse selection works without holding Shift.
- **Terminal appearance.** Terminal panes have even padding, and the embedded terminal reports its color palette to CLI applications.
- Removed the primary-agent designation and the repository relocation action.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.0.4/Angelos-0.0.4-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.0.4/Angelos-0.0.4-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.0.4/Angelos-0.0.4-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.0.4/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#6](https://github.com/FernaandoJr/angelos/pull/6)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.0.3...v0.0.4)

## v0.0.3

### Organize repositories, worktrees, and agents into projects

Use the sidebar to open a project, work in a separate checkout, and see Git changes for the workspace you are using.

#### New in this release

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

#### Bug fixes

- If a clone finishes before project registration fails, retrying can register the completed repository without overwriting or duplicating it.

#### Changed

- Create workspaces, clone repositories, edit project preferences, and review archive or restore actions in centered dialogs.
- Open and collapse Git with the control on the right edge. The panel targets the selected workspace or the project's primary checkout.
- The welcome screen links to project and workspace creation and shows workspace navigation shortcuts.
- Project operations log their stage, elapsed time, and outcome to help diagnose failures.
- The Git panel checks for external edits every ten seconds while open. It shows line counts, binary files, ongoing Git operations, and diverging branches. Write actions recheck the displayed snapshot before running.
- MCP discovery includes the open thread and Git context when available. Both immediate and queued delegations accept an expected thread ID and reject a changed destination.
- Git commands on Windows enable long file paths per process. If the checkout root itself exceeds the Git helper limit, Angelos asks for a shorter folder before creating a branch.
- Codex conversations retain separate checkpoints for each account and checkout. The history picker filters results to the active checkout, and delegation verifies the target checkout before sending.
- The desktop opens a single window per user session, including when launches specify different data directories.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.0.3/Angelos-0.0.3-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.0.3/Angelos-0.0.3-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.0.3/Angelos-0.0.3-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.0.3/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [#1](https://github.com/FernaandoJr/angelos/pull/1)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.0.2...v0.0.3)

## v0.0.2

### Linux support, searchable settings, and Unicode input

Angelos comes to Linux x64 and makes it easier to find a conversation, check an account's quota, and delegate work from a running agent.

#### New in this release

- **Linux x64 support.** Angelos finds `codex` on your PATH, opens your configured shell in the integrated terminal, and stores profiles, conversations, and logs in the standard Linux data directory.
- **Searchable settings.** Manage provider accounts, startup behavior, appearance, terminal preferences, notifications, and diagnostics in one place. Settings search matches terms with or without accents.
- **Per-account Codex usage.** Open the compact status bar to see each account's limit windows and reset times. Switch between percentages used and remaining, and see token counts for the active conversation.
- **Conversation search.** Search by title, account, or conversation ID and reopen a conversation with the account that started it.
- **Asynchronous MCP delegation.** Agents can queue work, check its status, retrieve the result, or cancel before the request is sent. Agents can also send a request and wait for the answer.
- **Notifications.** Choose whether to receive alerts for completed or failed delegations and pending Codex approvals.

#### Bug fixes

- **Windows keyboard input.** The terminal now uses native Windows text input and forwards it as UTF-8. This fixes missing `/` and `?` on ABNT2 keyboards and preserves accented letters, symbols, emoji, and other Unicode characters.
- **Switching conversations in an open profile.** Selecting the current conversation reuses its session. Angelos coordinates the session handoff when you open a different conversation and prompts you to retry after an active turn finishes.
- **Delegation queue cleanup.** Cancelled or failed requests release their place in the queue so the next request can proceed.
- **Usage and session restore.** Rate limits stay with their account, token counts stay with their conversation, and partial updates preserve known limit windows. A newly opened conversation preserves the previous restore point until Codex saves its history.

#### Changed

- Select PowerShell or Command Prompt for standalone terminals on Windows. Font size changes apply to terminals that are already open.
- Choose whether to restore unpinned agent tabs at startup. Pinned agent tabs reopen automatically.
- Check the Codex CLI version, login status, and agent discovery from provider settings.
- Follow MCP requests in the diagnostic logs from the sending profile to the destination and outcome.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.0.2/Angelos-0.0.2-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.0.2/Angelos-0.0.2-Windows-x64.zip) · [Linux x64 archive](https://github.com/FernaandoJr/angelos/releases/download/v0.0.2/Angelos-0.0.2-Linux-x64.tar.gz) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.0.2/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [4401145](https://github.com/FernaandoJr/angelos/commit/4401145f01be3ada0f7260a934c1952d1033c8f5)

[Full changelog](https://github.com/FernaandoJr/angelos/compare/v0.0.1...v0.0.2)

## v0.0.1

### Run Codex profiles in one Windows workspace

The first Angelos release brings Codex profiles and their conversations together in a native Windows desktop app.

#### New in this release

- Open Codex through the integrated workspace and keep each profile's conversations separate.
- Install Angelos on Windows x64 or run the portable ZIP. Install the Codex CLI separately and make sure it is on PATH.

#### Downloads

[Windows x64 installer](https://github.com/FernaandoJr/angelos/releases/download/v0.0.1/Angelos-0.0.1-Setup.exe) · [Windows x64 portable ZIP](https://github.com/FernaandoJr/angelos/releases/download/v0.0.1/Angelos-0.0.1-Windows-x64.zip) · [SHA-256 checksums](https://github.com/FernaandoJr/angelos/releases/download/v0.0.1/SHA256SUMS.txt)

#### Credits

- @FernaandoJr · [0d88b9d](https://github.com/FernaandoJr/angelos/commit/0d88b9d8a3a688d1aa1e428461138ae95004074f)

[Commit history](https://github.com/FernaandoJr/angelos/commits/v0.0.1)

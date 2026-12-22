# Contributing to Angelos

Angelos is a Rust and GPUI desktop app that runs coding agents with separate profiles and conversations. You can contribute code, tests, documentation, and bug reports. Project interactions follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Branches and pull requests

Development takes place on `dev`. Open contribution PRs against `dev`. Maintainers use a release PR to merge `dev` into `main`.

1. Fork the project on GitHub and clone your fork.
2. Add `https://github.com/FernaandoJr/angelos.git` as the `upstream` remote, fetch it, and create a branch from `upstream/dev`.
3. Make your changes, run the tests, and push your branch to your fork.
4. Open a PR against `FernaandoJr/angelos:dev`. Explain what changed, how you verified it, and which platforms you tested. For UI changes, include a screenshot that uses test data.

```sh
git remote add upstream https://github.com/FernaandoJr/angelos.git
git fetch upstream
git switch -c my-change upstream/dev
```

Write project documentation, PR descriptions, and release notes in English.

## Commit messages

Use [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) for commit subjects. Write a short, imperative summary in English using `type(scope): summary` or `type: summary`. The scope is optional. Use it to identify the affected area when it helps.

| Type | Use for | Example |
| --- | --- | --- |
| `feat` | New capabilities | `feat(updates): check for stable releases at startup` |
| `fix` | Corrections to existing behavior | `fix(terminal): preserve Unicode keyboard input` |
| `docs` | Documentation | `docs: describe the contribution workflow` |
| `chore` | Routine maintenance | `chore(deps): update Cargo dependencies` |
| `ci` | GitHub Actions and other CI changes | `ci(release): package only on version tags` |
| `build` | Build or packaging changes | `build(linux): include the desktop launcher` |
| `refactor` | Internal restructuring | `refactor(mcp): simplify delegation state handling` |
| `perf` | Performance improvements | `perf(terminal): skip unchanged grid rows` |
| `test` | Test coverage and fixtures | `test(updates): cover prerelease filtering` |
| `style` | Source formatting | `style: format workspace imports` |
| `revert` | Reverting an earlier change | `revert: restore the previous terminal theme` |

For a breaking change, add `!` before the colon or include a `BREAKING CHANGE:` footer. Explain what callers or users need to change.

## Local development

- **Windows x64** — Install Rust 1.100.1 and Visual Studio Build Tools with C++ support. Run the commands from a Developer PowerShell. Install Inno Setup if you need to build the installer.
- **Linux x64** — Install Rust 1.100.1 and the build dependencies listed in the [README](README.md#linux-packaging). Run the app in a graphical session with Vulkan support.
- **Provider testing** — See the [provider qualification log](docs/provider-ecosystem.md#native-qualification-log) for tested Windows and Linux CLI versions, fixture commands, and which checks require a real account.
- **Codex** — Install the Codex CLI and make sure `codex` is on your PATH if you are testing login, conversations, or delegation. Use test profiles. Each agent gets its own `CODEX_HOME`.

From the repository root:

```sh
rustup toolchain install 1.100.1 --profile minimal
cargo +1.100.1 test --locked
cargo +1.100.1 run --locked
```

If your change affects distribution, use the packaging commands for [Windows](README.md#windows-packaging) and [Linux](README.md#linux-packaging). Include `Cargo.lock` updates when you intentionally change dependencies.

For subsystem regression checks, isolated desktop runs, and log troubleshooting, see the [development playbook](docs/development-playbook.md). Automated contributors should also read [AGENTS.md](AGENTS.md).

## Code map

| Area | Files |
| --- | --- |
| GPUI interface, settings, and theme | [ui.rs](src/ui.rs), [settings.rs](src/settings.rs), [theme.rs](src/theme.rs) |
| Tabs, profiles, and persistence | [workspace.rs](src/workspace.rs), [accounts.rs](src/accounts.rs), [platform.rs](src/platform.rs) |
| Codex sessions and conversations | [live.rs](src/live.rs), [history.rs](src/live/history.rs) |
| Agent delegation and diagnostics | [mcp.rs](src/mcp.rs), [delegations.rs](src/delegations.rs), [diagnostics.rs](src/diagnostics.rs) |
| Usage limits and update checks | [usage.rs](src/usage.rs), [usage_ui.rs](src/usage_ui.rs), [updates.rs](src/updates.rs) |
| Integrated terminal | [vendor/gpui-terminal](vendor/gpui-terminal) |

Reuse existing components and keep each PR focused. Add a regression test when the existing suite misses the behavior you are fixing. For changes to the terminal, profiles, sessions, or MCP, exercise the affected workflow with test data. For shared behavior, document what you verified on Windows and Linux.

For user-facing changes, add an entry under `Unreleased` in the [changelog](CHANGELOG.md). Version bumps and tags are part of the release process. See the [README](README.md#releasing) for the current release workflow.

Credit each change in the release notes using the contributor's GitHub handle
and the pull request that delivered it, for example `by @contributor in #123`.
For changes committed directly to `dev`, credit the commit author and link the
release pull request.

## Reporting bugs

Open an [issue](https://github.com/FernaandoJr/angelos/issues/new) with your Angelos version, operating system, steps to reproduce, expected behavior, and actual behavior. If logs would help, look for the event near the time of the failure in `%LOCALAPPDATA%/Angelos/logs` on Windows or `$XDG_DATA_HOME/angelos/logs` on Linux, which defaults to `~/.local/share/angelos/logs`.

Share only the relevant log excerpt. Remove credentials, tokens, account details, private conversation content, and paths that identify people. Use the private channel in the [Code of Conduct](CODE_OF_CONDUCT.md) for conduct reports.

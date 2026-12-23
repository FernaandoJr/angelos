# Angelos

![Angelos banner with three connected agent terminals](assets/angelos-banner.svg)

**A native desktop workspace for coding agents, their accounts, and the repositories they work on.**

[Download](https://github.com/FernaandoJr/angelos/releases/latest) · [Quick start](#quick-start) · [Providers](#providers) · [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md)

Angelos runs the coding-agent CLIs you already use in one desktop app. Connect each profile through its provider’s sign-in, open an agent in a repository or Git worktree, and return to the same conversation later. Agents can delegate through the built-in Angelos MCP server. Start with whichever agent fits the task.

## Download

| Platform | Package |
| --- | --- |
| **Windows x64** | Run the installer ending in `-Setup.exe`, or extract the portable `-Windows-x64.zip` and launch `angelos.exe`. |
| **Linux x86-64** | Extract `-Linux-x64.tar.gz` and run `./angelos` from a graphical session. The package is built on Ubuntu 24.04 and requires Vulkan support, Fontconfig, and XKB. |

Get the packages and `SHA256SUMS.txt` from the [latest GitHub release](https://github.com/FernaandoJr/angelos/releases/latest).

## Quick start

1. Install a supported provider’s CLI and make it available on your PATH. For supported installations, you can start the installer from **Settings → Providers**.
2. In **Settings → Providers**, add a named profile and complete the provider’s browser sign-in where offered. For OpenCode, use its native `/connect` flow.
3. Use **+** in the sidebar to add any local folder. Chats and terminals can use the selected directory directly. Git projects also support source control and worktrees.
4. Open an agent tab using the profile you added. Pick your model in the provider terminal and start a conversation.

### Try agent-to-agent delegation

Open two signed-in Codex profiles in your workspace. Give the second profile a distinct name such as `reviewer`. In the first agent’s terminal, try the following prompt.

> Use Angelos MCP to ask the open reviewer agent to read the README and suggest one missing setup step. Wait for its reply and summarize it here.

Switch to the reviewer’s tab to see the request and reply in its open conversation. The provider table below shows which integrations can receive work this way.

## What you can do

| Workflow | In Angelos |
| --- | --- |
| **Use multiple accounts** | Create separate local profiles for the same provider and choose which account runs each agent. The provider determines the quota and subscription attached to that account. |
| **Keep your place** | Resume saved conversations in their workspace and see which agent is working or has finished. |
| **Work in parallel** | Create Git worktrees, open terminals alongside agent tabs, and inspect file changes in the Git panel. |
| **Track usage** | See provider-reported quotas and reset times where available. Conversation token counts are reported separately when supported. |
| **Customize the workspace** | Choose from ten interface languages and adjust the terminal font, terminal zoom, and interface zoom. |

## Providers

| CLI | Sends via Angelos MCP | Receives in an open conversation | Reported usage |
| --- | --- | --- | --- |
| **OpenAI Codex** | Yes | Yes | Account quota and conversation tokens |
| **Claude Code** | Yes | — | — |
| **OpenCode** | Yes | Yes | Selected conversation tokens |
| **Grok Build** | Yes | — | Account quota |
| **GitHub Copilot CLI** | Yes | — | Open conversation tokens |
| **Google Antigravity** | Preview | — | — |

**Verified on Windows with Grok Build 2.0.15.** A signed-in Grok Build account completed browser sign-in, sent a prompt and received a reply, resumed a saved conversation after restarting the CLI connection, and reported its account quota. Native Angelos MCP discovery also passed. See the [validation details](docs/provider-ecosystem.md#native-qualification-log).

See the [provider capability matrix](docs/provider-ecosystem.md#preview-capabilities-in-angelos) for login and resume details, tested CLI versions, and pending validation. Independent quotas depend on accounts with separately metered allowances from the provider.

## Build from source

Angelos is written in Rust and uses GPUI for its desktop interface. Install the platform dependencies listed below. Run these commands from the repository root.

```sh
rustup toolchain install 1.100.1 --profile minimal
cargo +1.100.1 run --locked
```

### Windows packaging

Use Windows x64 with Visual Studio Build Tools with C++ support and Inno Setup 6. Run from a Developer PowerShell.

```powershell
$env:RUSTUP_TOOLCHAIN = '1.100.1'
./scripts/package-windows.ps1 -Iscc 'C:/path/to/ISCC.exe'
```

The script runs tests and writes the installer, portable ZIP, and SHA-256 checksums to `target/dist/v<version>`. Installer upgrades use the same application ID. Provider profiles and history are stored under `%LOCALAPPDATA%/Angelos/accounts`.

### Linux packaging

On Ubuntu 24.04 x86-64, install the build dependencies and run the packaging script.

```bash
sudo apt-get install build-essential pkg-config libasound2-dev libfontconfig1-dev libfreetype6-dev libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libssl-dev libwayland-dev
RUSTUP_TOOLCHAIN=1.100.1 bash scripts/package-linux.sh
```

Angelos stores profiles and logs under `$XDG_DATA_HOME/angelos`, which defaults to `~/.local/share/angelos`.

### Releasing

Merge the release PR into `main`, then push a `v<version>` tag matching `Cargo.toml` on the release commit. The tag triggers the Windows and Linux release workflow. After both builds pass, the workflow creates a draft release with the installer, portable packages, and checksums.

Write the release notes in [CHANGELOG.md](CHANGELOG.md) before tagging. The packaging workflow uses that entry as the GitHub draft body. Follow the [release notes guide](docs/release-notes.md) for titles, scope, downloads, and contributor credit.

## Contributing

Read the [contribution guide](CONTRIBUTING.md) for setup, tests, and pull requests against `dev`. Use the [issue tracker](https://github.com/FernaandoJr/angelos/issues) for bug reports and feature ideas. See the [Code of Conduct](CODE_OF_CONDUCT.md) for community and reporting guidelines.

## License

Angelos is available under the [MIT License](LICENSE).

# Working on Angelos

Angelos is a Rust and GPUI desktop app for running agents with separate local profiles and conversations. Read [CONTRIBUTING.md](CONTRIBUTING.md) for setup and the contribution workflow. Use the [development playbook](docs/development-playbook.md) for subsystem boundaries, regression checks, and diagnostics.

## Before changing code

- Read the working tree and current branch. Development targets `dev`. Preserve unrelated edits and existing data. In the maintainer workspace, push validated commits to `origin/dev` after committing. Use the fork workflow in CONTRIBUTING.md when working from a fork.
- Trace the normal entry point from the UI, CLI, or MCP tool through to persistence and back to the visible result. For bugs, reproduce the issue with a temporary fixture or inspect the relevant log events.
- Reuse the existing GPUI components, theme, and state transitions. Keep Git and provider I/O off the UI thread. After an async operation, confirm the destination is still current before applying its result.
- Write project documentation, PR descriptions, commit subjects, and release notes in English. Use Conventional Commits.

## Rust changes and reviews

- Apply [Rust Skills](https://github.com/leonardomso/rust-skills) to every Rust implementation, Cargo configuration change, and pull request review. Read the installed `rust-skills/SKILL.md` from the agent's skills directory and the rule files relevant to the affected code. If the skill is unavailable locally, read the upstream files at revision `0e94a9e517cb2539bfd30694f5d785f610c27374`.
- Use the rules to review ownership, error paths, concurrency, public interfaces, and test coverage where applicable. Record relevant rule IDs and any consequential trade-offs in the PR or review.
- Measure representative workloads before claiming performance improvements. Report the baseline, fixture, build profile, and measured scope.

## Behavior to preserve

- A conversation belongs to its profile and workspace. Resume the saved conversation and verify the expected thread before sending a delegated turn. An agent's usage belongs to its own profile. There is no global primary agent.
- Keep profile authentication isolated. Use the CLI account context selected by the user. Keep provider differences near the provider boundary. See [issue #5](https://github.com/FernaandoJr/angelos/issues/5) before generalizing provider code.
- Revalidate the checkout and preview before destructive Git operations. Preserve branches and conversation history by default when archiving.
- The normal desktop has one window per user session. Use `--preview` or `--preview-name` to show a local build alongside the normal desktop. Rebuild and restart the local preview when asked to show a desktop change. The terminal supports Windows ABNT2 and AltGr, along with Linux keyboard input.

## Verification

Run `cargo test --locked` for code changes, or start with the affected test while iterating. Run `cargo build --locked` before launching a desktop preview. Use temporary repositories, profiles, and app data for tests. Report the platforms and workflows exercised and any manual checks that remain. Tags trigger the packaging workflow. Keep changes to tags and releases within the requested scope.

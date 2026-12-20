# Untangle decision log

Baseline: `4e823f9`, the first refactor on draft PR #37. This pass applies [untangle-codebase](https://github.com/caldoai/skills/blob/main/skills/untangle-codebase/SKILL.md) and Rust Skills `proj-mod-by-feature`, `proj-pub-super-parent`, and `anti-over-abstraction`.

## Implementation

- [x] Remove the disconnected conversation inspector, transcript adapters, and dead pagination code. Provider capability labels, live turn status, history listing, and resuming conversations continue through their existing paths.
- [x] Remove the obsolete single-worktree archive dialog. The restore action now takes the selected recovery record directly. Preserve batch archive and checkout revalidation.
- [x] Remove unreachable external editor launch and checkout helpers, the unused conversation-switch preflight, and an unused token UI panel. Preserve saved editor configuration and provider conversation isolation.
- [x] Give project management, worktree creation, archiving, checkout terminals, project preferences, profile settings, terminal controls, and Git preview their own workspace modules.
- [x] Group zoom subscriptions with zoom behavior, using one workspace-visible registration method.
- [x] Split project sidebar and provider settings rendering out of the desktop root. Separate appearance and project pages from general settings.
- [x] Move the Codex WebSocket relay into its own module. Separate Git fixtures and provider session tests from the production roots.
- [x] Remove comments that restated zoom and relay code. Keep explanations of platform behavior and state invariants.
- [x] Retire four tests for the deleted transcript and pagination path. Keep the live Claude snapshot test and verify the active snapshot registration directly.
- [x] Have independent audit passes trace callers in desktop, project/Git, and provider/MCP code.

## Source size

| File | Before | After |
| --- | ---: | ---: |
| `src/workspace.rs` | 3,747 | 1,697 |
| `src/ui.rs` | 2,641 | 1,172 |
| `src/settings.rs` | 1,964 | 1,517 |
| `src/live.rs` | 2,547 | 1,713 |
| `src/git.rs` | 1,868 | 799 |

The net reduction is **950 lines of Rust** relative to the baseline, including test changes and accounting for every new module. The largest file under `src/` is now 1,713 lines.

## Verification

- [x] Windows x64 app suite (158 passed, 12 ignored).
- [x] Linux x64 app suite under WSL (159 passed, 11 ignored).
- [x] X11 smoke with disposable data: open a terminal, send input, discover MCP tools, and stage a file in a linked checkout while leaving the primary index clean.
- [x] Verify that every first-party Rust source file under `src/` is below 2,000 lines.
- [x] Publish the changes and checklist to draft PR #37.
- [ ] Complete the previously deferred two-account acceptance test and maintainer review.

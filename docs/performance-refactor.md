# Rust quality and performance refactor

Baseline: `804b95d` (`dev` before this branch). The branch adopts Rust Skills 1.7.0 at the revision pinned in [AGENTS.md](../AGENTS.md).

## Review checklist

| Area | Review and disposition |
| --- | --- |
| Desktop, settings, Git panel | Traced workspace rendering to the Git panel and the panel callbacks. Moved its rendering into `ui/git_panel.rs`, beside its caller. Checkout and index operations still use their existing workspace methods. |
| Usage, MCP, account rotation | Traced caller-scoped usage, scheduled refreshes and rotation evaluation. Extracted the desktop polling flow, grouped its poll state, and derived readiness from active agents and saved chat bindings. Provider calls remain on the background executor. |
| Profiles, providers, conversations | Reviewed the adapter contract, auth isolation, saved thread and checkout bindings, and the session lookup used by usage sampling. These boundaries are required for correctness. The benchmark includes account lookup only and excludes provider round trips. |
| Startup, platform, localization, themes | Reviewed the desktop entry point, platform branches, bundle initialization and theme lookup. Existing caches already serve translation bundles and theme palettes. Startup, first paint and icon loading need a separate desktop trace. |
| Projects, Git, worktrees | Reviewed the branch and worktree checks, Git status/diff subprocesses, and archive revalidation. The existing real-repository tests cover those operations. Git subprocess timings were outside the benchmark scope. |
| Terminal | Followed repaint through visible grid rows and prompt styling. Prompt detection now works directly on cells and short-circuits at the first mismatch. |
| Diagnostics | Traced structured events from the provider relay and desktop to disk. Serialize before locking and write the entire newline-delimited event with one `write_all`. |
| Updates and packaging | Moved the desktop check, download, and install flow to `workspace/update_flow.rs`. Installer, process handoff, download integrity checks, and packaging continue through the existing entry points. |

## Rules applied

- `proj-mod-by-feature`, `proj-pub-super-parent` — Cohesive desktop workflows have separate modules, with internal entry points scoped to their callers.
- `own-borrow-over-clone` — The readiness set borrows account identifiers from the saved bindings and lives for one poll.
- `perf-iter-lazy` — Prompt-border recognition consumes visible cells directly.
- `perf-io-buffering` — Serialize each complete record before writing it under the lock. Each call still writes to the file immediately.
- `proj-feature-additive` — Declare the terminal's actual GPUI component dependency so standalone builds use the same link-confirmation capability as the app build.
- `perf-profile-first`, `perf-black-box-bench` — Use optimized, repeatable fixtures and report timing for each operation in isolation.

## Reproducing the measurements

Run `cargo run --locked --release --example refactor_bench`. The example runs both versions on the same synthetic inputs three times, uses a temporary directory for logs, and checks that both produce identical log bytes. The inputs are one project with 20,000 saved conversations, 64 profiles, and 0 or 8 ready agents across 500 lookups, 10,000 passes over a 160-by-60 terminal fixture, and 10,000 appends of a representative diagnostic event.

Medians from three runs on Windows x64, Intel Core i5-10400F, Rust 1.100.1, Cargo release profile:

| Isolated operation | Baseline | Refactor |
| --- | ---: | ---: |
| Account lookup, 8 ready agents | 3.361 s | 1.678 ms |
| Account lookup, 0 ready agents | 3.045 s | 39.9 µs |
| Terminal prompt borders | 537.3 ms | 5.93 ms |
| Diagnostic append | 342.5 ms | 131.7 ms |

The account workload models a long conversation history. For each project the poll now looks up each ready chat in the existing ordered map. Timer intervals and provider requests contribute separately to perceived refresh latency. The terminal fixture measures border recognition. Diagnostic timings depend on storage, file-system cache and host load. Whole-app responsiveness requires a separate desktop trace.

The three extraction points reduced `workspace.rs` from 4,205 to 3,747 lines (10.9%) and `settings.rs` from 2,225 to 1,964 (11.7%). This measures the size of those files. Most of the extracted code moved into three focused modules.

## Implementation checklist

- [x] Install Rust Skills locally and pin the upstream revision in the repository.
- [x] Document how to apply relevant Rust Skills rules to implementation and PR review.
- [x] Trace application entry points across desktop, providers, terminal, MCP, Git, and updates.
- [x] Extract the scheduling and usage polling workflow into its own workspace module.
- [x] Group refresh state and pass a typed profile snapshot to the background poll.
- [x] Derive ready accounts from active agents and existing chat bindings.
- [x] Extract the desktop check, download, and install workflow.
- [x] Move the Git panel to a module alongside its UI caller.
- [x] Read prompt borders from visible cells without building temporary strings.
- [x] Write each diagnostic record as a single newline-terminated buffer.
- [x] Declare the terminal's GPUI component dependency explicitly.
- [x] Launch a native Windows shell in the vendored PTY test fixture.

## Benchmark checklist

- [x] Record the baseline commit, toolchain, platform, and workload.
- [x] Compare readiness lookup with 20,000 saved chats and 8 active agents.
- [x] Compare readiness lookup with no active agents.
- [x] Compare prompt-border detection on a 160-by-60 terminal fixture.
- [x] Compare diagnostic append timings and check the log files byte for byte.
- [x] Provide one reproducible command and report medians for each operation.
- [ ] Capture end-to-end desktop timings for startup, first paint, and an active terminal session.

## Validation checklist

- [x] Windows x64 app suite (162 passed, 12 ignored).
- [x] Linux x64 app suite under WSL (163 passed, 11 ignored).
- [x] MCP fixture coverage for caller-scoped usage, threshold evaluation, and exact conversation routing.
- [x] Git fixture coverage for worktree identity, index isolation, and archive revalidation.
- [x] Prompt-border regression for short, malformed, and Unicode-padded rows.
- [x] Linux X11 smoke with temporary data, terminal focus, command execution, and MCP discovery.
- [ ] Full vendored terminal suite on Windows.
- [ ] Full vendored terminal suite on Linux.
- [ ] Exercise the extracted Git panel against a disposable linked checkout in the desktop.
- [ ] Compare terminal repaint with representative streaming output in a graphical session.
- [ ] Deferred rotation acceptance with two real provider accounts.

## Pull request checklist

- [ ] Publish the refactor branch and open a draft against `dev`.
- [ ] Verify the remote diff and link this checklist from the PR.
- [ ] Record the outcome of outstanding checks and document any deferred validation.
- [ ] Complete maintainer review before moving the PR out of draft.

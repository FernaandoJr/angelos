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

The account workload models a long conversation history. For each project the poll now looks up each ready chat in the existing ordered map. Timer intervals and provider requests contribute separately to perceived refresh latency. The terminal fixture measures border recognition. Diagnostic timings depend on storage, file-system cache and host load.

Exploratory desktop trace on WSL and Xvfb, with both binaries built in the Cargo debug profile and three paired starts with temporary data. The first frame metric is the first non-uniform X11 sample in the content area. Terminal output came from a local shell emitting 40 lines at 50 ms intervals.

| Desktop observation | Baseline median | Refactor median |
| --- | ---: | ---: |
| Window visible | 547.3 ms | 484.4 ms |
| First sampled frame | 730.6 ms | 595.8 ms |
| First changed terminal sample after Enter | 21.0 ms | 21.1 ms |
| Changed terminal samples during the stream | 39 | 39 |

The startup samples varied across the three runs. They establish the scope of the graphical smoke test. The stream test observed comparable repaint behavior in both builds.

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
- [x] Exercise native Windows shell output in the vendored PTY tests and keep the POSIX exit and resize fixtures on Unix.

## Benchmark checklist

- [x] Record the baseline commit, toolchain, platform, and workload.
- [x] Compare readiness lookup with 20,000 saved chats and 8 active agents.
- [x] Compare readiness lookup with no active agents.
- [x] Compare prompt-border detection on a 160-by-60 terminal fixture.
- [x] Compare diagnostic append timings and check the log files byte for byte.
- [x] Provide one reproducible command and report medians for each operation.
- [x] Compare startup, first sampled frame, and local terminal output in an exploratory X11 trace.

## Validation checklist

- [x] Windows x64 app suite (162 passed, 12 ignored).
- [x] Linux x64 app suite under WSL (163 passed, 11 ignored).
- [x] MCP fixture coverage for caller-scoped usage, threshold evaluation, and exact conversation routing.
- [x] Git fixture coverage for worktree identity, index isolation, and archive revalidation.
- [x] Prompt-border regression for short, malformed, and Unicode-padded rows.
- [x] Linux X11 smoke with temporary data, terminal focus, command execution, and MCP discovery.
- [x] Vendored terminal suite on Windows (95 passed, including native ConPTY output).
- [x] Vendored terminal suite on Linux (102 passed, including POSIX exit and resize).
- [x] Exercise the extracted Git panel in Linux X11. Stage the linked checkout's file and verify that the primary index stays clean.
- [x] Compare sampled terminal repaint while streaming a paced local shell fixture in X11.
- [ ] Deferred rotation acceptance with two real provider accounts.

The Windows fixture verifies native console output and handles the ConPTY cursor-position query. Process exit and native shell resize assertions ran on Linux.

## Pull request checklist

- [x] Publish the refactor branch and open [draft PR #37](https://github.com/FernaandoJr/angelos/pull/37) against `dev`.
- [x] Verify the remote diff and link this checklist from the PR.
- [x] Record the completed checks and the deferred two-account validation.
- [ ] Complete maintainer review before moving the PR out of draft.

See the [untangle decision log](untangle-refactor.md) for the second pass and its source-size measurements.

## Codex rollout token recovery

Baseline: `2d6cf99`. The Codex relay looks for the latest token-usage event when it opens or resumes a saved conversation. A search of the last 512 KiB can encounter long tool output and response events before it finds a token-usage event. The previous lookup checked every byte position on the intervening lines. This pass uses the existing locked `memchr` version for newline traversal and literal search, then decodes only candidate lines. The scan still picks the last valid event, and the rollout read and snapshot write follow the existing workflow.

Reproduce the comparison with `cargo test --locked --release --bin angelos benchmark_rollout_token_scan -- --ignored --nocapture`. It compares the previous search and the current search on the same synthetic Codex JSONL, with 400 lookups per sample and three samples per case. One fixture fills the scanned tail with tool output. The other appends a recent token count. The file measurement includes open, seek, and read. The benchmark ends before writing the token snapshot.

- [x] Identify the hot scan with an optimized baseline and a 512 KiB fixture.
- [x] Preserve reverse ordering, the 512 KiB read limit, and rejection of malformed or unrelated events.
- [x] Exercise the production seeding path with a valid token event followed by unrelated and truncated events.
Medians on Windows x64 with an Intel Core i5-10400F and Rust 1.100.1, release profile:

| Fixture and operation | Baseline | Optimized |
| --- | ---: | ---: |
| No token event, scan | 268.0 ms | 11.6 ms |
| No token event, read and scan | 419.4 ms | 179.5 ms |
| Recent token event, scan | 1.88 ms | 1.85 ms |
| Recent token event, read and scan | 159.0 ms | 167.4 ms |

The scan is 23.1× faster when there is no event in the tail. Including file I/O, that case is 2.34× faster. The recent-event case already short-circuits and the three samples do not establish a speedup. These measurements cover token recovery, with session launch and provider calls outside the timed region.

Rust Skills applied: `perf-profile-first`, `perf-black-box-bench`, and `perf-iter-lazy`. The dependency was already present in the lockfile and its locked version is unchanged.

- [x] Run and record the optimized-profile comparison.
- [x] Verify the locked app suites on Windows (159 passed, 13 ignored) and Linux under WSL (160 passed, 12 ignored). Run the ignored benchmark separately in release mode on Windows.

## Batch archive preview

Baseline: `d17b355`. The batch dialog and background archive counter both use `Project::archive_candidates`. The previous path read the worktree list and managed catalog to determine visibility, then rediscovered the primary repository and reread both lists for each eligible linked checkout. The preview now joins one Git worktree listing with one catalog read and canonicalizes each worktree path once for that join. Each eligible link still gets its own identity and cleanliness checks.

The final archive takes the same exclusive locks and reloads the managed record and Git state for each selected worktree. It verifies the path, branch, repository identity, reviewed HEAD, and clean working tree before removal.

Reproduce with `cargo test --locked --bin angelos benchmark_archive_preview -- --ignored --nocapture`. The fixture uses 24 real, clean managed worktrees in a temporary repository. The timer excludes fixture creation and one warm-up preview. To compare with the baseline, apply only the benchmark test to the baseline checkout. The command measures the advisory count through the same preview path used by the dialog.

Rust Skills applied: `perf-profile-first` for the before/after fixture, `perf-entry-api` to keep the first matching managed record in the index, and `own-borrow-over-clone` to borrow from the catalog until an owned preview record is needed.

Windows x64, Intel Core i5-10400F, Rust 1.100.1, Cargo test profile. Median over three runs: **11.48 s → 5.46 s** (2.10× faster, 52.5% less time). Each timed call now reads the managed catalog once and runs one primary-repository worktree listing. The previous code did each 25 times for this fixture. The elapsed result includes the remaining per-worktree Git checks.

- [x] Record the baseline using three timed previews.
- [x] Reuse a single managed catalog and Git worktree listing per preview.
- [x] Preserve the confirmation path and its fresh checks.
- [x] Record the optimized timing using the same fixture and build profile.
- [x] Run the locked test suites on Windows (159 passed, 14 ignored) and Linux under WSL (160 passed, 13 ignored). The batch regression verifies that the primary checkout, an external worktree, and a managed worktree changed after review are preserved while a clean managed worktree is archived.

### Reducing Git process overhead

Second baseline: `893f840`. The initial implementation did three separate Git discovery commands and one status command per managed worktree. Grouping discovery queries with [Git rev-parse](https://git-scm.com/docs/git-rev-parse) and running read-only previews on eight dedicated workers reduced the same Windows fixture to a 1.18 s median. A separate process probe showed diminishing returns above 12 workers and confirmed additional startup overhead from the [Git for Windows launcher](https://gitforwindows.org/git-wrapper.html). The app keeps the Git selected by the user's environment, including its configuration and launcher.

The fast path checks the linked worktree's Git file and Angelos marker before starting [Git status](https://git-scm.com/docs/git-status). It takes repository paths from the same process's [setup trace](https://git-scm.com/book/en/v2/Git-Internals-Environment-Variables) only when the diagnostic fields are complete and match the expected repository and worktree. With unsupported or ambiguous trace output, a missing marker, or user-configured setup tracing, it uses explicit Git discovery and status. Both paths check for pending Git operations and use the same porcelain options, including ignored files and submodules. The final destructive archive continues to discover and revalidate the worktree under locks using its separate checks.

The read-only work runs in the existing background task and uses one shared pool capped at 12 and at the available parallelism. The locked Rayon version was already in the dependency graph. Results keep the original Git order.

Windows x64, Intel Core i5-10400F, Git for Windows 2.55.0, Rust 1.100.1, Cargo test profile. On the same 24-worktree fixture the final samples were 511.3, 517.8, and 509.3 ms. The **511.3 ms median** is **10.7× faster** than the 5.46 s second baseline. The measurement covers advisory preview with clean worktrees. It excludes destructive execution and gives no estimate for repositories with a large tracked file tree or large submodules.

Rust Skills applied: `perf-profile-first` for subprocess measurements, `async-spawn-blocking` for keeping Git off the desktop executor, and `proj-dependency-cooldown` for using the existing locked Rayon version.

- [x] Compare grouped Git calls and different levels of concurrency.
- [x] Keep Git's authoritative status checks and explicit-discovery fallback.
- [x] Measure the final guarded fast path against the 24-worktree baseline.
- [x] Verify the locked app suites on Windows (160 passed, 14 ignored) and Linux under WSL (162 passed, 13 ignored). Separately exercise batch review and confirmation on Linux with `GIT_TRACE_SETUP=0` to force the explicit-discovery fallback.

## Full Rust Skills audit follow-up

Baseline: `4d00f6f`. Keep behavior changes and benchmarks reviewable in separate commits.

- [x] Coordinate quota snapshot writes across processes, reject invalid cached data during writes, and retain the original error.
- [x] Replace process-global PTY test environment mutation with an isolated command fixture.
- [x] Queue and coalesce durable navigation saves while synchronizing critical binding writes.
- [x] Wake idle usage polling immediately and process up to four independent profiles concurrently.
- [x] Reuse a changed Codex title index across chats within each title polling batch.
- [x] Measure the full rollout list at 1,000, 10,000, and 50,000 files. Reuse checkout matches and the header buffer within each scan.
- [x] Bound and reuse the MCP input buffer and deserialize usage arguments at the protocol boundary.
- [x] Replace the Git panel's position-dependent preview tuple with named state.
- [x] Compare terminal span preparation on Windows (400 frames, 160 × 60 cells). The median moved from 428.6 ms to 463.9 ms with a proposed contrast cache, so the cache was removed.
- [x] Add a Git parity fixture for clean and dirty worktrees across both preview paths.
- [x] Serialize diagnostic records without a dynamic JSON envelope, retaining the consumer-facing format.
- [x] Parse and validate delegation routing once, before resolving the destination.
- [x] Compare navigation writes and staging time, shared title lookups, and diagnostic envelope encoding.
- [x] Validate navigation through three graphical X11 runs that opened a terminal and immediately closed the window. Each run persisted valid workspace state and exited normally.
- [x] Measure click-to-repaint latency when alternating two open terminals in a project with 250 saved conversations.
- [x] Exercise the production polling scheduler with a pending provider and an independently completing provider. The healthy provider returns while the other is still pending. Publish Codex readings as a cohort to keep ranking inputs consistent.
- [x] Compare startup and terminal repaint in an exploratory X11 trace. The samples do not establish a repaint gain.
- [x] Normalize first-party Rust formatting in a separate commit and add pull-request CI on Windows and Linux.
- [x] Compare release compiler configurations and keep Cargo's default release profile.
- [x] Record Windows, Linux, and terminal regression results and link them from the draft PR.
- [ ] Run the previously deferred acceptance test with two authenticated provider accounts.

This pass applies `err-source-chain`, `unsafe-safety-comment`, `async-bounded-channel`, `async-watch-latest`, `async-spawn-blocking`, `perf-io-buffering`, `perf-profile-first`, and `api-parse-dont-validate`. The stable formatting check covers the application package. The vendored terminal keeps its separate formatter configuration.

Medians of three samples on Windows x64, Rust 1.100.1, Cargo test profile. Run each fixture with `cargo test --locked --bin angelos <test-name> -- --ignored --nocapture`.

| Test fixture | Baseline | Current |
| --- | ---: | ---: |
| `benchmark_shared_title_index`, 24 lookups against one changed 10,000-title index | 3.035 s | 112.4 ms |
| `benchmark_navigation_save_burst`, 64 pre-encoded snapshots, including durable write | 330.9 ms | 6.85 ms |
| `benchmark_diagnostic_envelope`, encode 10,000 records | 384.6 ms | 210.7 ms |

The title fixture measures a changed index shared by open chats. The navigation fixture stages 64 snapshots in one burst, then flushes once. Staging took a median of 118.7 µs for that burst. The navigation numbers exclude GPUI, the 35 ms coalescing interval, and actual snapshot serialization. The diagnostic fixture excludes the log write and relay, which the integration suite exercises.

### Desktop navigation

An exploratory Xvfb run on Linux under WSL compared `4d00f6f` with `e0a871b`, both debug builds, on the same display and shell. The fixture alternated between two already open terminals with distinct visible text and kept 250 disabled chat bindings on the project. Each timed sample starts at the click and ends when a sampled area of the terminal changes. Each switch also verifies the persisted active tab outside the timed region. The probe alternates the binary order over three launches per version and collects 20 switches per launch after warm-up.

| Click to sampled repaint | Baseline | Current |
| --- | ---: | ---: |
| Median | 67.49 ms | 68.89 ms |
| p95 | 113.08 ms | 89.32 ms |

The p95 was 21.0% lower in this fixture. The medians were within 1.4 ms. These measurements include X11 input and sampling overhead and vary by launch. They describe this headless Linux fixture.

### Full Codex rollout listing

Run `cargo test --locked --bin angelos benchmark_rollout_history -- --ignored --nocapture`. Baseline `d9b108e` and current use the same fixture, with three timed calls after one warm-up for each size. The files are on the WSL Linux filesystem, with half of the sessions in each of two checkouts. These are warm, checkout-filtered medians in the test profile on the same machine and Rust version.

| Rollout files | Baseline | Current | Less elapsed time |
| --- | ---: | ---: | ---: |
| 1,000 | 25.93 ms | 22.87 ms | 11.8% |
| 10,000 | 274.13 ms | 246.09 ms | 10.2% |
| 50,000 | 1,326.95 ms | 1,189.30 ms | 10.4% |

Each distinct recorded checkout path is canonicalized once per listing. The next listing reads the rollout directories again. The regression covers equivalent checkout paths, deleted directories, and newest-first order. The 50,000-file fixture still takes about 1.2 seconds with the OS file cache warm, so the scan stays on the background executor.

### Desktop terminal trace

| Exploratory X11 measurement, three paired debug runs under WSL | Baseline median | Current median |
| --- | ---: | ---: |
| Window visible | 537.2 ms | 508.5 ms |
| First sampled frame | 658.8 ms | 668.9 ms |
| First changed terminal sample after Enter | 54.6 ms | 89.7 ms |
| Changed samples during the terminal stream | 38 | 37 |

The X11 probe uses a local shell that emits 40 lines at 50 ms intervals, the same setup described in the first graphical trace. These samples are noisy and include process scheduling, focus, Xvfb and software rendering. They do not justify enabling the experimental terminal cache or making a faster repaint claim.

### Release compiler experiment

On Windows x64 with Rust 1.100.1, two builds of the same audit snapshot used `cargo build --locked --release`. The second build set `CARGO_PROFILE_RELEASE_LTO=thin` and `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1`. The default build reused compiled dependencies. Changing the profile rebuilt dependencies, so the build times describe the two observed cache states.

| Windows release measurement | Default | Thin LTO, one codegen unit |
| --- | ---: | ---: |
| Executable bytes | 50,025,984 | 45,501,440 |
| Observed build duration | 103.6 s | 885.3 s |
| First MCP ping response, median | 27.91 ms | 30.05 ms |
| First MCP ping response, p95 | 36.85 ms | 38.58 ms |

The executable was 9.0% smaller. The startup probe ran `angelos.exe agent serve` with isolated app data, sent an MCP ping via stdin and measured elapsed time from process creation to the validated JSON reply. The table uses the post-build run of 21 samples per binary, alternates the order, and discards the first pair. The default release profile stays in use. The ping includes OS process startup and diagnostics initialization and excludes graphical startup.

### Regression coverage

| Suite | Windows x64 | Linux x64 under WSL |
| --- | ---: | ---: |
| Application, desktop startup, and MCP integration | 170 passed, 18 ignored | 172 passed, 17 ignored |
| Standalone vendored terminal | 95 passed | 102 passed |

Both application suites passed the explicit-discovery batch archive fixture with `GIT_TRACE_SETUP=0`. The regular tests cover clean, dirty, and untracked worktrees and dirty submodules, cross-process quota persistence, malformed snapshot reporting, MCP framing recovery, and exact conversation routing. The terminal suites exercise native ConPTY console output and POSIX exit and resize handling. Timing fixtures are run separately.

## Next pass: verify user-facing runtime speedups

The archive preview is the measured operation with a 10.7× improvement. The same Windows fixture with 24 clean managed worktrees took 11.48 s at `d17b355`, 5.46 s at `893f840`, and 511.3 ms at `4d00f6f`. The benchmark starts after fixture setup and a warm-up and measures the work that prepares eligible rows. The surrounding dialog and confirmed Git changes have their own timings. See [batch archive preview](#batch-archive-preview).

The published `v0.8.0` source uses the earlier archive preview. The optimized preview is in [draft PR #37](https://github.com/FernaandoJr/angelos/pull/37).

The other double-digit ratios are for sharing a changed title index across 24 lookups and coalescing 64 pre-encoded navigation saves. The desktop tab-switch probe measured 113.08 ms to 89.32 ms at p95 and 67.49 ms to 68.89 ms at the median. These measurements describe the specific operations and fixtures listed above.

A Windows x64 rerun at `904bb7c` with Rust 1.100.1 in the test profile measured **788.4 ms** median for archive preview (610.2–1,222.0 ms, three samples). The historical 5.46 s baseline comes from a different run. The paired title-index fixture in this rerun went from **1.446 s to 56.4 ms**, a **25.6×** improvement for its 24 lookups.

### Measurement checklist

- [ ] Record the installed release version and commit alongside the draft head. Build paired binaries with the same Rust toolchain and release profile. Use the same Git version, dataset, and machine within each platform comparison.
- [x] Measure history opening and refresh to a correct rendered result, and tab switching to the changed frame. Record when the active tab appears on disk.
- [x] Alternate binaries and record median and p95 where practical. The exploratory Linux desktop probes used 36 history refreshes and 60 tab changes per fixture and binary.
- [x] Compare Git preview eligibility with the explicit path, including dirty files and submodules. Confirm separately and verify that changed worktrees are preserved.
- [x] Rerun the Windows archive operation at 1, 8, and 24 clean managed worktrees. The medians were 305, 314, and 597 ms, respectively. Each size used three timed calls after a warm-up.
- [ ] Capture click-to-render time for archive review on a native Windows desktop to complement the operation benchmark.

### Implementation candidates

- [x] Profile the Windows history path at 1,000, 10,000, and 50,000 rollouts, with an empty index and a warm index.
- [x] Separate history scanning from rendering and reuse unchanged rollout metadata across refreshes. Check that edited results reach the screen.
- [x] Extract tab navigation state and compare copy-on-write staging with full snapshots. Verify independent snapshots, retry, existing file compatibility, and visible tab changes with 250 and 2,000 saved bindings.
- [x] Apply Rust Skills and report speedups within their measured scope.

### Modularization and navigation results

Baseline `904bb7c`. Count physical lines in application-owned `src/**/*.rs`, including inline tests. The number of files at or above 1,000 lines fell from ten to zero.

The source grew from 79 to 107 files, including the new tests and implementation. Total physical lines increased about 2%. The root `Workspace` now owns separate navigation and history state objects, and the Codex provider depends on delegation state directly instead of reaching through the MCP protocol module.

| Original file | Before | After |
| --- | ---: | ---: |
| `settings.rs` | 1,935 | 919 |
| `workspace.rs` | 1,911 | 982 |
| `projects.rs` | 1,886 | 844 |
| `live.rs` | 1,848 | 871 |
| `ui.rs` | 1,414 | 522 |
| `git/tests.rs` | 1,248 | 766 |
| `mcp.rs` | 1,173 | 640 |
| `ui/provider_settings.rs` | 1,164 | 769 |
| `project_identity.rs` | 1,143 | 701 |
| `theme_editor.rs` | 1,096 | 691 |

- [x] Give tab history, conversation history, settings pages, profile runtime, and desktop initialization their own modules.
- [x] Separate project catalog, checkout creation, and archive workflows and move archive fixtures into their own test module.
- [x] Separate Codex delivery, profile usage, conversation history, and RPC. Move delegation state and destination revalidation to the delegation module.
- [x] Split the desktop shell, tabs, terminal views, provider dialogs, identity form, and theme library.
- [x] Use copy-on-write chat maps for navigation snapshots. A write still serializes the existing JSON structure, and changes to saved bindings still go through the confirmed write path.
- [x] Prepare normalized history text in the background, index openable bindings once per render, and resolve the latest binding again at click time.
- [x] Reject stale profile results and verify cache invalidation for added, rewritten, renamed, removed, and repaired rollout files.
- [x] Compare visual tab changes and observable save completion across 250 and 2,000 bindings.

The Windows test-profile fixture with 2,000 bindings measured **759.7 ms → 489 μs** for preparing 1,000 snapshots. The baseline fixture forces the deep copy previously performed by the normal snapshot operation. This isolates the clone and excludes paint, serialization, and disk writes. Run `cargo test --locked --bin angelos benchmark_navigation_snapshot_clone -- --ignored --nocapture`.

Linux under WSL, Xvfb with software rendering, paired debug binaries at `904bb7c` and `aa8e0f4`. Each test alternated two open terminals and gathered 60 switches per binary and fixture. The probe checks for the expected tab on disk after sampling the changed frame.

| Bindings | Paint median | Paint p95 | Save observed median | Save observed p95 |
| ---: | ---: | ---: | ---: | ---: |
| 250 | 94.57 → 93.17 ms | 137.22 → 130.74 ms | 101.34 → 94.60 ms | 142.68 → 131.16 ms |
| 2,000 | 72.46 → 69.28 ms | 116.74 → 98.98 ms | 102.88 → 91.77 ms | 161.86 → 124.12 ms |

The 2,000-binding result reduced click-to-paint p95 by 15.2% and click-to-observed-save p95 by 23.3% in this fixture. Timing includes X11 input, sampling, and scheduling.

### History refresh and first load

A profile's reader rechecks the directory and metadata on each refresh and reopens changed rollouts. It keeps the cache in memory for the desktop session. A Windows experiment reading 10,000 rollout headers compared one, two, four, and eight workers. Median elapsed times for that isolated stage were 997, 560, 347, and 248 ms. The desktop uses a separate pool capped at four workers for changed Windows files, with batches limited to 256 and serial processing for small batches. Linux uses serial reads and includes inode and change time in its cache stamp. Existing profile isolation and checkout verification remain part of the read path.

An exploratory Linux Xvfb comparison of `904bb7c` and `aa8e0f4` opened a synthetic profile with 10,000 rollouts and checked for the correct changed title in the rendered list after refresh. The first-open medians from three launches per version were 645.5 and 693.2 ms. Across 36 changed-title refreshes per version, median was 358.8 and 359.1 ms, and p95 was 644.6 and 535.0 ms. The paired probe establishes that a title edit reaches the UI and gives an exploratory tail-latency result. The clear double-digit gain is for the Windows scan with cached rollout metadata.

Windows x64, Rust 1.100.1, test profile. Run `cargo test --locked --bin angelos benchmark_rollout_history -- --ignored --nocapture`. These are the medians of three samples per size. The earlier `904bb7c` baseline was collected separately on the same fixture. In the current run, the empty-index scan and warm-index refresh ran in pairs and returned identical rows.

| Rollouts | Earlier full scan | Current empty index | Current warm index |
| ---: | ---: | ---: | ---: |
| 1,000 | 151.7 ms | 46.0 ms | 5.09 ms |
| 10,000 | 1.306 s | 448.2 ms | 49.6 ms |
| 50,000 | 6.571 s | 3.016 s | 360.7 ms |

At 50,000 files, the cold index and the subsequent refresh differed by 8.36× within the current run, and the warm result took 18.2× less time than the earlier full scan. A separate paired run before parallel first reads measured 7.008 s to 347.1 ms at this size, establishing the cache gain in isolation. The new initial scan was 2.18× faster than the earlier full-scan measurement. Here an empty index means an empty application cache with a warmed filesystem. The benchmark measures file discovery through sorted, filtered results, before GPUI display.

Rust Skills applied: `perf-profile-first`, `perf-black-box-bench`, `own-borrow-over-clone`, `async-spawn-blocking`, and `api-no-glob-reexports`. The Windows rollout pool is scoped to blocking filesystem reads and parsing with limited concurrency. The desktop work runs off the foreground executor.

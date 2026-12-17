# PR #35 engineering review

Baseline `9ed6d72` compared with `origin/dev` at `b996164`.
The starting diff adds 1,269 lines and removes 55 across 23 files.

## Review checklist

- [x] Separate Codex account operations from the generic workspace and session entry points.
- [x] Model browser authorization, confirmation, and credential publication explicitly.
- [x] Remove the periodic browser-link poll and avoid redundant Codex processes and connections.
- [x] Review the terminal and MCP handoff fences, stale turn handling, rollback, and history collisions.
- [x] Review settings, saved data, localized copy, documentation, and the native protocol fixture.
- [x] Run the Rust suite and native Codex probes on Windows and Linux.
- [x] Build and restart the Windows demonstration preview.

## Initial findings

| Finding | Impact |
| --- | --- |
| Login pending, confirmation, and publication are represented by overlapping optional fields and a separate browser status. | The UI and background jobs each infer which transitions are valid. |
| Browser authorization uses two foreground tasks and checks the channel ten times per second. | The app can wait for the link directly. |
| A reserve check can start one Codex process for identity and another for quota. Destination confirmation then opens two RPC connections. | Each switch performs extra process startup and protocol handshakes. |
| Project startup takes two optional transition targets and handles launch, recovery, and persistence in one large callback. | Invalid combinations are representable and error cleanup is repeated. |
| A fallback event can be consumed while project maintenance prevents launch. | The configured reserve can be skipped even though the quota event remains current. |
| Reauthentication picks and removes a session in separate workspace updates. | A changed or closed session can invalidate the selection. A live background session can also be mistaken for a closed tab. |
| A delegation can own a queue ticket before its accepted turn appears as active in Codex. | Checking the thread status alone can stop a session while MCP is collecting a reply. |

## Changes applied

| Area | Result |
| --- | --- |
| Account operations | [Browser sign-in](../src/workspace/codex_sign_in.rs), [project chat startup](../src/workspace/project_chat_launch.rs), and [Codex handoff](../src/live/account_handoff.rs) each have a dedicated module. Project startup takes an explicit open, move, or fallback action. Terminal construction, persistence, and recovery share one path. Failed terminal startup drops the provider process off the UI thread. |
| Browser sign-in | The state is either waiting for browser authorization, waiting for confirmation, or applying credentials. A one-shot channel delivers the authorization URL directly to the workspace. The channel uses an already-resolved dependency. The same trusted URL can be reopened while authorization is pending. |
| Profile updates | Session selection and reservation happen in the same workspace update. Reauthentication preserves sessions opened by MCP in the background and leaves requests pending while the profile is changing. A successful sign-in queues a quota refresh for the affected profile unless another refresh is already requested. |
| Reserve preflight | One app-server connection reads the reserve identity and quota. The eligibility check uses the response it received, with no cache write or reread. The destination checks identity and resumes the thread over one RPC connection. |
| Terminal relay | The relay shares one state allocation for approvals, turn status, and quota observations. Routing and diagnostics share the parsed JSON in each direction. Quota events remain available until project maintenance clears. |
| MCP coordination | The handoff checks for outstanding MCP tickets while holding the binding lock. A quota handoff gives an MCP client a bounded interval to collect the failed turn before switching. The source session stays in place if the handoff remains busy. |
| Stored history | A repeated transfer verifies an existing identical rollout in place. Divergent history still fails without overwriting the destination. Profile deletion updates affected chats and reserve references together. |
| Native fixture | The empty-home check requires the specific missing-rollout error. An unrelated thread error fails the probe. |

The process and RPC counts describe the code paths. Wall-clock latency was not
benchmarked. The core workspace shrank from 4,602 to 4,178 lines and the live
session module lost more than 250 lines. The review adds dedicated modules and
regression coverage, so the total line count is higher.

## Verification

- [x] Windows x64. `cargo test --locked -- --test-threads=4` passed with 156 tests
  and 12 ignored.
- [x] Ubuntu x64 under WSL. The same suite passed with 157 tests and 11 ignored.
- [x] Native Codex CLI 0.178.0 on both platforms. The cross-profile probe
  confirmed the missing-rollout error, the same thread and checkout after
  copying its rollout, and preservation of the source history.
- [x] Native browser authorization and cancellation on both platforms. The CLI
  returned a valid authorization URL, and cancelling left the temporary home
  unauthenticated.
- [x] Regression coverage for outstanding MCP tickets, expired or exhausted
  reserve windows, and a same-size rollout with divergent contents.
- [x] `cargo build --locked` on Windows and `git diff --check`.

## Manual acceptance

- [x] Windows live fallback with two authenticated Codex profiles. The source
  reached 100% after a successful turn. After rebuilding and reopening the
  preview, the reserve resumed the original thread and worktree and answered
  a follow-up sent through MCP.
- [ ] Review browser OAuth and independently verify the provider quota delta
  for the follow-up turn.
- [ ] Interactive desktop verification of login, cancellation, and account fallback.

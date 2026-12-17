# PR #35 engineering review

Baseline `9ed6d72` compared with `origin/dev` at `b996164`.
The starting diff adds 1,269 lines and removes 55 across 23 files.

## Review checklist

- [ ] Separate Codex account operations from the generic workspace and session entry points.
- [ ] Model browser authorization, confirmation, and credential publication explicitly.
- [ ] Remove the periodic browser-link poll and avoid redundant Codex processes and connections.
- [ ] Review the terminal and MCP handoff fences, stale turn handling, rollback, and history collisions.
- [ ] Review settings, saved data, localized copy, documentation, and the native protocol fixture.
- [ ] Run the Rust suite and native Codex probes on Windows and Linux.
- [ ] Build and restart the Windows demonstration preview.

## Initial findings

| Finding | Impact |
| --- | --- |
| Login pending, confirmation, and publication are represented by overlapping optional fields and a separate browser status. | The UI and background jobs each infer which transitions are valid. |
| Browser authorization uses two foreground tasks and checks the channel ten times per second. | The app can wait for the link directly. |
| A reserve check can start one Codex process for identity and another for quota. Destination confirmation then opens two RPC connections. | Each switch performs extra process startup and protocol handshakes. |
| Project startup takes two optional transition targets and handles launch, recovery, and persistence in one large callback. | Invalid combinations are representable and error cleanup is repeated. |
| A fallback event can be consumed while project maintenance prevents launch. | The configured reserve can be skipped even though the quota event remains current. |
| Reauthentication scans the project chats and removes the selected session in separate workspace updates. | A changed or closed session can invalidate the selection between updates. |

## Manual acceptance

- [ ] Browser OAuth and quota attribution with two authorized Codex test accounts.
- [ ] Interactive desktop verification of login, cancellation, and account fallback.

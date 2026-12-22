# Automatic Codex account rotation

This work extends [PR #35](https://github.com/FernaandoJr/angelos/pull/35).
Each project chat keeps its own account, conversation, and worktree. The
provider policy determines when a chat may move and which profiles it may use.

## Configure the policy

1. In **Settings → Providers → Codex**, enable **Automatic account rotation**.
2. Add the participating profiles to the queue. Use **Move up** to order them.
   Pause a profile to keep its place while excluding it from rotation.
3. Select queue order, most quota remaining, or nearest reset.
4. Select the quota window and choose exhaustion or a percentage. For a
   percentage, choose used or remaining quota, type a value from 1 to 99 and
   press Enter or leave the field to save it.
5. In a chat's menu, inherit the provider policy, turn it off, or keep a
   designated one-time reserve. Existing explicit reserves keep their
   exhaustion-only behavior.

The profile currently bound to a chat and its possible destinations must be
in the enabled queue when it inherits the policy. Queue order breaks ties.
Most quota remaining uses the smallest remaining percentage across the
account's reported windows. Nearest reset uses a future reset in the selected
window among profiles with available quota. An alternative that already meets
the selected threshold is excluded. The handoff rechecks destination quota,
identity, thread, and worktree. If quota interrupted the last turn, the last
completed turn left plan steps open, or the thread has an active Codex goal,
Angelos submits one continuation prompt after saving the destination binding
and confirming that its thread is idle. The prompt asks Codex to continue from
the current state and preserve completed work. It includes the objective when a
Codex goal is active. A chat with no pending work opens ready for input.

## MCP verification

Use `get_usage` with `refresh: false` for the existing cache-only report.
With refresh enabled, participating Codex profiles fetch current quota even
when the cache is fresh. An open profile asks the desktop to evaluate in the
same MCP call. The response preserves `profiles` and may add a `rotation`
array with per-chat outcomes such as `below_threshold`, `waiting_for_turn`,
`switch_started`, or `no_eligible_account`. A desktop acknowledgment of a
started switch precedes completion of the new session. Provider notifications
and turn completion can also initiate evaluation without an MCP call.

## Implementation checklist

- [x] Persist the provider policy and ordered, pausable profile queue.
- [x] Support exhaustion, used or remaining percentage, and window selection.
- [x] Rank eligible profiles by queue order, remaining quota, or reset.
- [x] Reuse the typed quota snapshots used by the desktop and MCP.
- [x] Evaluate refreshed MCP usage through a desktop request and reply.
- [x] Trigger evaluation from provider notifications and completed turns.
- [x] Preserve one-time reserves and expose per-chat policy inheritance and opt-out.
- [x] Reuse the same-thread handoff and recheck policy before saving the new binding.
- [x] Continue pending work once on the validated destination session.

## Validation checklist

- [x] Unit coverage for the 26% to 25% boundary, both percentage bases,
  stale or expired readings, and the selected window.
- [x] Unit coverage for ranking, stable ties, queue wraparound, pause, and
  disabled policy.
- [x] Fixture coverage for the MCP cache-only report, a forced fresh reading
  crossing the threshold, and the same-call desktop acknowledgment.
- [x] Windows x64. `cargo test --locked -- --test-threads=4` passed with 162
  tests and 12 ignored.
- [x] Ubuntu x64 under WSL. The same suite passed with 163 tests and 11 ignored.
- [x] Built with `cargo build --locked` and opened the Windows demonstration preview.
- [x] Windows x64, authenticated Codex with GPT-6 Luna. The desktop used a real
  reading of 90% remaining to trigger the 90% five-hour threshold. One
  continuation turn used the active goal and completed on the destination in
  the same chat, thread, and worktree. A separate fixture at 89% also verified
  that restarting restored the destination without another continuation.
- [ ] Exercise two concurrent MCP calls against one active desktop chat and
  verify that there is one handoff.
- [ ] With two authenticated profiles and the desktop continuously open, call
  `get_usage` at the threshold and verify the same thread and worktree on the
  destination. Confirm that the next completed turn uses that profile.
- [ ] Validate the settings interactions and unavailable-reserve feedback by
  hand on Windows and Linux.

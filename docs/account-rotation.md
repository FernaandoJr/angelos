# Automatic Codex account rotation

In **Settings → Providers → Codex**, enable **Automatic account rotation**.
One setting applies to every eligible Codex profile.

Choose **Most quota remaining** or **Nearest reset**. Both use the five-hour
window. For ties, use the other quota criterion, then the stable profile ID.
The weekly reading remains visible in usage.

Under **Switch when**, choose exhaustion or a percentage of used or remaining
quota. Enter a percentage from 1 to 99 and press Enter or leave the field.
A destination needs a fresh, unexpired five-hour reading above the threshold.

Existing policies keep their enabled state and threshold. Queue order migrates
to **Most quota remaining**. Queue membership, pauses, per-chat overrides and
old window selections are retired. Existing chats keep their bindings, worktrees
and histories until a successful handoff.

The handoff checks the account, saved thread, and checkout before replacing the
session in the same chat. If the previous turn hit the quota limit, a plan has
unfinished steps, or a Codex goal is active, Angelos sends one message:

> Continue where you left off. Retry with the same models you were using, including for subagents.

## MCP verification

Call `get_usage` with `refresh: true` for fresh readings and per-chat outcomes such
as `below_threshold`, `waiting_for_turn`, `switch_started`, or `no_eligible_account`.
The desktop acknowledges the start before saving the destination binding.
Set `refresh: false` for the cache-only report.

## Recovery criteria

A destination requires usable quota. The five-hour reading determines when
to switch and how to rank eligible reserves. A known active weekly exhaustion
can exclude a destination. A successful switch keeps the same chat, native
thread, and checkout. Continuation acceptance and completion of the user's
task are separate outcomes.

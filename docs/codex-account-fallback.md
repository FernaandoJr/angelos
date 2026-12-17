# Automatic Codex account fallback

Angelos binds a project chat to a profile, checkout, and provider thread. Account
fallback should move only the affected chat to a user-authorized Codex profile
after the current turn ends and Codex reports a usage-limit failure or a fresh
quota snapshot confirms that an active window is exhausted.

## Resume qualification

Run the native protocol probe from the repository root with Python 3.10 or later,
Git, and the Codex CLI on PATH.

```sh
python tests/probe_codex_cross_profile_resume.py
```

The probe creates two disposable Codex homes and a Git checkout. It uses a local
unreachable inference endpoint to make the CLI persist a fixture turn without
signing in or consuming quota. It checks that the empty destination cannot
resolve the thread, then copies the one rollout and checks that the destination
resumes the same thread and checkout without modifying the source rollout.

A separate authenticated smoke test must verify two authorized test accounts,
the destination account identity, a successful turn billed to that account,
and reopening each profile. Exercise the native protocol on Windows and Linux.

## Using the fallback

Open the project chat's actions menu and select a reserve Codex profile under
**Use a reserve once at the Codex usage limit**. The choice belongs to that chat
and clears after a successful switch. Select **Off** to remove the choice sooner.
The app resumes the same conversation in its worktree and waits for user input.

## Implementation and validation

- Qualify resume between isolated homes. Keep rollout transfer inside the Codex
  adapter, preserve the original rollout, and reject destination collisions.
- Classify confirmed quota failures from the Codex protocol. Correlate with the
  profile, thread, and finished turn. Keep permission and transport failures
  outside the quota path.
- Add a per-chat opt-in with one designated reserve profile.
  Require a valid login and current quota before selecting a reserve. Show the
  reason when no alternate can run.
- Stage the destination while preserving the saved source binding. Verify the
  profile identity, thread, checkout, and current workspace state before
  committing the change. Serialize the move with incoming MCP delegation and
  ensure stale captures cannot submit turns to the source.
- Exercise duplicate events, active turns, removed profiles, changed checkouts,
  failed startup and persistence, and concurrent MCP delegation. Verify the
  desktop retains the same chat and worktree on Windows and Linux.

The initial fallback leaves the resumed conversation ready for user input.
Automatic continuation needs a separate acceptance check for uncertain sends.

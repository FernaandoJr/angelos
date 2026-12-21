# Project chats and worktrees

## User flow

Add a repository from the sidebar and choose its provider accounts in the dialog that follows. Membership changes are saved as you select each account and can be edited later from the project menu. The sidebar lists the project's chats, and the title bar shows only that project's tabs. Changing projects restores the last active tab while existing processes continue in the background. Provider settings keep ownership of authentication and usage. The usage menu opens a matching chat in the active project when the destination is unambiguous. Conversation history opens saved project chats by their provider conversation ID. On launch, the provider resumes from its own checkpoint for that chat. The project index observes conversation IDs for history and MCP discovery.

Each chat starts in a private managed worktree created on first use. A user can explicitly bind multiple chats to one worktree. Those chats share files, branch, and Git index while keeping separate conversation histories. A checkout switch requires an idle session and a successful relaunch in the selected directory. The chat menu offers a move to an existing managed worktree, a return to the private worktree, and a separate new conversation in a chosen worktree. Codex verifies the existing thread in the destination before the app saves a move. When a provider cannot confirm a move, the app keeps the previous binding and shows the new-chat option in the same menu.

## Implementation

New managed checkout paths use a repository folder and a generated two-word name, for example `worktrees/portfolio/quiet-falcon`. Private chat branches use `angelos/quiet-falcon`. Manually created worktrees keep the branch and optional display name chosen in the form. The catalog keeps stable IDs and absolute paths for routing, retries, archive, and restore. Existing checkouts retain their stored paths and branches.

1. Persist project membership, stable chat IDs, worktree bindings, and tab descriptors in a project state store. Reuse registered repositories and provider accounts. Keep provider data and old conversations on disk.
2. Reuse the managed Git worktree catalog and activity guards. Create a branch and checkout on demand under the app data directory, or under the user's configured worktree root. Reconcile retries and missing checkouts. Archive through Git after revalidating ownership, activity, local edits, and branch state.
3. Route desktop actions using project, chat, and tab IDs. Restore the active project, tab order, and terminal working directories. Keep runtime processes keyed by chat or terminal ID. Codex allows concurrent chats for the same profile within and across projects. Each chat has its own live registration and lock, while account limits are shared. Other providers retain their own concurrency rules.
4. Bind the MCP caller to its launch context. Add project discovery, project-filtered agent discovery, individual chat lookup, and worktree discovery. Return stable destinations with project, chat, checkout, and provider thread identity. Revalidate those identities immediately before dispatch, including queued work. Keep worktree changes in the desktop UI for the first delivery.

## Verification

- State round trips, duplicate account IDs across projects, membership removal and restoration, independent tab order and active selection.
- Real Git fixtures covering independent working copies, shared edits, paths outside the original repository, retries, and refusal to archive dirty or active worktrees.
- MCP fixtures covering same-named agents, cross-project delegation, closed sessions, unsupported providers, and a destination that changes while queued.
- Native Windows and Linux previews covering project switching during an active turn, restoring tabs after restart, and verifying that messages and edits reach the expected chat and checkout.

### Delegating to a closed chat

Pass the destination `chat_id` and `open_if_closed: true` to `send_to_agent`. The desktop starts an enabled project chat in the background using its configured profile and worktree. The caller can pass `thread_id` to guard against a conversation change. The MCP waits up to 30 seconds for the session binding before dispatching the turn. The active project and tab stay in focus. Existing delegations without the option still require an open destination.

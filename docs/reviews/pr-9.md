# PR #9 review

[PR #9](https://github.com/FernaandoJr/angelos/pull/9) adds the provider registry and a managed Claude Code integration. The review started at `6e5c19c` against `dev`. [Issue #5](https://github.com/FernaandoJr/angelos/issues/5) tracks the remaining acceptance criteria.

## Findings and corrections

| Priority | Finding | Resolution |
| --- | --- | --- |
| High | Incoming Claude delegation pasted text into the embedded terminal and pressed Enter. The terminal could be showing a different conversation or accepting input for an approval. The next hook could belong to another turn. | Removed terminal injection and exposed a structured unavailable result for incoming Claude delegation. Codex still receives messages in its active conversation. Claude registers the Angelos MCP server and can delegate to Codex. |
| High | The Claude hook fallback implicitly trusted an arbitrary transcript path and used the next assistant text as a reply. Old launches could race live state. | Used Claude's lifecycle events and structured stop payloads. Isolated hook state by launch, rejected mismatched conversation events, and bounded cached activity. Confirmed completion status survives reopening a conversation. |
| High | A saved Claude ID could resume in the wrong checkout, and stale profile metadata could redirect account operations to a different directory. | Validated the transcript against the checkout before resuming. Bound the confirmed native session to its profile and checkout. Resolved each account's home from its containing directory. Removed inherited Anthropic credential, endpoint, and header overrides from managed launches. |
| Medium | CLI discovery and launch could resolve different binaries. The checkout assertion compared the wrong Windows path representation. | Used the provider's executable resolver for interactive sessions, login, and background Codex calls. Compared the normalized, canonical checkout in the regression test. |
| Medium | MCP inferred usage support from whether an agent could receive a delegation. The footer treated unsupported provider usage as Codex usage. | Queried the usage source independently, refreshed the appropriate profile context, and displayed unavailable provider data explicitly. |
| Medium | Parallel Linux tests exposed transient workspace locks after dropping a session or completing a Git operation. A child process can inherit a lock descriptor until it executes Git. | Released activity locks explicitly when their guards are dropped. Added a Unix regression test that keeps a duplicate descriptor open across the guard's drop. |
| Low | The settings search included Codex as a fixed keyword and missed Claude. | Used the registered provider names for settings search. |

## Verification

- `cargo test --locked` passed on Windows (83 unit tests and two MCP integration tests) and on three consecutive parallel runs in Ubuntu under WSL (82 unit tests and two MCP integration tests each). Coverage includes migration of legacy Codex account and workspace records, exact-thread MCP routing, rejected stale targets, isolated Claude bindings, native hook behavior, provider capabilities, and workspace lock release.
- The MCP integration fixture exercises a Claude profile delegating to a live Codex test endpoint. It checks that unsupported incoming Claude delegation and stale destination IDs leave the destination untouched.
- The native Claude Code 2.1.346 smoke test passed on Windows and Ubuntu. It used a disposable data root and two managed profile directories. Each profile returned its own structured logged-out status, started a conversation in a path containing spaces, called the Angelos MCP tool through a loopback model fixture, recorded the answer from the native hook, and resumed with the same session ID and profile credential.
- The Ubuntu desktop smoke test built Angelos with `cargo build --locked` and used the settings search for Claude Code to open the Providers screen under Xvfb with disposable app data.

## Remaining acceptance checks

- Complete browser sign-in with two real Claude accounts on each supported platform and verify isolated subscriptions. The native smoke test uses loopback responses and fixture credentials.
- Validate inbound Claude delegation through a supported provider transport, with a response correlated to the requested session and turn. [Claude Code Channels](https://code.claude.com/docs/en/channels-reference) is in preview and subject to the provider's enablement requirements.
- Track the system-default account row, a dedicated Claude history picker, provider-reported Claude usage, and provider localization in issue #5. The Claude CLI provides its native history commands.

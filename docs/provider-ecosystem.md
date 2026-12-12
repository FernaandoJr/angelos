# Provider ecosystem rollout

Research snapshot: 2026-12-12. Implementation base: PR #9 at `55d0ccc`. The supported desktop targets are native Windows and Linux. WSL is a distinct runtime with its own executable, configuration, and account context.

## Product contract

Store the agent CLI, its runtime, its account profile, and its selected model separately. For example, OpenCode can run a DeepSeek model against a hosted endpoint or a local model through Ollama. Those are different account and billing routes in one CLI. An Angelos-managed profile must prove which account pays for a turn before it can be described as independently metered.

Use the installed CLI's official sign-in for subscriptions. Keep key-based and local endpoints explicit and optional. Distinguish per-user, per-plan, organization, API-key, shared, and unknown limits. Use official provider observations for quota and a separate stream for per-conversation tokens. Tokens alone cannot establish the account's remaining allowance.

The native PTY remains available for interactive use. An ACP or provider-protocol session is a separate launch mode unless the vendor documents that the TUI can attach to the same live session and the adapter proves it. Reopening a transcript, starting a headless process with the same conversation ID, and adding a turn to an open TUI are three different guarantees.

## Candidate catalog

These entries describe published interfaces and integration hypotheses. Each native runtime and capability requires its own smoke test before it appears as supported in Settings.

| Candidate | Integration path and validation gate |
| --- | --- |
| **OpenAI Codex** | Existing adapter, native ChatGPT login, App Server relay and account rate-limit events. Preserve working profile isolation, exact-session receiving, usage schedules, and legacy files as the regression reference. [Codex App Server](https://developers.openai.com/codex/app-server/) |
| **Anthropic Claude Code** | Native CLI and hooks in PR #9. Verify two real subscription sign-ins and credential stores. Claude can send via Angelos MCP. Incoming work needs a supported transport with turn correlation, and Channels remains a preview. [Hooks](https://code.claude.com/docs/en/hooks) · [Channels](https://code.claude.com/docs/en/channels-reference) |
| **Google Antigravity CLI** (`agy`) | First Google subscription candidate. Official ACP server over stdio. Test Windows/Linux sign-in, profile separation including the OS keyring, session IDs, prompt streaming and MCP. Treat quota and live-TUI attachment as separate research gates. [ACP](https://antigravity.google/docs/cli/acp/) · [Migration](https://antigravity.google/docs/cli/gcli-migration/) |
| **Google Gemini CLI** (`gemini`) | Separate integration for applicable enterprise and paid API users. Google moved individual free and AI Pro/Ultra access to Antigravity on June 18, 2026. Validate the target auth route before enabling Add account. [Official transition](https://developers.googleblog.com/an-important-update-transitioning-gemini-cli-to-antigravity-cli/) · [Authentication](https://github.com/google-gemini/gemini-cli/blob/main/docs/get-started/authentication.mdx) |
| **Grok Build / Cursor** | Treat unified Grok Build and legacy binaries as distinct compatibility targets. Prefer a verified executable and channel. Avoid resolving the ambiguous `agent` alias. The unified CLI documents ACP, native Windows/Linux installation, browser/device sign-in, and headless streams with explicit session IDs. Test login storage, MCP and real account attribution. Internal subagent messaging does not establish cross-profile delivery. [Terminal overview](https://docs.grok.com/build/overview) · [Unified CLI](https://docs.grok.com/build/whats-new) · [Headless and scripting](https://docs.grok.com/build/cli/headless-scripting) |
| **OpenCode** | First multi-model candidate. Official ACP, configuration, provider catalog, and MCP documentation. Probe documented model discovery and per-profile credential/config/data roots, including workspace overrides. Verify live attachment independently. [ACP](https://opencode.ai/docs/cli/acp) · [Providers](https://opencode.ai/docs/providers/) · [Config](https://opencode.ai/docs/config) |
| **GitHub Copilot CLI** | Native GitHub sign-in and configurable CLI home. Verify OS keychain isolation, organization policy, subscription versus BYOK precedence, exact resume and structured events independently. [CLI overview](https://docs.github.com/en/copilot/how-tos/copilot-cli/use-copilot-cli/overview) · [Authentication](https://docs.github.com/en/copilot/how-tos/copilot-cli/set-up-copilot-cli/authenticate-copilot-cli) |
| **AWS Kiro CLI** | Start with documented ACP and CLI sign-in. Validate the tested engine version, account/store isolation, workspace trust and available platforms. Track Amazon Q CLI migration separately from the Kiro launch contract. [Kiro CLI commands](https://kiro.dev/docs/cli/reference/cli-commands/) |
| **Qwen Code** | Native auth and structured headless/ACP candidates. Distinguish Qwen account routes from compatible endpoints. Verify stream, deadlines and cancellation in the selected transport, since headless flags and ACP limits can differ. [Auth](https://github.com/QwenLM/qwen-code/blob/main/docs/users/configuration/auth.md) · [Headless](https://qwenlm.github.io/qwen-code-docs/en/users/features/headless/) |
| **Pi** | Validate its session persistence, structured RPC, and provider-specific sign-in in both native runtimes. [Pi](https://pi.dev/) |
| **DeepSeek, GLM/Z.ai, MiniMax, Kimi, OpenRouter, Groq, Azure, Bedrock, Vertex, Ollama, LM Studio** | Expose available models through compatible CLIs and their configuration. A provider endpoint or local inference server alone cannot supply a coding-session connector. Validate quotas at the actual billing boundary. [OpenCode providers](https://opencode.ai/docs/providers/) · [Ollama integrations](https://ollama.com/blog/launch) |

Keep an explicit backlog for additional ACP registry agents and custom installed CLIs. A custom terminal connector can accept an executable path and a typed argument list. Grant it managed profiles, MCP, history or usage only when it has a validated implementation of that capability. [ACP registry](https://agentclientprotocol.com/get-started/agents)

## Codebase audit

| Surface | Evidence in PR #9 | Migration |
| --- | --- | --- |
| Registration and detection | `src/provider/mod.rs` already has typed IDs and a registry, but exposes one executable discovery strategy and static capabilities. | Preserve typed adapters. Resolve the executable per OS, runtime and channel. Probe only documented capabilities and combine them with version, auth and active session state. Distinguish missing CLI, unsupported version, sign-in needed and unavailable features. |
| Profile setup and auth | `src/accounts.rs` carries a Codex command builder. `src/platform.rs` owns the Codex binary constant. `src/main.rs` imports positional Codex homes. `src/workspace.rs` invokes a login command and independently probes status. | Move CLI-specific command/env logic into adapters, preserve positional Codex imports explicitly as legacy, and make auth flow asynchronous with cancel, timeout, poll and retry. Persist profile ID and launcher context. Separate personal app profile from provider login. |
| Session routing and persistence | `src/workspace.rs` combines tabs, checkout selection, provider start and background jobs. Codex and Claude have separate endpoint/checkpoint formats in `src/live.rs` and `src/provider/claude*.rs`. | Own checkout guards and session identity in shared orchestration. Preserve adapter-native checkpoint formats behind the boundary. Require provider, runtime, profile, checkout, generation and provider conversation ID on launch and delivery. Keep disconnected or unknown records intact. |
| Native wire format and transcript | `src/live.rs` owns Codex WebSocket/RPC, subprocess lifecycle, title, approval and raw frame events. `src/chat.rs` decodes Codex-shaped turns, and Claude synthesizes that shape in `src/provider/claude_live.rs`. | Put wire codecs under their provider or transport. Feed typed timeline items to GPUI, including unknown event handling, pagination and terminal end states. This branch replaces shared Codex-branded copy and supplies the chat author from the selected adapter. |
| Terminal and background behavior | `vendor/gpui-terminal/src` has general key mappings. `src/provider/codex.rs` already supplies a Codex `PromptInput` profile. `src/workspace.rs` manages PTY and background tasks. | Keep raw keyboard and rendering in GPUI terminal. Keep CLI-specific paste/newline/image handling at the adapter. Queue process work off the UI thread and discard stale results after restart, checkout switch or tab closure. |
| Quotas, tokens and timers | `src/usage.rs` decodes Codex payloads and hardcodes the primary `codex` group. `src/usage_ui.rs` and `src/settings.rs` assume short and weekly windows in places. `src/automatic_window.rs` has a connector, with Codex values supplied by `src/live.rs`. | Preserve Codex usage files and MCP compatibility fields. Normalize groups, units, reset timestamps, source and freshness. Show quota widgets only for data actually reported. Allow scheduled checks only for a connector with verified account scope and window policy. |
| MCP and legacy agent CLI | `src/mcp.rs` has shared discovery/routing, but uses delegation capability as a receiver check and owns queue/cancel state. `src/accounts.rs` also exposes a legacy command path. | Document send vs receive separately, use shared routing in both entry points where applicable, preserve the MCP wire contract, and add structured reason and exact-session verification without guessing from PTY output. |
| Settings and branding | `src/ui.rs` already renders registered providers. `src/settings.rs`, `src/assets.rs`, `src/usage_ui.rs` and the account form are the shared surfaces. | Filter searchable sections by status, with account/runtime/version, verified auth mode, provider icon, model picker, independent-metering status and available features. Keep discovery candidates separate from working connectors. No Add account action until a supported path exists. |

Provider strings inside an adapter, provider-specific tests, and explicit legacy Codex migration are expected. Shared routing, terminal rendering, generic settings and billing should work when a third or fourth adapter is registered without provider-name branches.

Useful repeatable searches from the repo root:

```sh
rg -n -i 'codex|claude|CODEX_HOME|ProviderId::|rateLimitsByLimitId' src tests vendor/gpui-terminal
rg -n '300|10_080|10080|/exit|active-thread|turn/start|chat::render' src tests
rg -n 'provider|Capability|locate\(|Command::new|PtyCommand::new' src
```

## Implementation sequence

1. Freeze regression fixtures and establish provider-independent types. Model IDs are opaque and scoped to the CLI plus backend. Persist one versioned profile/workspace binding with native encounter identifiers. Introduce typed compatibility and usage data in steps, with before/after Codex fixtures for each seam.
2. Prove two first-class paths with OpenCode and Antigravity. Add a Rust ACP stdio client with version/capability negotiation, bounded frames, request correlation, ordered session updates, approval events, cancellation and cleanup. Preserve native PTY launch as its own path. Verify whether one CLI can expose the same live session to both modes before offering that feature.
3. Add Grok Build and Copilot with their independently verified launch and login contexts. Add Qwen Code and Kiro through the common transport where their advertised versions match. Follow with eligible legacy Gemini and Pi. Adopt the same acceptance criteria even where a vendor needs a native transport.
4. Ship the provider catalog UI and model selector incrementally. Start with detected CLIs checked against tested compatibility and a distinct discovery list. Add a provider-specific detail page only for authenticating, selecting an account/model and explaining supported actions. Make availability changes come from the registry and the runtime.
5. Exercise multi-provider workspaces, then promote. Keep this draft stacked on `feat/agent-providers`. After PR #9 lands in `dev`, rebase or retarget the stack based on how the parent was merged and rerun the full matrix. Release through the existing `dev` → `main` PR after review. Leave release tags to the release step.

### Settings acceptance

Group accounts by the executable they use. In each supported section, show runtime, CLI status, managed profiles and account actions. An optional system login appears as a separate row with its real scope. Put the model selector on the agent profile and report which account and backend the chosen model will use. Leave the default model selection to the CLI when the user has not chosen one. Planned integrations link to official documentation. When a connector is registered, the same ID moves from that list to the normal provider section.

## Tests and completion gates

### Native qualification log

| CLI | Windows x64 | Ubuntu x64 under WSL | Remaining evidence |
| --- | --- | --- | --- |
| OpenCode 1.19.6 | ACP v1 initializes and keeps separate session stores. The Angelos adapter reopens the recorded session and rejects an ID from another profile. The native CLI discovers the Angelos MCP server. Two prompts stream using distinct models and fixture keys against a loopback server. | Same results. An isolated Angelos desktop opened OpenCode in its own PTY using the recorded ID. | Subscription sign-in, independent billing, MCP delegation from a real model and any shared live transport. The preview uses the CLI's `/connect` flow. |
| Antigravity 1.5.30 | ACP v1 initialize with disposable profile data. Advertised OAuth personal, Gemini API key and Agent Platform auth. | Same results. | Session behavior after authentication, OS keyring scope, account billing and MCP transport. |
| Grok Build 2.0.15 | Official release SHA-256 and Windows signature matched. One real account signed in through the official browser flow, streamed a reply through ACP, and loaded the same conversation after restarting ACP. The Angelos adapter's opt-in test confirmed saved-session resume, plan usage and native MCP discovery. | Official release SHA-256 matched. ACP v1 initialized; `session/new` returned the authentication-required error in a fresh profile. | A second subscription, authenticated Linux verification, receiving delegations in the live TUI, and optional token data. The footer uses the supplied reset date without assuming a window length. |
| GitHub Copilot CLI 1.0.125 | ACP v1 initialized and declared Copilot login, session load and session listing. | Same results. | OS keychain isolation, native subscription billing, session persistence and MCP after sign-in. |
| Gemini CLI 0.73.0 | The native Windows Node runtime initialized ACP v1 using two disposable roots. | Linux Node process launched; ACP initialization did not complete within the probe timeout. | Validate a supported production auth route, native optional dependencies and session/usage behavior. |
| Qwen Code 0.29.10 | Native Node CLI exposed ACP v1 and an API-key auth option; the one-shot initialization was successful. | Linux Node process launched; ACP initialization did not complete within the probe timeout. | Prove repeatable startup, supported subscription or API routes, session isolation and quota. |
| Pi 1.10.0 | Installed package returned its version from the native Node runtime. | Pending. | Qualify its documented structured transport and auth routes. |
| Kiro CLI 3.10.2 | The official x64 MSI is available. Runtime validation remains pending. | Vendor archive matched SHA-256 and ACP v1 initialized twice in fresh profiles. The logged-out handshake advertised Kiro sign-in and no session-load capability. | Check negotiated capabilities on an authenticated V3 session and verify the documented per-profile `KIRO_HOME` boundary. [Kiro settings](https://kiro.dev/docs/cli/reference/settings/) |

Repeat the credential-free startup probe with `python tests/probe_acp.py /absolute/path/to/agy acp`. For OpenCode, pass `--verify-session-store` before the executable to create, list, and load two independent conversations. The probes send no model prompts and cannot verify billing.

Run the adapter-level opt-in test with `ANGELOS_TEST_OPENCODE` set to the native OpenCode 1.x executable and `cargo test --locked native_launch_creates_and_reuses -- --ignored`.

With `ANGELOS_TEST_BINARY` also set to a built Angelos executable, run `cargo test --locked native_mcp_discovery -- --ignored` to verify native MCP registration. Use `python tests/probe_opencode_stream.py /absolute/path/to/opencode` to verify ordered ACP text updates and the selected model/fixture credential on both profiles without an external model account.

For Grok, exact-ID replay in a new ACP process passed. A Windows probe that opened the TUI and sent work through a second ACP process did not prove delivery to the visible terminal. Direct load returned `-32600` in the first attempt. The shared-leader attempt timed out waiting for visible output. Keep incoming Grok delegation unavailable until it reliably reaches the open conversation and correlates its response. [Grok sessions](https://docs.grok.com/build/features/sessions)

| Case | Required evidence |
| --- | --- |
| Third adapter | Register a fake CLI with its own auth and non-UUID model/session IDs. Run through real Settings rendering, profile creation, launch, resume, MCP and usage entry points. Existing registry unit fixtures alone do not exercise GPUI. |
| Discovery and runtimes | Missing CLI, unknown version, invalid version output, stale executable path, PATH alias collision, Unicode/space paths, native Windows and Linux binaries, optional WSL import. Detection never launches a different binary than session start. |
| Auth and independent usage | Two real disposable accounts per supported route. Sign into A and B in opposite orders, restart, run A with B's ambient credentials set, exercise cancel and logout of A, and measure which account consumed the request. Verify shared OS keychain and organization limits explicitly. If A and B cannot be distinguished, ship only system-profile auth for that runtime. |
| Model selection | Preserve CLI default; pick model A or B on the same backend; reject a stale/unavailable model; keep duplicate model names separated by provider; recognize a backend whose authentication is API-based or local before launching. |
| Conversation lifecycle | New/start/physical restart, resume by exact ID, repeated reopen, same branch in two worktrees, moved worktree, account rename, unknown/disconnected adapter, and crash before checkpoint. Recover the intended conversation without silently creating a replacement. |
| Streaming and cancellation | Partial JSON, Unicode split across frames, out-of-order/unknown events, stderr flood, interrupts, tool approval, CLI crash mid-turn, cancel-before-send, cancel-after-start and desktop shutdown. Assert no GPUI freeze or leftover child and that the terminal state reflects the provider. |
| MCP across providers | Smoke `list_agents`, `get_usage`, queued and synchronous delegation for confirmed transports. Assert A→B and B→A separately, concurrent jobs, duplicate IDs, stale generation, wrong checkout, closed target, busy target and failed auth. Use an explicit unavailable result when a receiver lacks a supported live transport. |
| Usage and UI | Different window lengths, shared pool, stale or absent data, token-only snapshot, key-based spend, provider-reported rate limits, multiple groups, account switching, offline retry and unsupported automatic checks. Verify identical normalized usage in MCP and the footer. |
| Performance and migrations | Run `cargo test --locked` on Windows and Linux. Add fixture-backed integration tests to default CI without credentials. Run separate opt-in vendor smoke tests with disposable repos and record version, platform and observations. Exercise ABNT2, Linux input, large output, backpressure, reopen after upgrade and unknown provider round-trip. |

Each integration needs a checked-in fixture and a platform/auth/feature record. A headless fixture can approve a parser and transport. Real sign-in, independent quota, live-session attachment and integration-specific limits require their own evidence before release.

# Angelos onboarding overhaul

## Outcome

On first launch, Angelos should feel designed from the first frame and get the user into a real workspace quickly. A brief branded entrance leads into live appearance personalization and a choice of how to start working. The final frame is the actual workspace, with a folder, terminal, or agent chat chosen by the user. Existing installations recover their previous workspace directly.

The [reference study](onboarding-reference-study.md) covers both supplied videos with timelines, visual effects, audio measurement, and the implementation implications. Arc informs the pacing and focus. Rex informs the reveal and immediate personalization. The Angelos treatment uses the existing Angelos mark, an ink-colored stage, a narrow pearlescent band in the product accent, and native controls.

The onboarding runs interactively in the existing desktop window. Rust and GPUI render the artwork, controls, and transitions in real time. The two supplied videos are visual and audio references for the team.

## User journey

| Scene | Content and primary action | Back, skip, and recovery |
| --- | --- | --- |
| Welcome | Animated Angelos mark, one line of copy such as “A workspace for your agents”, and **Get started**. Optional **Preview sound** sits outside the primary path. Keep native minimize and close available. | **Skip setup** opens the normal workspace. Closing before a checkpoint returns to a usable static welcome on next launch without a sound cue. |
| Appearance | **System**, **Light**, and **Dark**, using existing options. Show a small workspace composition with a project rail, an active tab, and a terminal color sample using shipped theme tokens. **Continue** commits the current choice. | **Back** reloads the draft during the current visit. Leaving without confirming restores the saved theme. Reopening setup starts from the saved choice. |
| Workspace | **Open a folder** invokes the system folder picker. Any readable folder can be a project. **Open a terminal** is a direct path to a usable local shell. | Picker cancellation keeps the same scene and returns focus to the button. A failed read or registration shows an inline localized error and retry. **Skip setup** remains available. |
| Agent, optional | Show providers from the registry after a folder is ready. Display observed CLI availability, **Connect an agent**, and **Open workspace**. Explicitly requested install, add profile, and sign-in use the existing actions and provider-specific UI. **Start chat** appears when the selected project and profile are ready, then invokes the normal chat launcher on click. | Users can proceed offline, with a missing CLI, or while choosing to sign in later. Success is scoped to the requested profile. Sign-in cancellation, a failed browser return, and unavailable capabilities have targeted recovery actions. |
| Handoff | Reveal and focus the actual project, chat, or shell. If skipped with no work selected, open the regular empty state and leave its shortcuts available. | If the target was removed or launch fails, keep the real workspace reachable and show its original recovery message. |

A manual **Replay welcome** entry in Settings previews the introduction and the steps. Replay has its own transient state. Existing projects, profiles, saved terminals, and active chats stay in place, and applied edits still use deliberate user actions. Routine onboarding and terminal navigation remain keyboard accessible.

### Motion storyboard

Times below are starting targets for a prototype. Drive them from a monotonic clock and the phase start, so slow frames advance to the correct phase. Keep the initial CTA and skip reachable from the first interactive frame. An activation during entry advances immediately.

| Beat | Target | Native implementation and fallback |
| --- | --- | --- |
| Light enters | 0–220 ms | A static ink base and a pre-softened accent layer move a few logical pixels and fade in. Prototype with native color fills and a compact original gradient texture if required. Scale to the client bounds with cached assets. Fixed colors in high contrast. |
| Mark resolves | 120–460 ms | Combine two opacity layers, a slightly softened mark and the existing crisp Angelos icon. Settle scale toward 1.0 with a cubic ease-out. Allocate the final layout before animation. Test the existing app icon variants at common scales. |
| Aperture reveals the welcome | 360–760 ms | Open a rounded aperture from the mark toward the canvas edges. Keep the window bounds and chrome fixed. First prototype GPUI clipping or a region-based drawing with a single background layer. If the renderer cannot do a cheap soft mask, grow a rounded surface over the color field and crossfade its edges. Keep the resulting motion direction and timing. |
| Copy and action land | 560–900 ms | Use a line-level fade and short vertical settling motion, with the CTA following the headline by about 90 ms. Paint live localized text at its final effective size with stable baselines. Keep hit targets and focus visible, including when entry finishes early. |
| Ready state | At or before 900 ms | End layout motion. Ease the remaining accent drift to rest by 1.4 s, then stop requesting frames. The user controls how long they stay here. |
| Change scene | 160–240 ms | Reserve a scrollable content column and a stable action row. Outgoing content yields focus before incoming controls can accept input. Keep one live set of controls, with the outgoing frame treated as decorative if it overlaps the entrance. |
| Live theme selection | 120–180 ms | Swap to valid resolved semantic colors immediately. Fade a decorative layer over the transition if needed. Real text, controls, and terminal samples use one resolved palette throughout to preserve contrast. Coalesce rapid input to the latest selection. |
| Hand off to workspace | 180–280 ms after target confirmation | Fade the onboarding surface and reveal the already mounted workspace. Transfer focus to the actual file/project entry, shell, or chat. Make the same operation immediate when reduced motion is on. |

Keep animation and decoration inside the existing content area. Fit the action row without clipping at 800 × 600 logical pixels when possible and provide a scroll path for smaller effective viewports. Respect the existing UI zoom and monitor scaling. Reduced motion shows the final state immediately and swaps scenes without spatial motion. Check platform settings support on Windows and Linux in the prototype and expose an explicit in-app preference. If the platform preference is unknown, choose the static fallback where the user has requested reduced motion or high contrast.

### Visual acceptance in the live preview

- **Opening composition.** The Angelos mark is the focal point. The accent light should have a broad, smooth falloff with a deliberate direction. Inspect the reveal for visible gradient bands, a hard edge around the light, flashes, or an abrupt change at the window boundary.
- **Typography and pacing.** Give the mark, headline, and primary action distinct beats. Check optical alignment, consistent spacing, stable baselines, and crisp text throughout the transition. Once settled, the screen should have a clear reading order and a single primary action.
- **Controls under the pointer and keyboard.** Hover, press, focus, and selected states should respond immediately and remain distinguishable in both color modes. Rapid theme switching should update the preview coherently, with cards, chrome, and the terminal sample reflecting the same choice.
- **Arrival in the workspace.** Carry the chosen palette and visual anchor into the real destination. Verify that the native chrome stays stable, the background never flashes between surfaces, and the target accepts input as soon as it receives focus.
- **Finish in the quiet states.** Review the idle, muted, and reduced-motion versions in the same interactive build. They need the same contrast, spacing, and clarity as the motion pass.

### Sound

Proposed cues are an original 0.7–1.0 s welcome preview, with a soft onset and small brightness change near the aperture, and an optional 0.15–0.25 s workspace confirmation with a short tail. Offer playback only after explicit consent. Keep mute available in the scene and retain the chosen preference. End or cancel cues on skip, exit, loss of focus, or audio disable. Enable only one cue at a time and leave theme changes and keyboard navigation silent. A missing endpoint or backend must leave the experience fully usable.

The first motion pass is silent and uses an injectable cue schedule. Compare a narrow cross-platform playback backend against platform adapters using Windows and Linux package builds and a no-device test. Only adopt a backend after measuring the package size and confirming required licenses and system libraries. Start auditioning around −24 LUFS integrated for the welcome cue and cap the file at −6 dBTP. Treat short-cue loudness as a starting point for speaker and headphone review. Use original sources with provenance. Keep audio work and errors off the UI thread, and play each cue at most once per accepted interaction.

## Repository integration

| Current path | What the implementation should do |
| --- | --- |
| [Desktop startup](../src/main.rs) and [workspace initialization](../src/workspace/initialization.rs) | Keep the current window and startup lifecycle. Observe account, workspace, project catalog, and session loader outcomes before deciding whether an install is fresh. The current initialization can substitute defaults or empty collections after errors. Preserve the distinction between missing data and a failed read. Explicit startup directories and restored targets take priority. |
| [Workspace shell](../src/ui.rs) and [active content](../src/ui/terminal.rs) | Mount onboarding as a first-class surface with its own focus scope and explicit precedence over the empty state only. Settings and managed dialogs can temporarily take focus and return it. Today the empty state is reached whenever `active` is absent, including after existing users close tabs. |
| [Welcome and workspace shortcuts](../src/welcome.rs) | Keep `Ctrl+N`, workspace navigation, ABNT2/AltGr handling, and the after-onboarding empty state behavior. Define the onboarding key scope independently and verify action routing when an input or terminal owns focus. |
| [Theme library](../src/theme_editor/library.rs), [theme cards](../src/settings.rs), and [theme tokens](../src/theme.rs) | Reuse cards, theme resolution, and selected theme values. Preview via a temporary appearance override. Keep it out of the persisted layout so background navigation writes cannot accidentally save it. Commit the selected preference through the normal theme path once. |
| [Project folder flow](../src/workspace/projects.rs) and [project catalog](../src/projects/catalog.rs) | Reuse `register_folder` with the native picker and background I/O. Keep the onboarding continuation explicit because the current registration also selects the project and may open the account dialog. Revalidate which scene and project own the result before applying the continuation. Source control follows the existing Git capability checks. |
| [Provider settings](../src/workspace/profile_settings.rs), [profile runtime](../src/workspace/profile_runtime.rs), and [Codex sign-in](../src/workspace/codex_sign_in.rs) | Reuse detection, capability checks, explicit install, profile creation, and native sign-in. Share provider UI pieces where they are already general. Respect the exact profile, provider, and operation tokens. |
| [Chat launch](../src/workspace/project_chat_launch.rs) and [terminal controls](../src/workspace/terminal_controls.rs) | Reuse live destinations and the persistent terminal host lifecycle. Keep chat launch, PTY allocation, and workspace restoration in their existing owners. The cinematic terminal sample uses static text and the actual terminal palette. |
| [Workspace serialization](../src/accounts.rs) and [navigation writer](../src/workspace/navigation_save.rs) | Use one versioned onboarding progress record in the existing serialized workspace layout, and the existing atomic write path. Validate a saved checkpoint on read. Keep fields additive and understand older schemas before writing. |

### State and async model

Use a small typed flow for eligibility, resumable progress, and termination. Keep the transient UI phase, request identity, animation state, focus, and preview choice on the view. Save only a schema version, checkpoint or completion/skip outcome, and preferences the user has committed through existing paths. If a registered project is needed to resume, record its existing project ID and revalidate it before use. Never put auth data, auth URLs, arbitrary first-run payloads, or an open folder picker into the checkpoint.

1. Mark a launch eligible only after the data loaders establish a fresh or already-in-progress install. Legacy data, explicit startup arguments, a restored workspace/session, and failures in state detection favor ordinary startup. Capture legacy evidence before initialization creates new files. An install with an existing empty but valid legacy layout is established too.
2. Write milestones on accepted actions such as appearance confirmation, project registration, and completion or skip. Make repeated resume or completion idempotent. When a write fails, keep the workspace accessible, show recoverable state, and retry using the ordered navigation writer. If a registered folder was saved before the checkpoint, resume from its existing catalog entry.
3. Keep native I/O on the existing async paths. For steps with callbacks, capture a flow instance ID and request generation plus the relevant project or account ID. An old response may update its underlying provider/catalog owner if still valid, but it cannot move the setup, assign focus, or begin a second operation after navigation.
4. Resolve update prompts, external workspace activation, and native dialogs at the shell boundary. Pause decorative frames while another surface owns focus and preserve checkpoint progress if an update restarts the desktop. Give existing terminal recovery priority. Re-entering the empty work area after a session closes always uses the regular empty state.
5. Localize through Fluent. Keep dynamic text in GPUI elements and the tab order aligned to the visible order. Ensure UIA and Linux accessibility exposure is verified in the prototype for the chosen controls. Keep external exits, standard window commands, and native keyboard routing available.

### Performance and artwork gates

- Benchmark the same build profile, machine/GPU, resolution, DPI, and temporary fixture before and after each motion pass. Capture cold and warm window creation to first interactive frame, input-to-paint during animation, CPU/GPU at settled idle, peak RSS, and packaged size. Report the baseline and sample counts with individual platform/backend results.
- Initial design targets for the supported test machine are 60 Hz pacing where available, foreground animation p95 frame interval within 20 ms at 60 Hz, readiness by the first paint plus input dispatch, and no scheduled animation frames after settle/skip. Judge regression against measured startup, with an initial p95 tolerance of 50 ms on matched fixtures. If a target misses, simplify the number of live layers or use the static path on the affected renderer, then measure again.
- Exercise software rendering, battery/efficiency mode where available, resize during animations, and moving between different-DPI monitors. Use cached layer resources, a bounded timeline owned by the view, and off-thread asset preparation where needed. Scope invalidation to the animated region and avoid live blur of the OS desktop.
- Review original colors and marks in both modes at several scale factors. Check text contrast at rest and intermediate frames. Avoid full-window luminance flashes and verify focus and pointer targets during scene changes. Retain asset source and licensing provenance in the implementation PR.

## Delivery and acceptance

- [x] Review both supplied video timelines and inspect the Arc track's waveform envelope and frequency content.
- [x] Trace current startup, empty workspace, theme, project, provider and terminal handlers.
- [x] Record proposed behavior, effects, integration boundaries and acceptance criteria.
- [ ] **A. Motion and identity prototype** — build a named Windows preview with original artwork, cue markers, and a static equivalent. Compare timing against the reference beats in the interactive app. Confirm feasibility on graphical Linux and collect before/after frame pacing and startup measurements.
- [ ] **B. Start, resume, and skip** — implement the first-run state, migration and checkpoint fixtures, focus routing, skip, and explicit replay. Verify the normal app session stays available beside named previews.
- [ ] **C. Live appearance and real setup** — hook up system/light/dark preview, folder/shell selection, optional provider setup, and project/chat handoff through existing operations. Exercise all rows in the matrix below.
- [ ] **D. Sound and accessibility** — listen to the reference to confirm cue character, audition original cues on speakers and headphones, validate silent behavior with endpoint loss, and review screen-reader names, contrast, and preference fallbacks.
- [ ] **E. Hardening and rollout** — review a final user-visible preview plus Windows/Linux evidence, run the existing CI matrix, exercise installed and portable packages, document the changes under Unreleased, and plan release separately.

| Case | Acceptance evidence |
| --- | --- |
| Fresh data root through every path | First interactive frame, full progression, skip from every scene, and open terminal offline. Reopen and observe normal workspace. Use named and temporary previews. |
| Upgrades from packaged baseline | Install over a fixture with legacy layouts, multiple projects/profiles, pinned tabs and an attached hosted terminal. Confirm existing startup, focus, terminals and chats resume. Cover legacy empty data roots and explicit startup directory launch. |
| Interrupted setup and failed disk writes | Restart after each accepted checkpoint. Restore last committed choice and existing project. Test malformed/unknown progress, save error, background write ordering, and repeated completion. Verify no duplicates. |
| Native picker and arbitrary folders | Plain, Git, missing Git executable, duplicate, non-ASCII, denied and removed folders. Cancel and retry. Existing Git-only worktree operations appear when applicable. |
| Provider auth and concurrency | With fixtures, simulate missing CLI, install failure, provider without a capability, cancel, expiry, stale result, Back/Skip during a request, multiple profiles, and double-submit. Conduct authorized real Codex and Claude checks with isolated profiles. |
| Theme fidelity | Verify system changes, quick alternate input, light/dark cards, preview rollback, committed persistence, terminal colors, and UI during update/restart. |
| Keyboard and screen reader | Tab/Shift+Tab, Enter/Space, Escape, Back and Skip, modal focus return, narration, high contrast, reduced motion, untranslated keys, long text, and no shortcut leaks into ABNT2/AltGr terminal input. Review English and Portuguese at minimum. |
| Native desktop and renderer | Windows at 100%, 150%, and 200% and Linux under supported X11/Wayland setups. Narrow window, resize mid-reveal, minimize/restore, monitors, app quit, menu/settings, and no-GPU or software path where supported. |
| Audio and idle | Silent defaults, deliberate opt-in, mute, device denied, endpoint loss, interrupted cue, no overlapping play, quiet idle with an open welcome, and no frame requests while hidden or after handoff. |
| Packaging and CI | Run `cargo fmt --package angelos -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked`, and corresponding WhatsApp feature checks. Build `cargo build --locked` before preview and run Windows installer/portable and Linux archive smoke checks on the final implementation head. |

Open the next named desktop preview for interactive review of the normal and reduced-motion paths. Capture functional failures and performance measurements against the same fixtures so the design and engineering reviews can use the same evidence.

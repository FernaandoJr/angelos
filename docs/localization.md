# Desktop localization

Tracks [issue #2](https://github.com/FernaandoJr/angelos/issues/2).

Migrated so far: language preference, Settings navigation, workspace welcome screen, usage popover, conversation token summary, conversation history and delegation activity, provider account controls and capability messages, repository cloning and workspace creation forms, delegation and approval notifications, appearance and terminal settings, keyboard shortcuts and diagnostics settings, update checks and notifications, project and workspace cards and menus in the sidebar, the Git panel, profile and external-app settings, project preferences and archive confirmations, existing input placeholders, agent and terminal controls, and general and history settings. Remaining dialogs, settings, and user-facing errors still need migration and review.

## Implementation plan

1. Embed native Fluent (`.ftl`) catalogs for English, Brazilian Portuguese, French, Italian, and Spanish. Use flat lower-camel-case keys, named arguments, and Fluent plural selectors. Parse each catalog once. English is the fallback catalog.
2. Introduce a persisted language preference with a system-default option. Normalize system locale identifiers, resolve supported regional variants to the corresponding catalog, and fall back to English for unsupported locales. Changes refresh rendered views and GPUI component translations without recreating the window, terminals, or agent sessions.
3. Migrate interface text by surface: shell navigation and onboarding, Settings and providers, dialogs and projects, usage and terminal controls, then notifications and validation. Keep structured errors translatable at the presentation boundary. Preserve CLI output, conversation content, paths, branch names, and external diagnostics verbatim when displayed as details.
4. Localize dates, numbers, durations, and count-dependent messages where displayed. Pass names and other dynamic data as named arguments. Include accessibility names, placeholders, empty states, and tooltip text in the audit.
5. Document catalog conventions and the process for adding a message. Keep key and named-parameter parity across catalogs. Use a default variant in each selector. Run `cargo test i18n --locked` to parse every catalog and render each message with representative arguments.

Application-owned Git failures carry a Fluent message key through the I/O boundary. The Git panel and archive review resolve the message using the current language. OS errors and Git subprocess output retain their original text. Keep the original I/O error kind whenever callers use it for control flow.

Pass numeric arguments to Fluent as numbers. The bundle uses a cached [ICU4X decimal formatter](https://docs.rs/icu_decimal/2.4.0/icu_decimal/) for the selected locale. Fluent still selects plural variants from the numeric value. Keep identifiers, paths, version strings, and provider output as text.

## Verification

- Linux desktop smoke test under Xvfb with temporary app data. Opened a shell tab, printed a marker, switched from the system English locale to French in Appearance, then returned to the shell. The translated settings and workspace labels appeared immediately. The previous output stayed visible and a second command ran in the same tab. After restarting with the same temporary app data, the desktop opened in French and the persisted language was fr.

- Linux provider-session smoke test under Xvfb with temporary data and a local CLI fixture using the normal Copilot adapter and PTY. Switched from English to French with the pinned conversation open. The tab title and sidebar changed immediately, the previous terminal output stayed visible, and the CLI echoed a new line after the switch. The provider process launched exactly once and the session ID was identical before and after. Live vendor authentication and Windows desktop interaction were outside this smoke test.
- Exercise system-default selection, unsupported locale fallback, and restart persistence for each explicit language.
- Switch languages with open tabs and a live agent. Verify that tab identity, terminal state, and provider session IDs survive.
- Review provider settings, account dialogs, workspace creation, usage, and errors in every language on Windows and Linux. Check long French labels, Brazilian Portuguese accents, and singular and plural cases.
- Audit Rust UI, dialogs, tray or notifications, component labels, and generated UI messages for hardcoded copy before closing the issue.

This branch starts from the v0.1.0 development baseline. The release tag and packaging workflow are independent of this work.

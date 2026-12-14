# Desktop localization

Tracks [issue #2](https://github.com/FernaandoJr/angelos/issues/2).

The app embeds ten Fluent catalogs and applies the selected locale to the desktop. The migrated surfaces include settings and search, project and workspace management, Git preview and archive review, profile and provider controls, updates, usage and token summaries, conversation activity, terminal controls, and their app-owned validation and errors.

Open the language selector from the language icon above the profile in the left rail. It ships 4:3 SVG flags from [flag-icons v7.8.0](https://github.com/lipis/flag-icons/tree/v7.8.0/flags/4x3). The assets and their MIT license are in `assets/flags`.

Coverage is still under review. Angelos dialogs disable the GPUI Kit close control and provide localized dismissal actions. Zoom controls use the kit's base number input with Fluent accessibility labels for both steppers. The dependency's notification close button exposes a fixed English accessibility label. Windows and Linux session smoke tests cover live switching from English to French.

## Architecture and catalog conventions

1. Embed native Fluent (`.ftl`) catalogs for English, Brazilian Portuguese, French, Italian, Spanish, Russian, German, Japanese, Simplified Chinese, and Indonesian. Use flat lower-camel-case keys, named arguments, and Fluent plural selectors where the language needs them. Parse each catalog once. English is the fallback catalog.
2. Introduce a persisted language preference with a system-default option. Normalize system locale identifiers, resolve supported regional variants to the corresponding catalog, and fall back to English for unsupported locales. Changes refresh rendered views and GPUI component translations without recreating the window, terminals, or agent sessions.
3. Migrate interface text by surface: shell navigation and onboarding, Settings and providers, dialogs and projects, usage and terminal controls, then notifications and validation. Keep structured errors translatable at the presentation boundary. Preserve CLI output, conversation content, paths, branch names, and external diagnostics verbatim when displayed as details.
4. Localize dates, numbers, durations, and count-dependent messages where displayed. Pass names and other dynamic data as named arguments. Include accessibility names, placeholders, empty states, and tooltip text in the audit.
5. Document catalog conventions and the process for adding a message. Keep key and named-parameter parity across catalogs. Use a default variant in each selector. Run `cargo test i18n --locked` to parse every catalog and render each message with representative arguments.

Application-owned Git failures carry a Fluent message key through the I/O boundary. The Git panel and archive review resolve the message using the current language. OS errors and Git subprocess output retain their original text. Keep the original I/O error kind whenever callers use it for control flow.

Pass numeric arguments to Fluent as numbers. The bundle uses a cached [ICU4X decimal formatter](https://docs.rs/icu_decimal/2.4.0/icu_decimal/) for the selected locale. Fluent still selects plural variants from the numeric value. Keep identifiers, paths, version strings, and provider output as text.

## Verification

| Issue #2 requirement | Current evidence |
| --- | --- |
| Fluent catalogs, named arguments, and plural rules | Catalog tests parse all ten resources, compare keys and argument sets, and render representative plural branches. |
| System locale and English fallback | Startup integration tests cover recognized and unsupported system locales on Linux. A catalog test exercises a missing message with a named argument. |
| Persisted language and live session continuity | Workspace persistence tests cover each preference. Native desktop smoke tests on Windows and Linux cover a live English-to-French switch and preserve the provider session. |
| Common desktop flows across locales | French settings and live conversation were inspected on Windows and Linux. The remaining provider dialogs, workspace actions, and usage layouts need broader visual coverage. |
| User-facing accessibility labels | The language selector, dialog dismissal actions, and zoom steppers use Fluent. GPUI Kit's toast close control still has a fixed English name. Its custom title-bar controls do not expose app-supplied names. |

- At commit `5c5d00e`, Windows passed 106 unit tests and six MCP integration tests. Linux via WSL passed 105 unit tests and six MCP integration tests. On Windows, Cargo used a separate artifact directory for integration tests because the desktop application was running.

- The Linux desktop executable reported invalid startup arguments in Spanish with an `es_ES.UTF-8` system locale and in English with unsupported `de_DE.UTF-8`. Both invocations used temporary app data and exited with status 1.

- At commit `077da0d`, `cargo test --locked` passed on Windows (106 unit tests and six MCP integration tests) and Linux via WSL (105 unit tests and six MCP integration tests).

- At commit `5c0c111`, the Windows desktop binary passed 107 unit tests. Linux via WSL passed 106 unit tests and six MCP integration tests. Terminal input failure notices use the selected language and keep the transport error as diagnostic detail.

- At commit `c656642`, `cargo test --locked` passed on Windows (114 tests) and Linux via WSL (113 tests). The suites include catalog key and parameter parity, representative localized usage formatting, workspace preference persistence, MCP integration, and a startup test that launches the executable with a saved preference for each locale.

- Linux desktop smoke test under Xvfb with temporary app data. Opened a shell tab, printed a marker, switched from the system English locale to French in Appearance, then returned to the shell. The translated settings and workspace labels appeared immediately. The previous output stayed visible and a second command ran in the same tab. After restarting with the same temporary app data, the desktop opened in French and the persisted language was fr.

- Linux provider-session smoke test under Xvfb with temporary data and a local CLI fixture using the normal Copilot adapter and PTY. Switched from English to French with the pinned conversation open. The tab title and sidebar changed immediately, the previous terminal output stayed visible, and the CLI echoed a new line after the switch. The provider process launched exactly once and the session ID was identical before and after. Live vendor authentication and Windows desktop interaction were outside this smoke test.
- Linux zoom smoke test under Xvfb with temporary data. The interface zoom stepper advanced from 100% to 110%, and the saved value survived a restart. After the icon rendering fix, both icons were visible and the decrement restored 100% in the interface and workspace file.
- Linux first-render smoke test under Xvfb with each saved locale. In all five launches, Appearance opened in the expected language, with readable navigation, language names, search placeholders, zoom controls, and usage preferences at the default window size.
- Linux provider smoke test under Xvfb in all five locales. Inspected provider cards with missing CLIs, then used a local CLI fixture to open the Codex add-account dialog. The heading, label, placeholder, and buttons were localized. No account was created or authenticated.
- Linux language-menu smoke test under Xvfb. The ten flags appeared beside the language names, and the Japanese and Simplified Chinese settings rendered with a CJK-capable system font.
- The desktop-startup integration tests run the binary with each saved language on Windows and Linux. Linux also exercises system Spanish and English fallback for an unsupported system locale.
- At commit `364150d`, `cargo test --locked --quiet` passed on Windows (107 unit, one startup, and six MCP tests) and Linux via WSL (106 unit, two startup, and six MCP tests).
- At commit `e3a58f3`, the same suite passed 115 tests on each platform. The first Linux run reported a profile lock conflict in the Copilot session reuse test. The full Linux rerun passed without changes.
- At commit `3461d83`, after making provider session lock release explicit, 115 tests passed on each platform. The first Linux run timed out waiting for the local Git clone test connection. The full rerun passed without changes.
- Exercise system-default selection, unsupported locale fallback, and restart persistence for each explicit language.
- Windows provider-session smoke test with temporary data and a local Copilot CLI fixture. Switched from English to French with a pinned conversation open. The tab title and search placeholder changed, prior PTY output stayed visible, and the same provider process received input before and after the switch. After restarting with the temporary data, the provider received the same conversation ID and the saved locale was French. The usual desktop instance was reopened after the test.
- Review provider settings, account dialogs, workspace creation, usage, and errors in every language on Windows and Linux. Check long French labels, Brazilian Portuguese accents, and singular and plural cases.
- Audit Rust UI, dialogs, tray or notifications, component labels, and generated UI messages for hardcoded copy before closing the issue.

This branch starts from the v0.1.0 development baseline. The release tag and packaging workflow are independent of this work.

# In-app updates

## User flow

- Keep the startup check for newer stable releases. Show **Download update** in the notification and in Settings > Updates, with the target version and a link to the release notes.
- Download in the background with progress and cancellation. Offer **Install and restart** after verification. Confirm before restarting when an agent is reported as working.
- Reopen Angelos after installation, confirm the running version, and restore tabs and saved conversations through the existing workspace flow.

## Implementation

1. Extend the GitHub release metadata in `src/updates.rs` to select an official package by platform, architecture, and installation type. Stream the package to a temporary file, verify its size and SHA-256, and report download and verification errors through localized UI and diagnostic logs.
2. Start with Windows installations managed by Inno Setup. A Rust helper outside the install directory waits for Angelos to exit, runs the installer quietly against the existing installation with system restart disabled, records the outcome, and relaunches Angelos. The installer operates on application files, while profiles, settings, and conversations stay in their existing data directories.
3. Support Windows portable ZIP and Linux archives. Extract the expected executable, stage the replacement, and keep the previous binary until startup succeeds. Keep the release link available for externally managed or read-only installations.

The first update to an updater-capable build still requires the existing release-page flow. Updates between updater-capable builds can then run inside Angelos. The installer handles installed Windows builds. Angelos can roll back the executable automatically for portable Windows and Linux builds.

## Verification

- Update between two packaged versions on Windows, including install paths with spaces and non-ASCII characters.
- Verify that installed and portable builds select the right package and that tabs, themes, accounts, and conversation bindings survive restart.
- Exercise duplicate clicks, concurrent checks, canceled or interrupted downloads, checksum mismatches, full disks, and installer failures. Verify retry behavior and the corresponding diagnostic events.
- For portable builds, verify that a failed launch can restore the previous executable.

References: [GitHub release assets](https://docs.github.com/en/rest/releases/assets) and [Inno Setup command-line options](https://jrsoftware.org/inno-setup/documentation/topic_setupcmdline.htm).

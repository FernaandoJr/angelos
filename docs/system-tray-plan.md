# System tray and background operation

## Windows

The desktop creates one tray icon on launch. Closing the window hides it by default, leaving the GPUI workspace, terminals, agent sessions, MCP and scheduled usage tasks alive. Settings > General can restore the regular close behavior. Minimize still uses the taskbar.

Tray actions open Angelos, check for updates, or quit. Quitting checks for active agent turns and asks for confirmation before shutting down. The tray and close handlers keep the original window and entity alive. Explicit application restart uses the existing GPUI restart path.

The single-instance desktop lock remains the owner check. A second desktop launch signals a session-local Windows event that the first instance uses to restore its window. Provider hooks, MCP subprocesses, and the agent CLI keep their independent startup paths. If the tray cannot be created, closing the window exits normally.

## Linux follow-up

Prototype a StatusNotifierItem tray backend and validate window hide and restore on X11 and Wayland separately. Only enable close-to-tray on a desktop where both the tray and window restoration work. The normal close path remains available on unsupported environments.

## Verification

- Close a window with the default setting and confirm that the original process and window stay alive. Restore through the tray and a second application launch.
- Disable the preference, restart, and verify that closing exits. Check that a workspace saved before the preference existed defaults to staying in the tray.
- Keep an agent session open while hidden, deliver an MCP message, and verify that reopening shows the same conversation. Quit with a working agent and exercise both confirmation responses.
- Check visibility, activation, and cleanup when the tray is unavailable. Verify that explicit restart leaves a single window and tray icon.

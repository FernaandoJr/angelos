# Custom themes

Custom themes extend the built-in appearance choices in Settings → Appearance. They use the same GPUI theme and terminal rendering path as the built-in palettes. An experimental preview only lives in memory. Saving commits the selected profile, and closing the editor restores the last saved appearance.

## Interaction design

- Choose Light, Dark, or System at the top. The light and dark sections each offer a built-in palette and custom theme cards. Click a card to set that section’s palette. Create opens a base-theme menu. Each custom card has edit, duplicate, export, and delete actions.
- Keep a sample workspace visible while the color form scrolls. The sample shows the sidebar, a tab, ANSI text, and terminal selection. Show the most frequently edited colors first. Put additional interface tokens and terminal overrides in separate collapsible sections.
- Use GPUI Kit inputs, color pickers, menus, accordion, switch, and dialog controls. The pickers provide swatches and hex entry. Reset actions restore inherited interface colors and terminal colors. Try in app previews the draft on the real window without saving it.
- Import opens the same editor for review. If a name already exists, Save a copy picks an available suffix and Replace theme updates the existing ID. Applied selections and System assignments refer to stable IDs. Removing a theme clears those references and falls back to the corresponding built-in theme.
- Light and Dark each remember a separate palette. System switches between those same choices as the OS appearance changes. Existing custom themes based on high contrast remain available in the dark section. Terminals still honor their separate Follow app theme preference.

The layout follows [Zed's Theme Builder](https://zed.dev/blog/theme-builder) in keeping a workspace preview close to the color controls. The optional terminal override follows [Orca's separate terminal theme settings](https://github.com/stablyai/orca/blob/main/docs/site/content/docs/terminal.mdx). A future import adapter can convert Ghostty or Warp palettes to this model without expanding the native file format. Extensions, external format converters, and marketplace integration are separate milestones.

## File format

An Angelos theme is a UTF-8 JSON document up to 64 KiB. Colors are opaque sRGB values in `#RRGGBB` notation. Provide a name of 1–80 characters and a base of `light`, `dark`, or `high_contrast`. Omitted values inherit from the base. Unsupported versions, unknown fields or color tokens, malformed colors, and ANSI palettes with the wrong number of entries produce an import error.

```json
{
  "version": 1,
  "name": "Paper",
  "base": "light",
  "colors": {
    "canvas": "#EDE8DF",
    "chrome": "#E2DCD0",
    "surface": "#FFFDF8",
    "link": "#285189"
  },
  "terminal": {
    "background": "#F7F2E8",
    "foreground": "#2D2A26"
  }
}
```

The optional `terminal` object also accepts `cursor`, `selection`, and `ansi`. When present, `ansi` contains exactly sixteen colors in ANSI index order. The library and active selection are persisted together in the existing workspace settings. Export files carry the palette without local IDs, account details, or preferences.

## Review checklist

1. Create a custom theme from the Light and Dark bases. Edit a background, text, and focus color. Check the preview and reset individual fields.
2. Try a draft in the app, then cancel through the button and through the window dialog controls. Confirm that the saved theme returns and open terminals retain their sessions, buffer, and per-pane zoom.
3. Export and reimport a theme. Test a partial theme, a duplicate name, an invalid color, an unsupported version, and a malformed ANSI array. Confirm the import does not change the appearance until the user applies it.
4. Assign separate custom palettes to System's light and dark slots. Change the OS appearance on Windows and on a Linux desktop that reports system appearance. Delete a theme used in a slot and verify the built-in fallback after restart.
5. Try an independent terminal alongside a following terminal. Check that custom terminal colors apply only when Follow app theme is enabled and that low-contrast text remains legible.

## Generate a theme with an agent

In Settings → Appearance → My themes, choose **Create**, pick a base, then choose **Create with AI** in the editor. Describe the appearance, and select a profile with Angelos MCP support. If the profile can receive work in its open conversation, Angelos sends the request there, keeps the modal in a loading state, and opens the editor when the proposal is ready. A failed request returns to the briefing form with an error. Otherwise, Angelos opens the agent tab and copies a prompt for you to paste. The request is listed in **AI proposals**, where you can copy the prompt again or cancel it. Cancelling removes the request from the inbox and rejects late proposals for its ID.

An agent can also start from chat. Ask it to call `angelos.get_theme_context` and submit a theme with `angelos.propose_theme`. The tools return the palette contract and report contrast issues. A submitted proposal appears in **AI proposals**. Review it in the existing editor, then use **Save and apply**. Theme generation uses the selected provider account and its usage limits.

Use **Ask for a revision** inside the editor to pass the current draft as a starting theme. The new proposal is added to the inbox, while the source draft stays editable. Use the request ID supplied by the app to associate a proposal with the selected profile. Requests expire after one hour. The first proposal for a request is kept if the same tool call is retried. Unbound proposals created from chat have separate IDs.

# Onboarding reference study

Two supplied recordings cover 33.450 seconds in total. The breakdown covers both clips from the opening frame through the recording end. Each range is an approximate visual edit boundary, based on frame sampling at 6 fps for Rex and 4 fps for Arc, with overview and final frames cross-checked. Screen recording output shows what the viewer sees. Mask, blur, and compositing descriptions below refer to visible effects.

| Recording | Content | Duration | Source |
| --- | --- | ---: | --- |
| `MaFqsHHuj_tjxNg9.mp4` | Rex introduction and appearance | 8.767 s | 2722 × 1992, H.264 at 60 fps |
| `83YaO-B6jfegPigq.mp4` | Arc introduction in an edited macOS recording | 24.683 s | 1848 × 1200, H.264 at 60 fps |

## Rex

| Source time | Frame breakdown | What to take into Angelos |
| --- | --- | --- |
| 00.000–00.167 | The window opens on a saturated field. Cyan at the lower left flows through violet and pink to orange and a yellow upper-right corner. The outside wallpaper is a fixed visual surround. A shadow and native window controls delimit the stage. | Fill the existing client surface with an authored color field. The existing window controls and bounds provide a stable anchor. |
| 00.167–00.833 | A small, pale, shaded mascot becomes the sole focal point. The background and window geometry stay steady. | Give the Angelos mark a clear silhouette and one visual beat before the functional UI takes focus. |
| 00.833–01.333 | The mark briefly contracts. At about 01.000 the dark welcome becomes visible through a small brand-shaped opening. By 01.167 the opening has grown from the center and exposes already laid-out welcome content. It clears the entire client area by about 01.333. | Use an expanding aperture to reveal a ready surface in place. Anchor the reveal to the Angelos mark and use an original geometric shape. |
| 01.333–03.667 | The dark product shell is visible with the colored mascot at the top of a compact central stack. Heading, short explanation, primary Continue, and low-emphasis Skip occupy fixed positions. The controls wait for input. | Give the welcome a single primary action and a readable skip. The stage settles after the reveal. |
| 03.667–04.000 | The first welcome gives way to the appearance screen. The new heading and cards enter and settle within the same window. | Reserve the same content area and keep navigation controls anchored through the handoff. |
| 04.000–05.500 | The screen exposes color mode, interface style, toolbar location, and a horizontal theme row. Each card previews the choice visually. Selection uses a colored outline. Back and Continue remain below the cards. | Use real Angelos appearance options. Give each preview a visual sample plus a text label and selected state. |
| 05.500–06.333 | The first selected theme changes accent treatment to teal. UI details and Continue pick up the new accent while the fixed layout stays put. | Make theme previews affect the surrounding window and a representative terminal sample immediately. |
| 06.333–07.000 | The horizontal swatches move to expose more presets. Another teal theme updates the background and chrome together. The selected item remains in view. | Preserve focus and scroll position when changing appearance. Use a wrapping grid where the window gets narrow. |
| 07.000–08.333 | An amber theme gives the same UI a warm dark surface and amber controls. The swatch strip shifts as the new card comes into view. The Light choice is highlighted just before the base changes. | Show both accent changes and a meaningful change of base appearance. Keep the keyboard focus ring distinct from selection. |
| 08.333–08.767 | Light mode resolves to a pale canvas and blue buttons. The recording ends on appearance. Permissions and migration are mentioned on the welcome screen and remain outside the captured walkthrough. | Resolve system, light, and dark through the existing theme model. Choose later steps from actual Angelos capabilities. |

The Rex clip achieves the effect with a short reveal and an immediate interactive payoff. The large color field lasts roughly a second. The rest of the recording shows readable, usable controls.

## Arc

| Source time | Frame breakdown |
| --- | --- |
| 00.000–01.250 | The recording starts on a finished welcome. A compact white arrow sits below one prominent line on a softly drifting cobalt, violet, and ice-blue field. The macOS desktop frames the centered window. |
| 01.250–02.000 | The input prompt and sentence clear. The color surface softens into a small luminous concentration over a darker desktop. The window and glow disappear by about 02.000. |
| 02.000–03.250 | The desktop is exposed. The framing moves toward the Dock, with a brief blurred zoom/pan around 02.750–03.250. |
| 03.250–05.000 | The Arc Dock icon is isolated near the right of the enlarged Dock and visibly lifts around 04.000. The framing then starts to pull back. |
| 05.000–05.750 | Framing returns to the full desktop. The scene darkens behind a small blue light near the horizontal center, slightly above vertical center. |
| 05.750–08.500 | A compact, soft-edged blue-violet light hangs over the darkened scene. The highlight changes position and color within its silhouette. |
| 08.500–09.250 | The glow becomes a wide, rounded window rather than filling the entire desktop. The same soft color treatment runs behind the emerging window chrome. The photosensitive peak to check in our version is this change in surface area. |
| 09.250–11.250 | A faint central trace resolves into the white outlined Arc symbol. The symbol becomes crisp over the slow gradient. Desktop dimming lifts by degrees. |
| 11.250–12.000 | The symbol softens and fades. The moving color field carries the scene across a short gap with no copy. |
| 12.000–13.500 | The headline starts faint, then resolves across the line from left to right. A soft trailing edge gives way to a stable, crisp headline. |
| 13.500–14.500 | The arrow appears beneath the settled headline, first soft, then as a pale, compact button. Spacing gives it a distinct second beat. |
| 14.500–19.500 | Ready state. Headline and arrow stay fixed. Broad blue/violet light patches drift slowly behind them without shaking the layout. |
| 19.500–23.750 | The ready state holds while the color drifts. The recording darkens around 23.750. |
| 23.750–24.683 | Desktop and window fade toward black at the end of the recording. The recording ends without showing a click through to the next setup screen. |

The opening ready-state excerpt, the disappearance, the camera zoom, and the closing fade are parts of the supplied edit. The in-window story is the useful reference: concentrated light expands into a surface, a mark comes into focus, and a headline and action land separately. The supplied clip establishes those effects on macOS. The vendor documents [gradient Space themes in Arc](https://start.arc.net/paint-the-internet) and [platform-specific gradient and appearance controls in Arc for Windows](https://resources.arc.net/hc/en-us/articles/22513842649623-Arc-for-Windows-2023-2026-Release-Notes). A fresh Arc sign-in could not be used to corroborate behavior after this clip. [Vendor availability notice](https://resources.arc.net/hc/en-us/articles/44412972248471-Arc-Sunset-Key-Dates-and-What-to-Expect).

The recordings and frame sheets are working references. The shipped visuals and screen copy use Angelos branding and original or appropriately licensed material.

The [implementation plan](onboarding-overhaul-plan.md) maps these beats to native GPUI effects and to existing project, provider, and theme flows.

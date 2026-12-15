//! How a terminal view draws its text: the font, and the colours.

use gpui_kit::{Pixels, Rems, Rgba, SharedString};

use crate::consts::{ANSI_16, DEFAULT_BACKGROUND, DEFAULT_FOREGROUND};

/// What an unmodified click on a web link does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkClick {
    #[default]
    Menu,
    Open,
    Modifier,
}

/// The font and colours a [`crate::TerminalView`] draws its cells in.
///
/// `font_family` must be one GPUI's text system can resolve - registered or
/// installed. An unresolvable name does not fail: GPUI falls back to the
/// app's UI font, which is usually proportional, and a terminal grid in a
/// proportional face is unreadable. Resolve the user's choice against
/// `cx.text_system().all_font_names()` before handing it over, and do that
/// once per change rather than per frame - enumerating installed fonts is
/// slow.
#[derive(Debug, Clone, PartialEq)]
pub struct TerminalStyle {
    pub font_family: SharedString,
    pub font_size:   Pixels,
    pub padding: Rems,
    pub proportional_font: bool,
    pub link_click: LinkClick,
    pub link_browser_label: SharedString,
    pub link_modifier_hint: SharedString,
    pub link_copy_label: SharedString,
    pub link_settings_label: SharedString,
    pub paste_requires_protection: SharedString,
    pub file_path_rejected: SharedString,
    pub image_limit: SharedString,
    pub preparing_image: SharedString,
    pub image_failed: SharedString,
    pub input_failed: SharedString,
    pub clipboard_writes: bool,
    pub palette:     TerminalPalette,
    pub light_prompt_background: Option<u32>,
    pub ensure_text_contrast: bool,
}

impl TerminalStyle {
    /// `font_family` at `font_size`, in the [default
    /// palette](TerminalPalette::default).
    pub fn new(font_family: impl Into<SharedString>, font_size: Pixels) -> Self {
        Self { font_family: font_family.into(),
               font_size,
               padding: Rems(0.),
               proportional_font: false,
               link_click: LinkClick::default(),
               link_browser_label: "System browser".into(),
               link_modifier_hint: "Ctrl+click".into(),
               link_copy_label: "Copy link".into(),
               link_settings_label: "Link settings".into(),
               paste_requires_protection: "The program has not enabled protected multiline paste.".into(),
               file_path_rejected: "Could not insert the file path.".into(),
               image_limit: "The session image limit was reached.".into(),
               preparing_image: "Preparing image…".into(),
               image_failed: "Could not prepare the image.".into(),
               input_failed: "Could not send input to the terminal.".into(),
               clipboard_writes: false,
               palette: TerminalPalette::default(),
               light_prompt_background: None,
               ensure_text_contrast: false }
    }

    /// This style in `palette` instead - a host's theme, say.
    pub fn palette(mut self, palette: TerminalPalette) -> Self {
        self.palette = palette;
        self
    }
}

/// The colours a terminal draws with, each `0xRRGGBB` ([`Self::rgb`] turns a
/// GPUI colour into one). The default is xterm's, on a dark grey pane.
///
/// `ansi` is the sixteen a program addresses by name (SGR 30-37, 90-97 and
/// their backgrounds), which are also the first sixteen of the 256-colour
/// palette; the rest of the 256 and true colour are fixed. `cursor` and
/// `selection` are the cursor cell's and selected cells' backgrounds; `None`
/// draws them by swapping the cell's own colours instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalPalette {
    pub foreground: u32,
    pub background: u32,
    pub ansi:       [u32; 16],
    pub cursor:     Option<u32>,
    pub selection:  Option<u32>,
}

impl TerminalPalette {
    /// `color` as `0xRRGGBB`, its alpha dropped: a theme's `Hsla` or `Rgba`
    /// becomes a palette entry.
    pub fn rgb(color: impl Into<Rgba>) -> u32 {
        let Rgba { r, g, b, .. } = color.into();
        let channel = |value: f32| (value.clamp(0., 1.) * 255.).round() as u32;
        (channel(r) << 16) | (channel(g) << 8) | channel(b)
    }
}

impl Default for TerminalPalette {
    fn default() -> Self {
        Self { foreground: DEFAULT_FOREGROUND,
               background: DEFAULT_BACKGROUND,
               ansi:       ANSI_16,
               cursor:     None,
               selection:  None, }
    }
}

#[cfg(test)]
mod tests;

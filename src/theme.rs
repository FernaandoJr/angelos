use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, rgb, rgba};
use gpui_terminal::{TerminalPalette, TerminalStyle};

pub(crate) const CANVAS: u32 = 0x000000;
pub(crate) const CHROME: u32 = 0x0a0a0a;
pub(crate) const SURFACE: u32 = 0x121212;
pub(crate) const MESSAGE: u32 = 0x1e1e1e;
pub(crate) const HOVER: u32 = 0x141414;
pub(crate) const SELECTED: u32 = 0x191a1d;
pub(crate) const BORDER: u32 = 0x202020;
pub(crate) const TEXT: u32 = 0xf1f3f7;
pub(crate) const MUTED: u32 = 0xa3a3a3;
pub(crate) const PRIMARY: u32 = 0x346bf1;
pub(crate) const SUCCESS: u32 = 0x34d399;
pub(crate) const WARNING: u32 = 0xfbbf24;
pub(crate) const ERROR: u32 = 0xf87171;

pub(crate) fn install(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    let theme = Theme::global_mut(cx);
    theme.background = rgb(CANVAS).into();
    theme.foreground = rgb(TEXT).into();
    theme.border = rgb(BORDER).into();
    theme.input = rgba(0xffffff2e).into();
    theme.muted = rgb(CHROME).into();
    theme.muted_foreground = rgb(MUTED).into();
    theme.popover = rgb(SURFACE).into();
    theme.popover_foreground = theme.foreground;
    theme.primary = rgb(PRIMARY).into();
    theme.primary_foreground = rgb(0xffffff).into();
    theme.primary_hover = rgb(0x2f60d9).into();
    theme.primary_active = rgb(0x2956c1).into();
    theme.ring = theme.primary;
    theme.accent = rgb(HOVER).into();
    theme.accent_foreground = theme.foreground;
    theme.secondary = rgb(SURFACE).into();
    theme.secondary_foreground = theme.foreground;
    theme.secondary_hover = rgb(SELECTED).into();
    theme.secondary_active = rgb(MESSAGE).into();
    theme.colors.list = theme.colors.popover;
    theme.list_hover = theme.accent;
    theme.list_active = rgb(SELECTED).into();
    theme.list_active_border = theme.border;
    theme.sidebar = rgb(CHROME).into();
    theme.sidebar_border = theme.border;
    theme.sidebar_foreground = theme.foreground;
    theme.title_bar = rgb(CHROME).into();
    theme.title_bar_border = theme.border;
    theme.selection = rgba(0xb4cbff40).into();
    theme.success = rgb(SUCCESS).into();
    theme.warning = rgb(WARNING).into();
    theme.danger = rgb(ERROR).into();
    Theme::sync_base(cx);
}

/// Express an existing 100%-scale layout measurement as a GPUI rem.
pub(crate) fn ui_rem(value: f32) -> gpui_kit::Rems {
    gpui_kit::rems(value / 16.0)
}

pub(crate) fn terminal_style(size: Option<u16>, cx: &App) -> TerminalStyle {
    let theme = Theme::global(cx);
    TerminalStyle::new(
        theme.mono_font_family.clone(),
        size.map(|size| gpui_kit::px(size.clamp(10, 24) as f32))
            .unwrap_or(theme.mono_font_size),
    )
    .palette(TerminalPalette {
        foreground: TEXT,
        background: CANVAS,
        cursor: Some(0xb4cbff),
        selection: Some(0x344c72),
        ansi: [
            0x252830, 0xe67e80, 0xa7c080, 0xdbbc7f, 0x83a9e7, 0xd699b6, 0x83c6bf, 0xd8dee9,
            0x777f91, 0xff9b9d, 0xbde194, 0xffdb9e, 0xa9c8ff, 0xf2b6d4, 0xa5e4dc, 0xffffff,
        ],
    })
}

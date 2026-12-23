use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, rgb};
use gpui_terminal::{TerminalPalette, TerminalStyle};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Appearance {
    Light,
    #[default]
    Dark,
    HighContrast,
    System,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResolvedTheme {
    pub base: Appearance,
    pub colors: Colors,
    pub terminal: TerminalPalette,
    pub custom_terminal: bool,
}

impl gpui_kit::Global for ResolvedTheme {}

impl ResolvedTheme {
    pub fn builtin(base: Appearance) -> Self {
        Self {
            base,
            colors: *base.colors(),
            terminal: terminal_palette(Some(base)),
            custom_terminal: false,
        }
    }
}

impl Appearance {
    pub(crate) const MODES: [Self; 3] = [Self::Light, Self::Dark, Self::System];

    pub(crate) fn resolve(self, system: gpui_kit::WindowAppearance) -> Self {
        use gpui_kit::WindowAppearance;
        match (self, system) {
            (Self::System, WindowAppearance::Light | WindowAppearance::VibrantLight) => Self::Light,
            (Self::System | Self::HighContrast, _) => Self::Dark,
            (choice, _) => choice,
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Light => "appThemeLight",
            Self::Dark => "appThemeDark",
            Self::HighContrast => "appThemeHighContrast",
            Self::System => "systemDefault",
        }
    }

    pub(crate) const fn colors(self) -> &'static Colors {
        match self {
            Self::Light => &LIGHT,
            Self::Dark | Self::System => &DARK,
            Self::HighContrast => &HIGH_CONTRAST,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Colors {
    pub canvas: u32,
    pub chrome: u32,
    pub surface: u32,
    pub message: u32,
    pub hover: u32,
    pub selected: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
    pub input: u32,
    pub primary: u32,
    pub primary_text: u32,
    pub primary_hover: u32,
    pub primary_active: u32,
    pub focus: u32,
    pub success: u32,
    pub warning: u32,
    pub error: u32,
    pub link: u32,
}

const LIGHT: Colors = Colors {
    canvas: 0xe8ebed,
    chrome: 0xdddfe2,
    surface: 0xffffff,
    message: 0xf9fafb,
    hover: 0xf4f5f7,
    selected: 0xc6c8ca,
    border: 0xcccccc,
    text: 0x333333,
    muted: 0x505050,
    input: 0xf4f5f7,
    primary: 0x242424,
    primary_text: 0xffffff,
    primary_hover: 0x353535,
    primary_active: 0x474747,
    focus: 0x333333,
    success: 0x086345,
    warning: 0x825200,
    error: 0xa61f29,
    link: 0x254e9e,
};
const DARK: Colors = Colors {
    canvas: 0x1a1a1a,
    chrome: 0x1f1f1f,
    surface: 0x202020,
    message: 0x2a2a2a,
    hover: 0x2a2a2a,
    selected: 0x3c3c3c,
    border: 0x353535,
    text: 0xe5e5e5,
    muted: 0xa7a7a7,
    input: 0x303030,
    primary: 0xe5e5e5,
    primary_text: 0x1a1a1a,
    primary_hover: 0xf2f2f2,
    primary_active: 0xffffff,
    focus: 0xe5e5e5,
    success: 0x34d399,
    warning: 0xfbbf24,
    error: 0xf87171,
    link: 0xa9c8ff,
};
const HIGH_CONTRAST: Colors = Colors {
    canvas: 0x000000,
    chrome: 0x0a0a0a,
    surface: 0x161616,
    message: 0x242424,
    hover: 0x262626,
    selected: 0x555555,
    border: 0xa6a6a6,
    text: 0xffffff,
    muted: 0xe0e0e0,
    input: 0x242424,
    primary: 0xffffff,
    primary_text: 0x000000,
    primary_hover: 0xe0e0e0,
    primary_active: 0xcfcfcf,
    focus: 0xffda63,
    success: 0x80ffc8,
    warning: 0xffda63,
    error: 0xffa2a2,
    link: 0x9cc9ff,
};

pub(crate) fn appearance(cx: &App) -> Appearance {
    resolved(cx).base
}

pub(crate) fn colors(cx: &App) -> Colors {
    resolved(cx).colors
}

fn resolved(cx: &App) -> ResolvedTheme {
    cx.try_global::<ResolvedTheme>()
        .copied()
        .unwrap_or_else(|| ResolvedTheme::builtin(Appearance::Dark))
}

#[derive(Clone, Copy)]
#[allow(
    dead_code,
    reason = "The theme retains the full reference shadow scale"
)]
pub(crate) enum Shadow {
    Xxs,
    Xs,
    Sm,
    Md,
    Lg,
    Xl,
    Xxl,
}

impl Shadow {
    #[cfg(test)]
    const ALL: [Self; 7] = [
        Self::Xxs,
        Self::Xs,
        Self::Sm,
        Self::Md,
        Self::Lg,
        Self::Xl,
        Self::Xxl,
    ];

    pub(crate) fn layers(self, cx: &App) -> Vec<gpui_kit::BoxShadow> {
        self.for_appearance(appearance(cx))
    }

    fn for_appearance(self, appearance: Appearance) -> Vec<gpui_kit::BoxShadow> {
        if appearance == Appearance::HighContrast {
            return Vec::new();
        }
        let (opacity, layers): (f32, &[(f32, f32, f32)]) = match self {
            Self::Xxs | Self::Xs => (0.05, &[(1., 3., 0.)]),
            Self::Sm => (0.10, &[(1., 3., 0.), (1., 2., -1.)]),
            Self::Md => (0.10, &[(1., 3., 0.), (2., 4., -1.)]),
            Self::Lg => (0.10, &[(1., 3., 0.), (4., 6., -1.)]),
            Self::Xl => (0.10, &[(1., 3., 0.), (8., 10., -1.)]),
            Self::Xxl => (0.25, &[(1., 3., 0.)]),
        };
        layers
            .iter()
            .map(|&(y, blur, spread)| {
                let mut color: gpui_kit::Hsla = rgb(0x1a1a1a).into();
                color.a = opacity;
                gpui_kit::BoxShadow::new(gpui_kit::px(0.), gpui_kit::px(y), color)
                    .blur_radius(gpui_kit::px(blur))
                    .spread_radius(gpui_kit::px(spread))
            })
            .collect()
    }
}

pub(crate) mod spacing {
    use gpui_kit::{Rems, rems};

    pub(crate) const CONTROL_INSET: Rems = rems(0.25);
    pub(crate) const SIDEBAR_INSET: Rems = rems(0.5);
    pub(crate) const SIDEBAR_INDENT: Rems = rems(0.5);
    pub(crate) const PANEL_INSET: Rems = rems(0.75);
    pub(crate) const PAGE_INSET: Rems = rems(1.);
}

pub(crate) fn install(resolved: ResolvedTheme, cx: &mut App) {
    let appearance = resolved.base;
    let colors = resolved.colors;
    let previous = cx.try_global::<ResolvedTheme>().copied();
    if previous == Some(resolved) {
        return;
    }
    let mode = match appearance {
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark | Appearance::HighContrast | Appearance::System => ThemeMode::Dark,
    };
    if previous.is_none_or(|previous| previous.base != appearance) {
        Theme::change(mode, None, cx);
    }
    cx.set_global(resolved);
    let theme = Theme::global_mut(cx);
    apply_component_colors(theme, colors);
    theme.shadow = appearance != Appearance::HighContrast;
    Theme::sync_base(cx);
    cx.refresh_windows();
}

fn apply_component_colors(theme: &mut Theme, colors: Colors) {
    macro_rules! paint {
        ($($value:expr => $($field:ident),+;)+) => {
            $($(theme.colors.$field = rgb($value).into();)+)+
        };
    }

    paint! {
        colors.canvas => background, scrollbar;
        colors.chrome => sidebar, title_bar, status_bar, tab_bar;
        colors.surface => popover, secondary, list, table, button, group_box, accordion, tab;
        colors.message => muted, list_even, table_even, table_head, table_foot, description_list_label, tab_bar_segmented, switch, skeleton;
        colors.text => foreground, popover_foreground, button_foreground, secondary_foreground, sidebar_foreground, sidebar_accent_foreground, accent_foreground, tab_foreground, tab_active_foreground, table_head_foreground, table_foot_foreground, group_box_foreground, description_list_label_foreground, caret;
        colors.muted => muted_foreground, scrollbar_thumb;
        colors.hover => accent, button_hover, secondary_hover, button_secondary_hover, list_hover, table_hover, scrollbar_thumb_hover;
        colors.selected => selection, button_active, secondary_active, button_secondary_active, list_active, table_active, tab_active, sidebar_accent, drop_target;
        colors.border => border, sidebar_border, title_bar_border, status_bar_border, list_active_border, table_active_border, table_row_border, window_border, chart_grid;
        colors.input => input;
        colors.focus => ring, drag_border;
        colors.primary => primary, button_primary, sidebar_primary, progress_bar, slider_bar;
        colors.primary_text => primary_foreground, button_primary_foreground, sidebar_primary_foreground, switch_thumb, slider_thumb;
        colors.primary_hover => primary_hover, button_primary_hover;
        colors.primary_active => primary_active, button_primary_active;
        colors.link => link, link_hover, link_active, list_highlight_foreground, info, info_hover, info_active, button_info, button_info_hover, button_info_active;
        colors.error => danger, danger_hover, danger_active, button_danger, button_danger_hover, button_danger_active, chart_bearish, red, red_light;
        colors.success => success, success_hover, success_active, button_success, button_success_hover, button_success_active, chart_bullish, green, green_light;
        colors.warning => warning, warning_hover, warning_active, button_warning, button_warning_hover, button_warning_active, yellow, yellow_light;
        colors.surface => button_secondary;
        colors.link => blue, blue_light, cyan, cyan_light, chart_1;
        colors.primary => magenta, magenta_light, chart_2;
        colors.success => chart_3;
        colors.warning => chart_4;
        colors.error => chart_5;
    }

    for (background, foreground, button_foreground) in [
        (
            colors.error,
            &mut theme.colors.danger_foreground,
            &mut theme.colors.button_danger_foreground,
        ),
        (
            colors.warning,
            &mut theme.colors.warning_foreground,
            &mut theme.colors.button_warning_foreground,
        ),
        (
            colors.success,
            &mut theme.colors.success_foreground,
            &mut theme.colors.button_success_foreground,
        ),
        (
            colors.link,
            &mut theme.colors.info_foreground,
            &mut theme.colors.button_info_foreground,
        ),
    ] {
        let ink = if crate::custom_themes::contrast(colors.canvas, background)
            >= crate::custom_themes::contrast(colors.text, background)
        {
            colors.canvas
        } else {
            colors.text
        };
        *foreground = rgb(ink).into();
        *button_foreground = *foreground;
    }

    // GPUI Kit components also read legacy tokens directly, including
    // secondary_active for selected ghost buttons.
    theme.tokens = (&theme.colors).into();
}

/// Express an existing 100%-scale layout measurement as a GPUI rem.
pub(crate) fn ui_rem(value: f32) -> gpui_kit::Rems {
    gpui_kit::rems(value / 16.0)
}

pub(crate) fn is_monospace(family: &str, cx: &App) -> bool {
    let text = cx.text_system();
    let font = text.resolve_font(&gpui_kit::font(family.to_owned()));
    let size = gpui_kit::px(32.);
    let Ok(first) = text.advance(font, size, 'i') else {
        return false;
    };
    first.width > gpui_kit::px(0.)
        && ['W', 'm', '0', '.', ' '].into_iter().all(|ch| {
            text.advance(font, size, ch)
                .is_ok_and(|advance| (advance.width - first.width).as_f32().abs() < 0.05)
        })
}

pub(crate) fn terminal_style(
    family: Option<&str>,
    zoom: u16,
    follow_appearance: bool,
    cx: &App,
) -> TerminalStyle {
    let theme = Theme::global(cx);
    let mut style = TerminalStyle::new(
        family.map_or_else(
            || theme.mono_font_family.clone(),
            |name| name.to_owned().into(),
        ),
        theme.mono_font_size * (f32::from(zoom) / 100.),
    )
    .palette(resolved_terminal_palette(follow_appearance, cx));
    let active = resolved(cx);
    style.ensure_text_contrast = true;
    if follow_appearance && active.base == Appearance::HighContrast {
        style.contrast_floor_override = Some(7.);
    }
    if follow_appearance && (active.base == Appearance::Light || active.custom_terminal) {
        style.light_prompt_background = active.terminal.selection;
    }
    style.proportional_font = family.is_some_and(|name| !is_monospace(name, cx));
    style
}

pub(crate) fn resolved_terminal_palette(follow_appearance: bool, cx: &App) -> TerminalPalette {
    if follow_appearance {
        resolved(cx).terminal
    } else {
        terminal_palette(None)
    }
}

fn terminal_palette(appearance: Option<Appearance>) -> TerminalPalette {
    let dark_ansi = [
        0x252830, 0xe67e80, 0xa7c080, 0xdbbc7f, 0x83a9e7, 0xd699b6, 0x83c6bf, 0xd8dee9, 0x777f91,
        0xff9b9d, 0xbde194, 0xffdb9e, 0xa9c8ff, 0xf2b6d4, 0xa5e4dc, 0xffffff,
    ];
    let (foreground, background, selection, ansi) = match appearance {
        None => (0xf1f3f7, 0x000000, 0x344c72, dark_ansi),
        Some(Appearance::Dark | Appearance::System) => {
            (DARK.text, DARK.canvas, DARK.selected, dark_ansi)
        }
        Some(Appearance::Light) => (
            LIGHT.text,
            LIGHT.canvas,
            LIGHT.selected,
            [
                0x181818, 0x9c2035, 0x286135, 0x775113, 0x254e9e, 0x793673, 0x16626c, 0x404040,
                0x555555, 0xa52e40, 0x2a6839, 0x805615, 0x2e56a2, 0x873c82, 0x146b73, 0x383838,
            ],
        ),
        Some(Appearance::HighContrast) => (
            0xffffff,
            0x000000,
            0x555555,
            [
                0x808080, 0xffa2a2, 0x80ffc8, 0xffda63, 0x9cc9ff, 0xf8a7ff, 0x92f5ff, 0xe0e0e0,
                0xa6a6a6, 0xffb9b9, 0xaafed5, 0xffec9c, 0xb8d8ff, 0xffc6ff, 0xbefaff, 0xffffff,
            ],
        ),
    };
    TerminalPalette {
        foreground,
        background,
        cursor: appearance.is_none().then_some(0xb4cbff),
        selection: Some(selection),
        ansi,
        ..TerminalPalette::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::custom_themes::contrast;

    #[test]
    fn custom_palette_replaces_component_background_tokens() {
        let mut colors = *Appearance::Dark.colors();
        colors.selected = 0x462065;
        colors.hover = 0x35204f;
        colors.surface = 0x241033;
        colors.message = 0x2b1540;
        let mut theme = Theme::default();

        apply_component_colors(&mut theme, colors);

        for (token, expected) in [
            (theme.tokens.secondary_active, colors.selected),
            (theme.tokens.list_active, colors.selected),
            (theme.tokens.tab_active, colors.selected),
            (theme.tokens.accent, colors.hover),
            (theme.tokens.popover, colors.surface),
            (theme.tokens.tab_bar_segmented, colors.message),
            (theme.tokens.switch, colors.message),
        ] {
            assert_eq!(TerminalPalette::rgb(token.color), expected);
        }
    }

    #[test]
    fn system_uses_the_window_appearance_and_explicit_modes_take_precedence() {
        use gpui_kit::WindowAppearance;
        assert_eq!(
            Appearance::System.resolve(WindowAppearance::Light),
            Appearance::Light
        );
        assert_eq!(
            Appearance::System.resolve(WindowAppearance::Dark),
            Appearance::Dark
        );
        assert_eq!(
            Appearance::HighContrast.resolve(WindowAppearance::Light),
            Appearance::Dark
        );
        assert_eq!(
            serde_json::to_string(&Appearance::System).unwrap(),
            r#""system""#
        );
    }

    #[test]
    fn built_in_themes_keep_text_selection_focus_and_terminal_links_legible() {
        for appearance in [
            Appearance::Light,
            Appearance::Dark,
            Appearance::HighContrast,
        ] {
            let colors = appearance.colors();
            for bg in [
                colors.canvas,
                colors.chrome,
                colors.surface,
                colors.input,
                colors.selected,
            ] {
                let minimum = if appearance == Appearance::HighContrast {
                    7.
                } else {
                    4.5
                };
                assert!(
                    contrast(colors.text, bg) >= minimum,
                    "{appearance:?}: text on {bg:06x}"
                );
                assert!(
                    contrast(colors.muted, bg) >= 4.5,
                    "{appearance:?}: muted text on {bg:06x}"
                );
                assert!(
                    contrast(colors.focus, bg) >= 3.,
                    "{appearance:?}: focus on {bg:06x}"
                );
            }
            assert!(contrast(colors.primary_text, colors.primary) >= 4.5);
            let terminal = terminal_palette(Some(appearance));
            assert_eq!(terminal.background, colors.canvas);
            assert!(contrast(terminal.foreground, terminal.background) >= 4.5);
            assert!(contrast(terminal.ansi[12], terminal.background) >= 4.5);
            assert!(contrast(terminal.foreground, terminal.selection.unwrap()) >= 4.5);
            assert_eq!(terminal.cursor, None);
        }
        let independent = terminal_palette(None);
        assert_eq!(independent.background, 0x000000);
        assert_eq!(independent.foreground, 0xf1f3f7);
    }

    #[test]
    fn shadow_layers_match_the_reference_offsets_blur_and_spread() {
        let specs: &[&[(f32, f32, f32, f32)]] = &[
            &[(1., 3., 0., 0.05)],
            &[(1., 3., 0., 0.05)],
            &[(1., 3., 0., 0.10), (1., 2., -1., 0.10)],
            &[(1., 3., 0., 0.10), (2., 4., -1., 0.10)],
            &[(1., 3., 0., 0.10), (4., 6., -1., 0.10)],
            &[(1., 3., 0., 0.10), (8., 10., -1., 0.10)],
            &[(1., 3., 0., 0.25)],
        ];
        for (preset, specs) in Shadow::ALL.into_iter().zip(specs) {
            let light = preset.for_appearance(Appearance::Light);
            assert_eq!(light, preset.for_appearance(Appearance::Dark));
            assert!(preset.for_appearance(Appearance::HighContrast).is_empty());
            assert_eq!(light.len(), specs.len());
            for (layer, &(y, blur, spread, opacity)) in light.iter().zip(*specs) {
                assert_eq!(layer.offset.x, gpui_kit::px(0.));
                assert_eq!(layer.offset.y, gpui_kit::px(y));
                assert_eq!(layer.blur_radius, gpui_kit::px(blur));
                assert_eq!(layer.spread_radius, gpui_kit::px(spread));
                assert_eq!(layer.color.a, opacity);
                assert_eq!(TerminalPalette::rgb(layer.color), 0x1a1a1a);
            }
        }
    }
}

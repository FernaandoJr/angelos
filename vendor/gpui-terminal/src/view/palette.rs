//! Turning a cell's colour into an RGB value.

use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

use super::TerminalPalette;
use crate::consts::CUBE_LEVELS;

/// A cell colour as `0xRRGGBB`, in `palette`. `is_foreground` picks the
/// default for the scheme-relative names that are not one of the sixteen;
/// everything else - the ANSI colours, the 256-colour palette, true colour -
/// is fixed whichever side of the cell it is on.
pub(crate) fn resolve(color: Color, is_foreground: bool, palette: &TerminalPalette) -> u32 {
    let fallback = if is_foreground {
        palette.foreground
    }
    else {
        palette.background
    };
    match color {
        Color::Spec(Rgb { r, g, b }) => rgb(r, g, b),
        Color::Named(NamedColor::Foreground) => palette.foreground,
        Color::Named(NamedColor::Background) => palette.background,
        Color::Named(named) => ansi_index(named).map_or(fallback, |index| palette.ansi[index]),
        Color::Indexed(index) => indexed(index, palette),
    }
}

fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

/// Where a named colour sits in the sixteen, if it is one of them.
fn ansi_index(color: NamedColor) -> Option<usize> {
    let index = color as usize;
    (index < 16).then_some(index)
}

/// The xterm 256-colour palette: 0-15 are `palette`'s sixteen, 16-231 a
/// 6x6x6 colour cube, 232-255 a grey ramp.
pub(crate) fn indexed(index: u8, palette: &TerminalPalette) -> u32 {
    match index {
        0..=15 => palette.ansi[usize::from(index)],
        16..=231 => {
            let cube = index - 16;
            rgb(CUBE_LEVELS[usize::from(cube / 36)],
                CUBE_LEVELS[usize::from((cube / 6) % 6)],
                CUBE_LEVELS[usize::from(cube % 6)])
        }
        232..=255 => {
            let level = 8 + (index - 232) * 10;
            rgb(level, level, level)
        }
    }
}

/// Keep the original ink when it is readable. Otherwise move it toward the
/// closest usable shade of the same hue, leaving the cell background intact.
pub(super) fn legible_foreground(foreground: u32, background: u32) -> u32 {
    let background_luminance = luminance(background);
    let readable = |color| contrast(luminance(color), background_luminance) >= 4.5;
    if readable(foreground) {
        return foreground;
    }

    let target = if contrast(0., background_luminance) >= 4.5 { 0 } else { 255 };
    let blend = |amount: u32| {
        [16, 8, 0].into_iter().fold(0, |color, shift| {
            let channel = (foreground >> shift) & 255;
            color | (((channel * (64 - amount) + target * amount) / 64) << shift)
        })
    };
    let (mut low, mut high) = (0, 64);
    while high - low > 1 {
        let middle = (low + high) / 2;
        if readable(blend(middle)) {
            high = middle;
        } else {
            low = middle;
        }
    }
    blend(high)
}

fn luminance(color: u32) -> f32 {
    static LINEAR: std::sync::LazyLock<[f32; 256]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|channel| {
            let srgb = channel as f32 / 255.;
            if srgb <= 0.04045 { srgb / 12.92 } else { ((srgb + 0.055) / 1.055).powf(2.4) }
        })
    });
    0.2126 * LINEAR[(color >> 16) as usize]
        + 0.7152 * LINEAR[((color >> 8) & 255) as usize]
        + 0.0722 * LINEAR[(color & 255) as usize]
}

fn contrast(first: f32, second: f32) -> f32 {
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

#[cfg(test)]
mod tests;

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

pub(super) fn bold_foreground(color: Color, palette: &TerminalPalette) -> u32 {
    let index = match color {
        Color::Named(named) => ansi_index(named),
        Color::Indexed(index) => Some(usize::from(index)),
        Color::Spec(_) => None,
    };
    index.filter(|&index| index < 8)
         .map_or_else(|| resolve(color, true, palette), |index| palette.ansi[index + 8])
}

pub(super) fn mix_ink(ink: u32, background: u32, percent: u8) -> u32 {
    let alpha = (u32::from(percent.min(100)) * 255 + 50) / 100;
    [16, 8, 0].into_iter().fold(0, |color, shift| {
        let ink = (ink >> shift) & 255;
        let base = (background >> shift) & 255;
        color | (((ink * alpha + base * (255 - alpha) + 127) / 255) << shift)
    })
}

pub(super) fn contrast_floor(background: u32) -> f32 {
    // Match xterm's host contrast policy using the terminal's base surface.
    if luminance(background) >= 0.179_128_78 { 4.5 } else { 3. }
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
#[cfg(test)]
fn legible_foreground(foreground: u32, background: u32) -> u32 {
    legible_foreground_at(foreground, background, 4.5)
}

pub(super) fn legible_foreground_at(foreground: u32, background: u32, floor: f32) -> u32 {
    let background_luminance = luminance(background);
    let readable = |color| contrast(luminance(color), background_luminance) >= floor;
    if readable(foreground) {
        return foreground;
    }

    let lighter = luminance(foreground) >= background_luminance;
    let prefer = if lighter { 255 } else { 0 };
    let prefer_color = if lighter { 0xffffff } else { 0 };
    let target = if readable(prefer_color) { prefer } else { 255 - prefer };
    // xterm moves each channel 10% toward black or white on each step.
    let mut ink = foreground;
    while !readable(ink) {
        let next = [16, 8, 0].into_iter().fold(0, |color, shift| {
            let channel = (ink >> shift) & 255;
            let channel = if target == 0 {
                channel - channel.div_ceil(10)
            } else {
                channel + (255 - channel).div_ceil(10)
            };
            color | (channel << shift)
        });
        if next == ink {
            break;
        }
        ink = next;
    }
    ink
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

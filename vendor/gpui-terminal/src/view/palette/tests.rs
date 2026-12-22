//! Cell colours to RGB.

use super::*;
use crate::consts::{DEFAULT_BACKGROUND, DEFAULT_FOREGROUND};

const PALETTE: TerminalPalette = TerminalPalette { foreground: DEFAULT_FOREGROUND,
                                                   background: DEFAULT_BACKGROUND,
                                                   ansi:       crate::consts::ANSI_16,
                                                   cursor:     None,
                                                   selection:  None,
                                                   dim_foreground: None,
                                                   cursor_foreground: None,
                                                   selection_foreground: None, };

#[test]
fn true_colour_passes_through() {
    assert_eq!(resolve(Color::Spec(Rgb { r: 0x12,
                                         g: 0x34,
                                         b: 0x56, }),
                       true,
                       &PALETTE),
               0x123456);
}

#[test]
fn the_sixteen_named_colours_are_xterms() {
    assert_eq!(resolve(Color::Named(NamedColor::Red), true, &PALETTE),
               0xCD0000);
    assert_eq!(resolve(Color::Named(NamedColor::BrightWhite), false, &PALETTE),
               0xFFFFFF);
}

#[test]
fn scheme_defaults_depend_on_the_side_only_when_unnamed() {
    assert_eq!(resolve(Color::Named(NamedColor::Foreground), false, &PALETTE),
               DEFAULT_FOREGROUND);
    assert_eq!(resolve(Color::Named(NamedColor::Background), true, &PALETTE),
               DEFAULT_BACKGROUND);
    assert_eq!(resolve(Color::Named(NamedColor::DimRed), true, &PALETTE),
               DEFAULT_FOREGROUND);
    assert_eq!(resolve(Color::Named(NamedColor::DimRed), false, &PALETTE),
               DEFAULT_BACKGROUND);
}

#[test]
fn the_256_colour_palette_has_its_cube_and_grey_ramp() {
    assert_eq!(resolve(Color::Indexed(1), true, &PALETTE), 0xCD0000);
    assert_eq!(resolve(Color::Indexed(16), true, &PALETTE), 0x000000);
    assert_eq!(resolve(Color::Indexed(196), true, &PALETTE), 0xFF0000);
    assert_eq!(resolve(Color::Indexed(231), true, &PALETTE), 0xFFFFFF);
    assert_eq!(resolve(Color::Indexed(232), true, &PALETTE), 0x080808);
    assert_eq!(resolve(Color::Indexed(255), true, &PALETTE), 0xEEEEEE);
}

#[test]
fn a_host_palette_replaces_the_sixteen_and_the_defaults() {
    let mut ansi = crate::consts::ANSI_16;
    ansi[1] = 0xAA0000;
    ansi[9] = 0xFF5555;
    let host = TerminalPalette { foreground: 0x111111,
                                 background: 0xFAFAFA,
                                 ansi,
                                 ..PALETTE };
    assert_eq!(resolve(Color::Named(NamedColor::Red), true, &host),
               0xAA0000);
    assert_eq!(resolve(Color::Indexed(9), false, &host), 0xFF5555);
    assert_eq!(resolve(Color::Named(NamedColor::Foreground), false, &host),
               0x111111);
    assert_eq!(resolve(Color::Named(NamedColor::Background), true, &host),
               0xFAFAFA);
    assert_eq!(resolve(Color::Named(NamedColor::DimRed), false, &host),
               0xFAFAFA);
    // Beyond the sixteen, the 256-colour palette is fixed.
    assert_eq!(resolve(Color::Indexed(196), true, &host), 0xFF0000);
}

#[test]
fn light_palette_keeps_cli_text_legible_on_default_and_explicit_surfaces() {
    use super::{contrast, legible_foreground, luminance};

    for (ink, surface) in [
        (0x333333, 0x3b3b3b),
        (0xffdb9e, 0xe8ebed),
        (0xa9c8ff, 0xe8ebed),
        (0xbde194, 0xe8ebed),
    ] {
        let adjusted = legible_foreground(ink, surface);
        assert!(contrast(luminance(adjusted), luminance(surface)) >= 4.5);
        assert_ne!(adjusted, ink);
    }
    assert_eq!(legible_foreground(0xf1f3f7, 0x3b3b3b), 0xf1f3f7);
    assert_eq!(legible_foreground(0x254e9e, 0xe8ebed), 0x254e9e);
}


#[test]
fn contrast_and_dim_match_xterm_examples() {
    assert_eq!(contrast_floor(0x24273a), 3.);
    assert_eq!(contrast_floor(0xffffff), 4.5);
    assert_eq!(legible_foreground_at(0x555555, 0, 3.), 0x666666);
    assert_eq!(legible_foreground_at(0xcccccc, 0xffffff, 4.5), 0x767676);
    assert_eq!(mix_ink(0xcad3f5, 0x24273a, 50), 0x777d98);
}

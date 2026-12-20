//! A cell's colours: inverse, the cursor and the selection.

use super::{cell_colors, glyph_fit_scale, is_prompt_border};
use crate::TerminalPalette;

const FG: u32 = 0x111111;
const BG: u32 = 0xEEEEEE;

#[test]
#[ignore = "timing benchmark of terminal row preparation"]
fn benchmark_terminal_row_preparation() {
    use std::{hint::black_box, time::Instant};
    use crate::{Grid, GridSize, TerminalStyle};
    use gpui_kit::px;

    let mut grid = Grid::new(GridSize { columns: 160, rows: 60 });
    for _ in 0..58 {
        grid.feed(b"\x1b[34;47minfo\x1b[0m continued \x1b[33;47mwarning\x1b[0m working tree updated -- local fixture\r\n");
    }
    let mut style = TerminalStyle::new("monospace", px(13.));
    style.ensure_text_contrast = true;
    let grid = parking_lot::Mutex::new(grid);
    for concurrent in [false, true] {
        use std::sync::{Barrier, atomic::{AtomicBool, Ordering}};
        let done = AtomicBool::new(false);
        let ready = Barrier::new(2);
        std::thread::scope(|scope| {
            let parser = concurrent.then(|| scope.spawn(|| {
                let mut waits = Vec::new();
                ready.wait();
                while !done.load(Ordering::Relaxed) {
                    let started = Instant::now();
                    let mut grid = grid.lock();
                    waits.push(started.elapsed());
                    grid.feed(b"\x1b[34;47minfo\x1b[0m local fixture\r\n");
                    drop(grid);
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                waits
            }));
            if concurrent {
                ready.wait();
            }
            let mut waits = Vec::with_capacity(400);
            let mut preparation = Vec::with_capacity(400);
            let mut spans = 0;
            for _ in 0..400 {
                let started = Instant::now();
                let grid = grid.lock();
                waits.push(started.elapsed());
                let started = Instant::now();
                let frame = black_box(super::rows(&grid, true, &style.palette, None, None, None, &style));
                let elapsed = started.elapsed();
                drop(grid);
                preparation.push(elapsed);
                spans += frame.iter().map(Vec::len).sum::<usize>();
            }
            done.store(true, Ordering::Relaxed);
            fn timings(mut samples: Vec<std::time::Duration>) -> Option<(std::time::Duration, std::time::Duration)> {
                if samples.is_empty() {
                    return None;
                }
                samples.sort_unstable();
                Some((samples[samples.len() / 2], samples[(samples.len() * 95).div_ceil(100) - 1]))
            }
            let parser_wait = parser.and_then(|task| timings(task.join().unwrap()));
            println!("parser={concurrent}: spans={spans}, render wait {:?}, render under lock {:?}, parser wait {parser_wait:?}",
                timings(waits), timings(preparation));
        });
    }
}

#[test]
fn prompt_border_accepts_only_eight_or_more_contiguous_rule_cells() {
    assert!(is_prompt_border(" \t─────────\u{2003} ".chars()));
    assert!(is_prompt_border("────────".chars()));
    for row in ["", "       ", "─────── ", "────────x", "──────── ─"] {
        assert!(!is_prompt_border(row.chars()), "{row:?}");
    }
}

#[test]
fn a_one_cell_glyph_keeps_its_font_size() {
    assert_eq!(glyph_fit_scale(8.5, 8.5), None);
    assert_eq!(glyph_fit_scale(8.51, 8.5), None);
    assert_eq!(glyph_fit_scale(10., 8.5), Some(0.8));
}

fn swapping() -> TerminalPalette {
    TerminalPalette::default()
}

fn coloured() -> TerminalPalette {
    TerminalPalette { cursor: Some(0x00FF00),
                      selection: Some(0x0000FF),
                      ..TerminalPalette::default() }
}

#[test]
fn a_plain_cell_keeps_its_colours() {
    assert_eq!(cell_colors(FG, BG, false, false, false, &coloured()),
               (FG, BG));
}

#[test]
fn without_palette_colours_the_cursor_and_selection_swap_the_cell() {
    assert_eq!(cell_colors(FG, BG, false, true, false, &swapping()),
               (BG, FG));
    assert_eq!(cell_colors(FG, BG, false, false, true, &swapping()),
               (BG, FG));
    assert_eq!(cell_colors(FG, BG, true, false, false, &swapping()),
               (BG, FG),
               "inverse");
}

#[test]
fn palette_colours_go_behind_the_cursor_and_selection() {
    assert_eq!(cell_colors(FG, BG, false, true, false, &coloured()),
               (FG, 0x00FF00));
    assert_eq!(cell_colors(FG, BG, false, false, true, &coloured()),
               (FG, 0x0000FF));
    assert_eq!(cell_colors(FG, BG, false, true, true, &coloured()),
               (FG, 0x00FF00),
               "the cursor shows over a selection");
}

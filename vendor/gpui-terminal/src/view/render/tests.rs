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
                let frame = black_box(super::rows(&grid, grid.visible_cursor(), &style.palette, None, None, None, &style));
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
    assert_eq!(glyph_fit_scale(8.5, 8.5, true), None);
    assert_eq!(glyph_fit_scale(8.51, 8.5, true), None);
    assert_eq!(glyph_fit_scale(10., 8.5, false), None);
    assert_eq!(glyph_fit_scale(10., 8.5, true), Some(0.85));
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


#[test]
fn renders_ansi_intensity_colors_and_resets_from_pty_bytes() {
    use crate::{Grid, GridSize, TerminalStyle};
    use gpui_kit::px;

    let mut grid = Grid::new(GridSize { columns: 16, rows: 2 });
    grid.feed(b"A\x1b[2mB\x1b[22mC\x1b[1;31mD\x1b[0;38;5;244;2mE\x1b[0;38;2;36;68;100;2mF\x1b[0;8mG\x1b[28mH");
    let mut style = TerminalStyle::new("monospace", px(13.));
    style.palette.foreground = 0xffffff;
    style.palette.background = 0;
    let row_inks = |style: &TerminalStyle| {
        super::row_spans(&grid, 0, None, None, &style.palette, None, style, None)
            .into_iter()
            .flat_map(|span| {
                let ink = span.foreground;
                span.text.chars().map(move |text| (text, ink)).collect::<Vec<_>>()
            })
            .take(8)
            .collect::<Vec<_>>()
    };
    assert_eq!(row_inks(&style), [
        ('A', 0xffffff), ('B', 0x808080), ('C', 0xffffff), ('D', style.palette.ansi[9]),
        ('E', 0x404040), ('F', 0x122232), ('G', 0), ('H', 0xffffff),
    ]);
    style.palette.dim_foreground = Some(0x345678);
    style.bold_bright_colors = false;
    assert_eq!(row_inks(&style)[1..6], [
        ('B', 0x345678), ('C', 0xffffff), ('D', style.palette.ansi[1]),
        ('E', 0x404040), ('F', 0x122232),
    ]);
}

#[test]
fn custom_selected_and_cursor_ink_take_precedence_over_dim() {
    use crate::{Grid, GridSize, TerminalStyle};
    use gpui_kit::px;

    let mut grid = Grid::new(GridSize { columns: 8, rows: 2 });
    grid.feed(b"\x1b[2mAB");
    grid.start_selection(0, 0);
    grid.update_selection(0, 0);
    let mut style = TerminalStyle::new("monospace", px(13.));
    style.palette.selection = Some(0x111122);
    style.palette.selection_foreground = Some(0xccccdd);
    style.palette.cursor = Some(0xeeeeff);
    style.palette.cursor_foreground = Some(0x123456);
    let row = super::row_spans(&grid, 0, Some((1, 0)), grid.selection_range(), &style.palette, None, &style, None);
    assert_eq!((row[0].foreground, row[0].background), (0xccccdd, 0x111122));
    assert_eq!((row[1].foreground, row[1].background), (0x123456, 0xeeeeff));
}


#[test]
fn accented_clusters_and_styled_links_keep_their_grid_cells() {
    use crate::{Grid, GridSize, TerminalStyle};
    use gpui_kit::px;

    let mut grid = Grid::new(GridSize { columns: 20, rows: 5 });
    grid.feed("Angelos \x1b[31mã\x1b[0m a\u{0303} é\r\n\x1b[4mhttps://example.com/angelo-h\x1b[0m".as_bytes());

    let style = TerminalStyle::new("monospace", px(13.5));
    let row = super::row_spans(&grid, 0, None, None, &style.palette, None, &style, None);
    for accent in ["ã", "a\u{0303}", "é"] {
        let span = row.iter().find(|span| span.text == accent).unwrap();
        assert_eq!(span.cells, 1, "{accent}");
    }
    assert_eq!(row.iter().map(|span| span.cells).sum::<usize>(), 20);

    for (column, row) in [(8, 1), (2, 2)] {
        let link = super::super::links::link_at(&grid, column, row).unwrap();
        let spans = super::row_spans(&grid, row, None, None, &style.palette, Some(link.columns), &style, None);
        assert_eq!(spans.iter().map(|span| span.cells).sum::<usize>(), 20);
        assert!(spans.iter().any(|span| span.hovered));
    }
    grid.start_selection(0, 1);
    grid.update_selection(7, 2);
    assert_eq!(grid.selection_text().as_deref(), Some("https://example.com/angelo-h"));
}

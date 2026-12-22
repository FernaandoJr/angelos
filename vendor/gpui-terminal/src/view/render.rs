//! Drawing the grid: a plain cell grid of text runs, not a native surface.
//!
//! Runs on every frame, so it reads the grid and nothing else - no I/O, no
//! font enumeration. Cell measurement is memoised on the view.

use alacritty_terminal::{term::cell::Flags, vte::ansi::{Color, NamedColor}};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Context, Div, InteractiveElement, IntoElement, MouseButton, ParentElement, Render,
    Styled, Window, canvas, div, px, rgb,
};

use super::{TerminalPalette, TerminalView, palette};
use crate::{Grid, Transport};

impl<T: Transport> Render for TerminalView<T> {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            self.paint_window = HasWindowHandle::window_handle(_window).ok().and_then(|handle| {
                match handle.as_raw() {
                    RawWindowHandle::Win32(handle) => Some(handle),
                    _ => None,
                }
            });
        }
        let metrics = self.cell_metrics(cx);
        let grid_left = f32::from(self.origin.x);
        let scale = _window.scale_factor();
        let colors = self.style.palette;
        let blink = self.focus.is_focused(_window) && _window.is_window_active()
            && self.terminal.with_grid(|grid| grid.cursor_blinks() && grid.visible_cursor().is_some());
        let show_cursor = self.show_cursor_phase(blink, cx);
        let prompt_background = self.prompt_input
            .and_then(|input| input.bordered_prompt_background)
            .map(|background| self.style.light_prompt_background.unwrap_or(background));
        let history_background = self.prompt_input
            .and_then(|input| input.history_prompt_background)
            .zip(self.style.light_prompt_background);
        let (background, rows) = self.terminal.with_grid(|grid| {
            (
                viewport_background(grid, &colors),
                rows(grid, show_cursor, &colors, prompt_background, history_background, self.hover_link, &self.style),
            )
        });
        let view = cx.weak_entity();
        #[cfg(windows)]
        let native_input = (self.focus.clone(), super::native_input::NativeInput(view.clone()));
        // Covers the pane, to learn the bounds the grid is laid out in.
        let fit = canvas(move |bounds, window, cx| {
                             // Gone only if the view was dropped mid-frame, in
                             // which case there is nothing left to size.
                             let _ = view.update(cx, |view, cx| view.fit(bounds, window, cx));
                         },
                         move |_, _, _window, _cx| {
                             #[cfg(windows)]
                             _window.handle_input(&native_input.0, native_input.1, _cx);
                         }).absolute()
                                         .size_full();

        #[cfg(windows)]
        let preedit = self.preedit.as_ref().zip(self.terminal.with_grid(|grid| grid.cursor_in_view()))
            .filter(|_| self.focus.is_focused(_window))
            .map(|((text, _), (column, row))| {
                div().absolute().left(px(column as f32 * metrics.width)).top(px(row as f32 * metrics.height))
                    .bg(rgb(colors.background)).text_color(rgb(colors.foreground)).underline()
                    .child(text.clone())
            });
        #[cfg(not(windows))]
        let preedit: Option<Div> = None;

        let link_menu = self.link_popover(cx);
        div().relative()
             .flex()
             .flex_col()
             .size_full()
             .overflow_hidden()
             .track_focus(&self.focus)
             .when(self.hover_link.is_some(), |pane| pane.cursor_pointer())
             .font_family(self.style.font_family.clone())
             .font_weight(self.style.regular_weight)
             .text_size(self.style.font_size)
             // Rows exactly one measured cell tall, whatever line height the
             // host's theme sets - otherwise the rows drawn and the rows the
             // program was told it has drift apart.
             .line_height(px(metrics.height))
             .bg(rgb(background))
             .p(self.style.padding)
             .on_mouse_down(MouseButton::Left, cx.listener(Self::on_left_down))
             .on_mouse_up(MouseButton::Left, cx.listener(Self::on_left_up))
             .on_mouse_move(cx.listener(Self::on_mouse_move))
             .on_scroll(cx.listener(Self::on_scroll))
             .on_drop(cx.listener(|this, paths: &gpui_kit::ExternalPaths, window, cx| {
                 if this.prompt_input.is_some_and(|profile| profile.accept_file_paths) {
                     this.focus.focus(window, cx);
                     this.paste_paths(paths.paths(), cx);
                 }
             }))
             .child(div().relative().flex().flex_col().size_full().child(fit)
             .children(rows.into_iter().enumerate().map(|(row_index, spans)| {
                 let row_fill = spans.first().zip(spans.last())
                     .filter(|(first, last)| first.background == last.background && first.background != background)
                     .map(|(first, _)| first.background);
                 let gutter = self.style.padding.to_pixels(_window.rem_size());
                 let mut column = 0;
                 let edge = |column: usize| {
                     ((grid_left + column as f32 * metrics.width) * scale).round() / scale
                         - grid_left
                 };
                 div().relative().w_full().h(px(metrics.height)).flex_shrink_0()
                     .when_some(row_fill, |row, fill| {
                         let top = if row_index == 0 { -gutter } else { px(0.) };
                         row.child(div().absolute()
                             .left(-gutter - px(1. / scale)).right(-gutter)
                             .top(top).bottom_0().bg(rgb(fill)))
                     })
                     .children(spans.into_iter().map(|span| {
                         // Adjacent spans share the same physical pixel boundary,
                         // even when their widths or font runs differ.
                         let left = edge(column);
                         column += span.cells;
                         let right = edge(column);
                         render_span(span, right - left, &self.style, _window)
                             .absolute().left(px(left)).top(px(0.)).h_full()
                     }))
             }))
             .children(preedit)
             .children(link_menu))
             .children(self.input_error.iter().map(|error| {
                 div().absolute().bottom_0().right_0().max_w_full().px_2().py_1()
                     .bg(rgb(0x583039)).text_color(rgb(0xffffff)).child(match error {
                         super::entity::TerminalInputNotice::ProtectedPasteRequired => self.style.paste_requires_protection.clone(),
                         super::entity::TerminalInputNotice::FilePathRejected => self.style.file_path_rejected.clone(),
                         super::entity::TerminalInputNotice::ImageLimit => self.style.image_limit.clone(),
                         super::entity::TerminalInputNotice::PreparingImage => self.style.preparing_image.clone(),
                         super::entity::TerminalInputNotice::ImageFailed(detail) => {
                             format!("{} {detail}", self.style.image_failed).into()
                         }
                         super::entity::TerminalInputNotice::External(detail) => format!("{} {detail}", self.style.input_failed).into(),
                     })
             }))
    }
}

impl<T: Transport> TerminalView<T> {
    /// The solid background used around the terminal grid.
    pub fn background(&self) -> u32 {
        self.terminal.with_grid(|grid| viewport_background(grid, &self.style.palette))
    }
}

/// Full-screen programs may paint the entire grid with an explicit fill.
/// Extend a uniform fill at the corners to the padding and fractional cells.
fn viewport_background(grid: &Grid, colors: &TerminalPalette) -> u32 {
    let size = grid.size();
    let background_at = |row, column| {
        let cell = grid.row_cells(row).nth(column)?;
        if cell.flags.contains(Flags::INVERSE) || cell.bg == Color::Named(NamedColor::Background) {
            return None;
        }
        Some(palette::resolve(cell.bg, false, colors))
    };
    let bottom = size.rows - 1;
    let right = size.columns - 1;
    if let Some(background) = background_at(0, 0)
        && [(0, right), (bottom, 0), (bottom, right)]
            .into_iter()
            .all(|(row, column)| background_at(row, column) == Some(background))
    {
        return background;
    }
    colors.background
}

/// One run of cells that share colours and attributes.
struct Span {
    text:       String,
    cells:      usize,
    ascii:      bool,
    horizontal_rule: bool,
    hovered: bool,
    foreground: u32,
    background: u32,
    flags:      Flags,
}

fn is_prompt_border(chars: impl Iterator<Item = char>) -> bool {
    let mut chars = chars.skip_while(|ch| ch.is_whitespace());
    let mut rules = 0;
    for ch in chars.by_ref() {
        if ch != '─' {
            return rules >= 8 && ch.is_whitespace() && chars.all(char::is_whitespace);
        }
        rules += 1;
    }
    rules >= 8
}

/// Every visible row, in `colors`, the cursor drawn only while its row is
/// in view.
fn rows(grid: &Grid, show_cursor: bool, colors: &TerminalPalette, prompt_background: Option<u32>, history_background: Option<(u32, u32)>, hover: Option<(usize, usize)>, style: &super::TerminalStyle) -> Vec<Vec<Span>> {
    let cursor = if show_cursor { grid.visible_cursor() } else { None };
    let selection = grid.selection_range();
    let prompt = prompt_background.and_then(|background| {
        let (_, cursor_row) = grid.cursor_in_view()?;
        if grid.display_offset() != 0 {
            return None;
        }
        let row_chars = |row| grid.row_cells(row).map(|cell| cell.c);
        let rule = |row| is_prompt_border(row_chars(row));
        let top = (0..cursor_row).rev().find(|&row| rule(row))?;
        let bottom = (cursor_row + 1..grid.size().rows).find(|&row| rule(row))?;
        (row_chars(top + 1).find(|ch| !ch.is_whitespace()) == Some('›'))
            .then_some((top..=bottom, background))
    });
    (0..grid.size().rows).map(|row| {
        let mut palette = *colors;
        if let Some((range, background)) = &prompt
            && range.contains(&row)
        {
            if row == *range.start() || row == *range.end() {
                return vec![Span {
                    text: String::new(),
                    cells: grid.size().columns,
                    ascii: true,
                    horizontal_rule: false,
                    hovered: false,
                    foreground: colors.foreground,
                    background: *background,
                    flags: Flags::empty(),
                }];
            }
            palette.background = *background;
        }
        row_spans(grid, row, cursor, selection, &palette, hover.filter(|(_, y)| *y == row).and_then(|(x, _)| super::links::link_at(grid, x, row).map(|link| link.columns)), style, history_background)
    }).collect()
}

/// A cell's foreground and background: its own, inverted when it asks to
/// be; then the cursor's and the selection's - the palette's colour behind
/// the cell when it sets one, else the cell's colours swapped.
pub(super) fn cell_colors(foreground: u32, background: u32, inverse: bool, cursor: bool,
                          selected: bool, colors: &TerminalPalette)
                          -> (u32, u32) {
    let (mut foreground, mut background) = if inverse {
        (background, foreground)
    }
    else {
        (foreground, background)
    };
    let mut mark = |active: bool, color: Option<u32>, ink: Option<u32>| {
        if !active {
            return;
        }
        match color {
            Some(color) => background = color,
            None => std::mem::swap(&mut foreground, &mut background),
        }
        if let Some(ink) = ink {
            foreground = ink;
        }
    };
    mark(selected, colors.selection, colors.selection_foreground);
    mark(cursor, colors.cursor, colors.cursor_foreground);
    (foreground, background)
}

fn row_spans(grid: &Grid, row: usize, cursor: Option<(usize, usize)>,
              selection: Option<alacritty_terminal::selection::SelectionRange>, colors: &TerminalPalette, hover: Option<std::ops::Range<usize>>, style: &super::TerminalStyle, history_background: Option<(u32, u32)>)
              -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let mut last_ink = None;
    let floor = style.contrast_floor(style.palette.background);
    for (column, cell) in grid.row_cells(row).enumerate() {
        // The second column of a wide character is a placeholder; the glyph
        // before it already covers it.
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let inverse = cell.flags.contains(Flags::INVERSE);
        let is_cursor = Some((column, row)) == cursor;
        let selected = selection.is_some_and(|range| range.contains(grid.point_at(column, row)));
        let dim = cell.flags.contains(Flags::DIM) && !selected && !is_cursor;
        // Inverse is applied before styling the visible ink, as in xterm.
        let bright = style.bold_bright_colors && cell.flags.contains(Flags::BOLD);
        let mut foreground = if bright && !inverse {
            palette::bold_foreground(cell.fg, colors)
        } else {
            palette::resolve(cell.fg, true, colors)
        };
        let mut background = if bright && inverse {
            palette::bold_foreground(cell.bg, colors)
        } else {
            palette::resolve(cell.bg, false, colors)
        };
        if let Some((original, themed)) = history_background
            && !inverse && background == original
        {
            background = themed;
            if foreground == 0xeeeeee {
                foreground = colors.foreground;
            }
        }
        let (foreground, background) = cell_colors(foreground,
                                                   background,
                                                   inverse,
                                                   is_cursor,
                                                   selected,
                                                   colors);
        let hovered = hover.as_ref().is_some_and(|range| range.contains(&column));
        let link_override = hovered && !is_cursor && (!selected || colors.selection_foreground.is_none());
        let foreground = if link_override { colors.ansi[12] } else { foreground };
        let custom_dim = colors.dim_foreground.filter(|_| dim && !inverse && !link_override
            && cell.fg == Color::Named(NamedColor::Foreground));
        let foreground = custom_dim.unwrap_or(foreground);
        let skip_contrast = floor == 1. || cell.c.is_whitespace() || matches!(cell.c, '\u{2580}'..='\u{259f}');
        let foreground = if cell.flags.contains(Flags::HIDDEN) {
            background
        } else if dim || !skip_contrast {
            let key = (foreground, background, dim, custom_dim.is_some(), skip_contrast);
            match last_ink {
                Some((previous, ink)) if previous == key => ink,
                _ => {
                    let ink = if dim {
                        style.dimmed_ink(foreground, background, custom_dim.is_some(), floor / 2., skip_contrast)
                    } else {
                        palette::legible_foreground_at(foreground, background, floor)
                    };
                    last_ink = Some((key, ink));
                    ink
                }
            }
        } else {
            foreground
        };
        let cells = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
        // Proportional glyphs need their own spans so each starts on a grid column.
        let ascii = (!style.proportional_font || cell.c == ' ')
            && cell.c.is_ascii() && cells == 1 && cell.zerowidth().is_none();
        let horizontal_rule = cell.c == '─' && cells == 1 && cell.zerowidth().is_none();
        match spans.last_mut() {
            Some(span) if horizontal_rule && span.horizontal_rule
                && span.foreground == foreground && span.background == background =>
            {
                span.cells += 1;
            }
            Some(span)
                if !span.ascii && !span.horizontal_rule && span.cells < 2
                   && cell.c == ' ' && ascii
                   && (!style.proportional_font || !span.text.is_ascii())
                   && span.background == background
                   && !cell.flags.intersects(Flags::UNDERLINE | Flags::DOUBLE_UNDERLINE | Flags::STRIKEOUT)
                   && Some((column, row)) != cursor
                   && !selection.is_some_and(|range| range.contains(grid.point_at(column, row))) =>
            {
                // Give a narrow fallback glyph the adjacent blank cell.
                // Keep its text separate so the blank cannot affect shaping.
                span.cells += 1;
            }
            Some(span)
                if ascii && span.ascii
                   && span.foreground == foreground
                   && span.background == background
                   && span.flags == cell.flags
                   && span.hovered == hovered =>
            {
                span.text.push(cell.c);
                span.cells += cells;
            }
            _ => {
                let mut text = cell.c.to_string();
                if let Some(suffix) = cell.zerowidth() {
                    text.extend(suffix);
                }
                spans.push(Span { text,
                                   cells,
                                   ascii,
                                   horizontal_rule,
                                   hovered,
                                   foreground,
                                   background,
                                   flags: cell.flags });
            }
        }
    }
    spans
}

fn render_span(span: Span, span_width: f32, style: &super::TerminalStyle, window: &Window) -> Div {
    // Terminal cells own layout width. A fallback glyph, such as a warning
    // symbol or emoji, must not push the following text past the pane edge.
    let width = px(span_width);
    // A box-drawing rule spans the full cell. Font fallback and zoom
    // can give the glyph a narrower ink width and leave gaps.
    if span.horizontal_rule {
        return div().w(width).flex_shrink_0().flex().items_center()
            .bg(rgb(span.background))
            .child(div().w_full().h(px(1.)).bg(rgb(span.foreground)));
    }
    let text = gpui_kit::SharedString::from(span.text);
    let mut element = div().w(width)
                           .flex_shrink_0()
                           .whitespace_nowrap()
                           .text_color(rgb(span.foreground))
                           .bg(rgb(span.background))
                           .child(text.clone());
    if !span.ascii {
        let mut font = gpui_kit::font(style.font_family.clone());
        font.weight = if span.flags.contains(Flags::BOLD) { style.bold_weight } else { style.regular_weight };
        if span.flags.contains(Flags::ITALIC) {
            font.style = gpui_kit::FontStyle::Italic;
        }
        let run = gpui_kit::TextRun {
            len: text.len(), font, color: rgb(span.foreground).into(),
            background_color: None, underline: None, strikethrough: None,
        };
        let shaped = window.text_system().shape_line(text, style.font_size, &[run], None);
        if let Some(scale) = glyph_fit_scale(shaped.width.as_f32(), width.as_f32()) {
            element = element.text_size(px(style.font_size.as_f32() * scale));
        }
    }
    if span.flags.contains(Flags::BOLD) {
        element = element.font_weight(style.bold_weight);
    }
    if span.flags.contains(Flags::ITALIC) {
        element = element.italic();
    }
    if span.hovered || span.flags
           .intersects(Flags::UNDERLINE | Flags::DOUBLE_UNDERLINE)
    {
        element = element.underline();
    }
    if span.flags.contains(Flags::STRIKEOUT) {
        element = element.line_through();
    }
    element
}

fn glyph_fit_scale(advance: f32, cell_width: f32) -> Option<f32> {
    // Accented letters often occupy exactly one cell. Subtracting the padding
    // before checking overflow shrinks these letters and changes their baseline.
    // Allow for rounding between the font metrics and the shaped advance.
    (advance - cell_width > 1. / 64.)
        .then(|| (cell_width - 0.5).max(1.) / advance)
}

#[cfg(test)]
mod tests;

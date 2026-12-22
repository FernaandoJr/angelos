//! The size of one cell, and the arithmetic between pixels and cells.

use gpui_kit::{App, Pixels, Point, Size, font};

use super::TerminalStyle;
use crate::GridSize;
use crate::consts::FALLBACK_CELL_WIDTH;

/// One cell's size in pixels, measured from the font rather than guessed.
///
/// An overestimate reports more rows than fit, so whatever the program draws
/// at what it thinks is the bottom - an input box, a status line - lands
/// below the pane and never shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CellMetrics {
    pub(crate) width:  f32,
    pub(crate) height: f32,
    pub(crate) baseline: f32,
}

impl CellMetrics {
    pub(crate) fn measure(style: &TerminalStyle, cx: &App) -> Self {
        let text_system = cx.text_system();
        let mut regular_font = font(style.font_family.clone());
        regular_font.weight = style.regular_weight;
        regular_font.features = gpui_kit::FontFeatures::disable_ligatures();
        let font_id = text_system.resolve_font(&regular_font);
        let width = text_system.em_advance(font_id, style.font_size)
                               .map_or(FALLBACK_CELL_WIDTH, f32::from);
        let (height, baseline) = line_geometry(
            f32::from(text_system.ascent(font_id, style.font_size)),
            f32::from(text_system.descent(font_id, style.font_size)),
        );
        Self { width: width.max(1.), height, baseline }
    }

    /// How many whole cells fit in `bounds` - at least one each way, so a
    /// pane collapsed to nothing still leaves the program a terminal.
    pub(crate) fn grid_size(self, bounds: Size<Pixels>) -> GridSize {
        GridSize { columns: cells_in(f32::from(bounds.width), self.width).max(1),
                   rows:    cells_in(f32::from(bounds.height), self.height).max(1), }
    }

    /// The cell under `offset` (relative to the grid's top-left corner),
    /// clamped into a grid of `size`.
    pub(crate) fn cell_at(self, offset: Point<Pixels>, size: GridSize) -> (usize, usize) {
        let column = cells_in(f32::from(offset.x), self.width);
        let row = cells_in(f32::from(offset.y), self.height);
        (column.min(size.columns.saturating_sub(1)), row.min(size.rows.saturating_sub(1)))
    }

    pub(crate) fn pixels_to_lines(self, pixels: Pixels) -> f32 {
        f32::from(pixels) / self.height
    }
}

/// A row's height: the font's ascent and descent together, rounded up to a
/// whole pixel, so a glyph's descender can't reach into the row below and
/// rows don't drift apart over a tall grid.
///
/// The descent is taken by size. Platforms disagree on its sign: macOS's
/// text system reports it negative (below the baseline), so adding it as
/// given made every row shorter than its glyphs - lines overlapping, as if
/// squashed together.
pub(crate) fn line_geometry(ascent: f32, descent: f32) -> (f32, f32) {
    let glyph_height = ascent + descent.abs();
    let height = glyph_height.ceil().max(1.);
    // DirectWrite reports negative descent. Treat it as the distance below
    // the baseline here, just as we do when sizing the cell.
    let baseline = ascent + (height - glyph_height) / 2.;
    (height, baseline)
}

/// How many whole cells fit in `length`; a negative length (a point left of
/// or above the grid) fits none.
fn cells_in(length: f32, cell: f32) -> usize {
    (length.max(0.) / cell) as usize
}

#[cfg(test)]
mod tests;

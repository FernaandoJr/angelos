use std::ops::Range;

use gpui_kit::*;
use super::TerminalView;
use crate::Transport;

pub(super) struct NativeInput<T: Transport>(pub(super) gpui_kit::WeakEntity<TerminalView<T>>);

impl<T: Transport> InputHandler for NativeInput<T> {
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<UTF16Selection> {
        let range = self.0.read_with(cx, |view, _| {
            view.preedit.as_ref().map_or(0..0, |(_, selection)| selection.clone())
        }).ok()?;
        Some(UTF16Selection { range, reversed: false })
    }

    fn marked_text_range(&mut self, _: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        self.0.read_with(cx, |view, _| view.preedit.as_ref().map(|(text, _)| 0..text.encode_utf16().count())).ok().flatten()
    }

    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<String> {
        None
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        let modifiers = window.modifiers();
        let _ = self.0.update(cx, |view, cx| {
            if view.preedit.take().is_some() {
                cx.notify();
            }
            view.insert_native_text(text, modifiers, cx);
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        selected_range: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut App,
    ) {
        let len = text.encode_utf16().count();
        let selection = selected_range.unwrap_or(len..len);
        let _ = self.0.update(cx, |view, cx| {
            view.preedit = (!text.is_empty()).then(|| (SharedString::from(text.to_owned()), selection));
            cx.notify();
        });
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |view, cx| {
            if view.preedit.take().is_some() {
                cx.notify();
            }
        });
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        self.0.read_with(cx, |view, _| {
            let metrics = view.metrics?;
            let (column, row) = view.terminal.with_grid(|grid| grid.cursor_in_view())?;
            Some(Bounds {
                origin: view.origin + point(px(column as f32 * metrics.width), px(row as f32 * metrics.height)),
                size: size(px(metrics.width), px(metrics.height)),
            })
        }).ok().flatten()
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<usize> {
        None
    }
}

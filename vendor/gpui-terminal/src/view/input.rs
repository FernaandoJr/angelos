//! Keys, mouse, scroll, copy and paste: each translates a GPUI event into
//! transport input or a grid change, and does nothing else.

use gpui_kit::{
    ClipboardItem, Context, Keystroke, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollDelta, ScrollEvent, Window,
};

use super::TerminalView;
use crate::{
    KeyInput, MouseButton, MouseInput, Transport, key_to_bytes, mouse_to_bytes, paste_payload,
};

impl<T: Transport> TerminalView<T> {
    /// Copies the selection to the system clipboard, trailing whitespace
    /// trimmed from each line - the padding a grid row carries is not text
    /// the user selected.
    pub fn find_text(&mut self, query: &str, backwards: bool, cx: &mut Context<Self>) -> Option<(usize, usize)> {
        let found = self.terminal.with_grid_mut(|grid| grid.find_text(query, backwards));
        cx.notify();
        found
    }

    pub fn copy_selection(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.terminal.with_grid(|grid| grid.selection_text())
        else {
            return;
        };
        let text = text.lines()
                       .map(str::trim_end)
                       .collect::<Vec<_>>()
                       .join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    /// Writes the system clipboard's text to the terminal, bracketed when the
    /// program asked for bracketed paste. See [`paste_payload`].
    pub fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        self.try_paste_clipboard(cx);
    }

    fn try_paste_clipboard(&mut self, cx: &mut Context<Self>) -> bool {
        if self.exited() {
            return false;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return false;
        };
        let bracketed = self.terminal.with_grid(|grid| grid.bracketed_paste_mode())
            || (self.prompt_newline.is_some() && text.contains(['\r', '\n']));
        let Some(payload) = paste_payload(&text, bracketed) else {
            return false;
        };
        self.send_input(payload.as_bytes(), cx);
        true
    }

    /// Handles a keystroke typed while the view has focus. Whether it was the
    /// view's: the copy and paste chords (see [`clipboard_chord`]), and every
    /// key the program can be sent. Every other platform chord belongs to the
    /// app, and once the program has exited, so does every key.
    ///
    /// Runs ahead of the app's key bindings (see `TerminalView::new`), so a
    /// binding on the focus path - a framework's Tab, a host's Ctrl-C copy -
    /// can't take a key the program should get.
    pub(super) fn handle_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        match clipboard_chord(keystroke, cfg!(target_os = "macos")) {
            Some(Clipboard::Copy) => {
                self.copy_selection(cx);
                return true;
            }
            Some(Clipboard::Paste) => {
                self.paste_clipboard(cx);
                return true;
            }
            None => {}
        }
        if keystroke.modifiers.platform || self.exited() {
            return false;
        }
        let modifiers = keystroke.modifiers;
        if let Some(newline) = self.prompt_newline
            && !modifiers.alt
        {
            if modifiers.shift && !modifiers.control
                && (keystroke.key == "enter"
                    || (!cfg!(windows) && matches!(keystroke.key.as_str(), "space" | " ")))
            {
                self.send_input(&[newline], cx);
                return true;
            }
            let paste = (modifiers.control && !modifiers.shift && keystroke.key.eq_ignore_ascii_case("v"))
                || (modifiers.shift && !modifiers.control && keystroke.key == "insert");
            if paste && self.try_paste_clipboard(cx) {
                return true;
            }
        }
        // Windows commits printable text via WM_CHAR and IME, including keys
        // with no GPUI key name and AltGr (reported as Ctrl+Alt).
        #[cfg(windows)]
        if native_text_key(keystroke) {
            return false;
        }
        let input = KeyInput { key:      &keystroke.key,
                               key_char: keystroke.key_char.as_deref(),
                               control:  keystroke.modifiers.control,
                               alt:      keystroke.modifiers.alt,
                               shift:    keystroke.modifiers.shift, };
        let Some(bytes) = key_to_bytes(input)
        else {
            return false;
        };
        self.send_input(&bytes, cx);
        true
    }

    /// Scrolls back to the live screen before input goes to the program, as
    /// terminals do: what is typed shows where it lands.
    #[cfg(windows)]
    pub(super) fn insert_native_text(&mut self, text: &str, modifiers: gpui_kit::Modifiers,
                                     cx: &mut Context<Self>) {
        if text.is_empty() || self.exited() {
            return;
        }
        // Windows delivers printable space through WM_CHAR. Route it here
        // so that the keydown and text events cannot insert it twice.
        if text == " " && modifiers.shift && !modifiers.control && !modifiers.alt && !modifiers.platform
            && let Some(newline) = self.prompt_newline
        {
            self.send_input(&[newline], cx);
        } else {
            self.send_input(text.as_bytes(), cx);
        }
    }

    fn send_input(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        self.return_to_live_screen(cx);
        let result = self.terminal.write(bytes);
        self.report(result, cx);
    }

    fn return_to_live_screen(&mut self, cx: &mut Context<Self>) {
        if self.terminal.with_grid_mut(|grid| grid.scroll_to_bottom()) {
            cx.notify();
        }
    }

    pub(super) fn on_left_down(&mut self, event: &MouseDownEvent, window: &mut Window,
                               cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.opening_link = false;
        self.pending_mouse_click = None;
        if !event.modifiers.shift && (event.modifiers.control || event.modifiers.platform)
            && let Some((column, row)) = self.cell_at(event.position)
            && let Some(url) = self.terminal.with_grid(|grid| grid.hyperlink_at(column, row))
            && (url.starts_with("https://") || url.starts_with("http://"))
            && !url.contains(char::is_whitespace)
        {
            self.selecting = false;
            self.opening_link = true;
            cx.open_url(&url);
            return;
        }
        self.selecting = event.modifiers.shift || event.click_count > 1 || !self.mouse_reporting();
        if self.selecting {
            if let Some((column, row)) = self.cell_at(event.position) {
                self.terminal.with_grid_mut(|grid| grid.select_at(column, row, event.click_count));
                cx.notify();
            }
        } else {
            // Delay reporting the click until release so a drag can select
            // text without also interacting with the program underneath.
            self.pending_mouse_click = Some(event.position);
        }
    }

    pub(super) fn on_left_up(&mut self, event: &MouseUpEvent, _window: &mut Window,
                             cx: &mut Context<Self>) {
        if std::mem::take(&mut self.opening_link) {
            return;
        }
        self.selecting = false;
        if let Some(origin) = self.pending_mouse_click.take()
            && self.mouse_reporting()
            && self.cell_at(event.position).is_some()
        {
            self.mouse_button(origin, MouseButton::Left, true, cx);
            self.mouse_button(event.position, MouseButton::Left, false, cx);
        }
    }

    /// Extends the terminal selection once the pointer drags across cells.
    pub(super) fn on_mouse_move(&mut self, event: &MouseMoveEvent, _window: &mut Window,
                                cx: &mut Context<Self>) {
        if !event.dragging() {
            return;
        }
        let Some((column, row)) = self.cell_at(event.position) else {
            return;
        };
        if let Some(origin) = self.pending_mouse_click
            && let Some((start_column, start_row)) = self.cell_at(origin)
            && (start_column, start_row) != (column, row)
        {
            self.pending_mouse_click = None;
            self.selecting = true;
            self.terminal.with_grid_mut(|grid| grid.start_selection(start_column, start_row));
        }
        if self.selecting {
            self.terminal.with_grid_mut(|grid| grid.update_selection(column, row));
            cx.notify();
        }
    }

    /// A mouse-aware program gets one wheel report per scroll event, in the
    /// direction scrolled. Otherwise the wheel scrolls the view through the
    /// scrollback, by the lines scrolled - see [`Self::whole_lines`].
    pub(super) fn on_scroll(&mut self, event: &ScrollEvent, _window: &mut Window,
                            cx: &mut Context<Self>) {
        let Some(metrics) = self.metrics
        else {
            return;
        };
        let lines = match event.delta {
            ScrollDelta::Lines(delta) => delta.y,
            ScrollDelta::Pixels(delta) => metrics.pixels_to_lines(delta.y),
        };
        if lines == 0. {
            return;
        }
        if !self.mouse_reporting() {
            // Up the wheel is back into the scrollback.
            let rows = self.whole_lines(lines);
            if rows != 0
               && self.terminal
                      .with_grid_mut(|grid| grid.scroll_display(rows))
            {
                cx.notify();
            }
            return;
        }
        let button = if lines > 0. {
            MouseButton::WheelUp
        }
        else {
            MouseButton::WheelDown
        };
        self.mouse_button(event.position, button, true, cx);
    }

    /// The whole lines `lines` more of scrolling adds up to, keeping the
    /// fraction for the next event. A trackpad reports a few pixels at a
    /// time - a fraction of a line each - so rounding each event up to a line
    /// would scroll many times too fast. Turning back starts afresh, so a
    /// fraction left going one way doesn't eat into the other.
    fn whole_lines(&mut self, lines: f32) -> i32 {
        if self.scroll_remainder != 0. && self.scroll_remainder.signum() != lines.signum() {
            self.scroll_remainder = 0.;
        }
        self.scroll_remainder += lines;
        let whole = self.scroll_remainder.trunc();
        self.scroll_remainder -= whole;
        whole as i32
    }

    /// Sends a button to a program that turned on SGR mouse reporting.
    /// Without one listening, a left press starts a selection instead.
    fn mouse_button(&mut self, position: Point<Pixels>, button: MouseButton, pressed: bool,
                    cx: &mut Context<Self>) {
        let Some((column, row)) = self.cell_at(position)
        else {
            return;
        };
        let sgr = self.mouse_reporting();
        if !sgr {
            if button == MouseButton::Left && pressed {
                self.terminal
                    .with_grid_mut(|grid| grid.start_selection(column, row));
                cx.notify();
            }
            return;
        }
        let input = MouseInput { row,
                                 column,
                                 button,
                                 pressed };
        if let Some(bytes) = mouse_to_bytes(input, sgr) {
            let written = self.terminal.write(&bytes);
            self.report(written, cx);
        }
    }

    /// Whether mouse input goes to the program: it turned on SGR mouse
    /// reporting and is still running. A program that exits with reporting
    /// on leaves the mouse to the view - the wheel scrolls the scrollback
    /// and a press selects - rather than to no one.
    fn mouse_reporting(&self) -> bool {
        self.terminal.with_grid(|grid| grid.sgr_mouse_mode()) && !self.exited()
    }

    /// Whether the program has exited: input has nowhere to go, though the
    /// screen stays to read, select and copy.
    fn exited(&self) -> bool {
        self.terminal.exit_report().is_some()
    }

    /// The cell under a window position, or `None` before the first frame
    /// has measured one.
    fn cell_at(&self, position: Point<Pixels>) -> Option<(usize, usize)> {
        let metrics = self.metrics?;
        Some(metrics.cell_at(position - self.origin, self.terminal.size()))
    }
}

/// A clipboard chord the view handles itself rather than sending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Clipboard {
    Copy,
    Paste,
}

/// Whether `keystroke` is the platform's copy or paste chord: the platform
/// modifier with `c` or `v` (Cmd on macOS, Super elsewhere), and - off macOS,
/// where Ctrl-C belongs to the program - Ctrl-Shift-C and Ctrl-Shift-V, as
/// Linux terminals use.
pub(super) fn clipboard_chord(keystroke: &Keystroke, macos: bool) -> Option<Clipboard> {
    let modifiers = &keystroke.modifiers;
    let chord =
        modifiers.platform || (!macos && modifiers.control && modifiers.shift && !modifiers.alt);
    if !chord {
        return None;
    }
    match keystroke.key.to_ascii_lowercase().as_str() {
        "c" => Some(Clipboard::Copy),
        "v" => Some(Clipboard::Paste),
        _ => None,
    }
}

#[cfg(test)]
mod tests;

#[cfg(windows)]
fn native_text_key(key: &gpui_kit::Keystroke) -> bool {
    let modifiers = key.modifiers;
    let printable = key.key_char.as_deref()
        .is_some_and(|text| !text.is_empty() && text.chars().all(|ch| !ch.is_control()));
    if modifiers.control && modifiers.alt {
        return printable;
    }
    !modifiers.control && !modifiers.alt
        && (printable || key.key == "space" || key.key.chars().count() == 1)
}

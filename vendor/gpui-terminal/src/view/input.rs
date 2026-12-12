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
    /// Finds and selects a match in the current terminal buffer.
    pub fn find_text(&mut self, query: &str, backwards: bool, regex: bool, match_case: bool,
                     restart: bool, cx: &mut Context<Self>) -> std::result::Result<Option<(usize, usize)>, String> {
        let found = self.terminal.with_grid_mut(|grid| {
            if restart {
                grid.clear_selection();
            }
            grid.find_text(query, backwards, regex, match_case)
        });
        cx.notify();
        found
    }

    pub fn copy_selection(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.terminal.with_grid(|grid| grid.selection_text())
        else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    /// Writes the system clipboard's text to the terminal, bracketed when the
    /// program asked for bracketed paste. See [`paste_payload`].
    pub fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        self.try_paste_clipboard(cx);
    }

    fn try_paste_clipboard(&mut self, cx: &mut Context<Self>) -> bool {
        if self.exited() || self.attachment_pending {
            return false;
        }
        let Some(clipboard) = cx.read_from_clipboard() else {
            return false;
        };
        if let Some(profile) = self.prompt_input {
            if profile.accept_file_paths
                && let Some(paths) = clipboard.entries().iter().find_map(|entry| match entry {
                    gpui_kit::ClipboardEntry::ExternalPaths(paths) => Some(paths.paths()),
                    _ => None,
                })
            {
                self.paste_paths(paths, cx);
                return true;
            }
            if profile.accept_clipboard_images
                && let Some(image) = clipboard.entries().iter().find_map(|entry| match entry {
                    gpui_kit::ClipboardEntry::Image(image) => Some(image),
                    _ => None,
                })
            {
                self.paste_image(image.clone(), cx);
                return true;
            }
        }
        clipboard.text().is_some_and(|text| self.paste_text(&text, cx))
    }

    /// Presses Enter, for hosts that submit text they inserted themselves.
    pub fn send_enter(&mut self, cx: &mut Context<Self>) {
        if self.exited() || self.attachment_pending {
            return;
        }
        self.send_input(b"\r", cx);
    }

    /// Inserts a user-selected snippet without submitting it.
    pub fn insert_snippet(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.exited() || self.attachment_pending {
            return;
        }
        self.paste_text(text, cx);
    }

    /// Resets the local emulator's mouse and input modes. Keeps the process
    /// and its scrollback intact.
    pub fn reset_input_modes(&mut self, cx: &mut Context<Self>) {
        self.terminal.with_grid_mut(|grid| {
            grid.feed(b"\x1b[?1;1000;1002;1003;1004;1005;1006;1015;1016;2004l\x1b>");
        });
        self.selecting = false;
        self.stop_selection_scroll();
        self.pending_mouse_click = None;
        self.input_error = None;
        cx.notify();
    }

    fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let bracketed = self.terminal.with_grid(|grid| grid.bracketed_paste_mode())
            || (self.prompt_input.is_some_and(|profile| profile.bracket_multiline_paste)
                && text.contains(['\r', '\n']));
        if !bracketed && text.contains(['\r', '\n']) {
            self.input_error = Some("O programa não ativou a colagem multilinha protegida.".into());
            cx.notify();
            return true;
        }
        let Some(payload) = paste_payload(text, bracketed) else {
            return false;
        };
        self.send_input(payload.as_bytes(), cx);
        true
    }

    pub(super) fn paste_paths(&mut self, paths: &[std::path::PathBuf], cx: &mut Context<Self>) {
        if self.attachment_pending || self.exited() {
            return;
        }
        let mut quoted = Vec::with_capacity(paths.len());
        for path in paths {
            let Some(path) = path.to_str().filter(|path| !path.contains(char::is_control)) else {
                self.input_error = Some("Não foi possível inserir o caminho do arquivo.".into());
                cx.notify();
                return;
            };
            quoted.push(format!(r#""{}""#, path.replace('"', r#"\""#)));
        }
        self.paste_text(&quoted.join(" "), cx);
    }

    fn paste_image(&mut self, image: gpui_kit::Image, cx: &mut Context<Self>) {
        if self.attachment_pending {
            return;
        }
        if image.bytes.len() > 16 * 1024 * 1024 || self.attachments.len() >= 16 {
            self.input_error = Some("Limite de imagens da sessão atingido.".into());
            cx.notify();
            return;
        }
        self.attachment_pending = true;
        self.input_error = Some("Preparando imagem…".into());
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx.background_executor().spawn(async move {
                use std::io::Write;
                let suffix = format!(".{}", image.format.extension());
                let mut file = tempfile::Builder::new().prefix("angelos-image-").suffix(&suffix).tempfile()?;
                file.write_all(&image.bytes)?;
                Ok::<_, std::io::Error>(file.into_temp_path())
            }).await;
            let _ = view.update(cx, |view, cx| {
                view.attachment_pending = false;
                match result {
                    Ok(path) if !view.exited() => {
                        view.paste_paths(&[path.to_path_buf()], cx);
                        view.attachments.push(path);
                    }
                    Ok(_) => {}
                    Err(error) => view.input_error = Some(format!("Falha ao preparar imagem: {error}").into()),
                }
                cx.notify();
            });
        }).detach();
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
        if keystroke.key == "escape" && self.link_menu.take().is_some() {
            cx.notify();
            return true;
        }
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
        if self.attachment_pending {
            return true;
        }
        let modifiers = keystroke.modifiers;
        if let Some(profile) = self.prompt_input
            && !modifiers.alt
        {
            if modifiers.shift && !modifiers.control
                && (keystroke.key == "enter"
                    || (!cfg!(windows) && matches!(keystroke.key.as_str(), "space" | " ")))
            {
                self.send_input(profile.newline, cx);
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
        if text.is_empty() || self.exited() || self.attachment_pending {
            return;
        }
        // Windows delivers printable space through WM_CHAR. Route it here
        // so that the keydown and text events cannot insert it twice.
        if text == " " && modifiers.shift && !modifiers.control && !modifiers.alt && !modifiers.platform
            && let Some(profile) = self.prompt_input
        {
            self.send_input(profile.newline, cx);
        } else {
            self.send_input(text.as_bytes(), cx);
        }
    }

    fn send_input(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        self.show_cursor_on_input(cx);
        self.return_to_live_screen(cx);
        let result = self.terminal.write(bytes);
        let error = result.as_ref().err().map(|error| error.to_string().into());
        if self.input_error != error {
            self.input_error = error;
            cx.notify();
        }
        // Terminal output schedules its own repaint. Successful writes
        // that leave the viewport unchanged do not invalidate the grid.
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
        self.stop_selection_scroll();
        self.link_menu = None;
        self.pending_mouse_click = None;
        self.link_press = None;
        let direct = event.modifiers.control || event.modifiers.platform;
        if event.click_count == 1 && !event.modifiers.shift && !event.modifiers.alt
            && (direct || self.style.link_click != super::LinkClick::Modifier)
            && let Some(url) = self.link_at(event.position)
        {
            self.link_press = Some((event.position, url, direct));
        }
        cx.notify();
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
        self.stop_selection_scroll();
        if let Some((_, url, direct)) = self.link_press.take()
            && self.link_at(event.position).as_ref() == Some(&url)
        {
            self.pending_mouse_click = None;
            self.selecting = false;
            self.terminal.with_grid_mut(|grid| grid.clear_selection());
            if direct || self.style.link_click == super::LinkClick::Open {
                cx.open_url(&url);
            } else {
                self.link_menu = Some((event.position - self.origin, url));
            }
            cx.notify();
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
            let hover = self.link_at(event.position).and_then(|_| self.cell_at(event.position));
            if hover != self.hover_link {
                self.hover_link = hover;
                cx.notify();
            }
            return;
        }
        self.hover_link = None;
        let Some((column, row)) = self.cell_at(event.position) else { return };
        if self.link_press.as_ref().is_some_and(|(origin, _, _)| self.cell_at(*origin) != Some((column, row))) {
            self.link_press = None;
        }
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
            let rows = self.terminal.size().rows;
            match row {
                0 if rows > 1 => self.start_selection_scroll(1, column, cx),
                _ if rows > 1 && row == rows - 1 => self.start_selection_scroll(-1, column, cx),
                _ => self.stop_selection_scroll(),
            }
            cx.notify();
        }
    }

    fn stop_selection_scroll(&mut self) {
        self.drag_scroll_edge = None;
        self.drag_scroll = None;
    }

    fn start_selection_scroll(&mut self, direction: i32, column: usize, cx: &mut Context<Self>) {
        self.drag_scroll_edge = Some((direction, column));
        if self.drag_scroll.is_some() {
            return;
        }
        self.drag_scroll = Some(cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(55)).await;
                if view.update(cx, |view, cx| {
                    let Some((direction, column)) = view.drag_scroll_edge else { return false };
                    if !view.selecting { return false; }
                    let changed = view.terminal.with_grid_mut(|grid| {
                        if !grid.scroll_display(direction) { return false; }
                        let size = grid.size();
                        let row = if direction > 0 { 0 } else { size.rows.saturating_sub(1) };
                        grid.update_selection(column.min(size.columns.saturating_sub(1)), row);
                        true
                    });
                    if changed { cx.notify(); }
                    true
                }).ok() != Some(true) {
                    break;
                }
            }
        }));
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
    pub(super) fn cell_at(&self, position: Point<Pixels>) -> Option<(usize, usize)> {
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

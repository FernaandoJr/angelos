//! The view entity: its state, its pump, and what a host can ask of it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    App, Bounds, Context, EventEmitter, FocusHandle, Focusable, Pixels, Point, Subscription, Task,
    Window,
};

use super::TerminalStyle;
use super::metrics::CellMetrics;
use crate::{ConnectionState, Grid, Result, Terminal, TerminalEvent, Transport};

/// Input capabilities of a CLI prompt, supplied by the application.
#[derive(Clone, Copy)]
pub struct PromptInput {
    pub bordered_prompt_background: Option<u32>,
    pub history_prompt_background: Option<u32>,
    pub newline: &'static [u8],
    pub bracket_multiline_paste: bool,
    pub accept_file_paths: bool,
    pub accept_clipboard_images: bool,
}

#[derive(PartialEq)]
pub(super) enum TerminalInputNotice {
    ProtectedPasteRequired,
    FilePathRejected,
    ImageLimit,
    PreparingImage,
    ImageFailed(String),
    External(String),
}

/// Draws a [`Terminal`] and routes input to it.
///
/// Create it with `cx.new(|cx| TerminalView::new(terminal, style, cx))`, put
/// the entity in the element tree, and subscribe for [`TerminalEvent`]s. It
/// repaints itself when output arrives and sizes the terminal to whatever
/// bounds it is laid out in; the host does neither.
pub struct TerminalView<T> {
    pub(super) terminal:         Terminal<T>,
    pub(super) focus:            FocusHandle,
    base_font_size: Pixels,
    font_offset: Option<Pixels>,
    pub(super) style:            TerminalStyle,
    /// Measured for `style`, on the first render after it changed. Input
    /// handlers read it too, which is sound: an event only reaches the view
    /// after a frame has drawn it, and that frame measured.
    pub(super) metrics:          Option<CellMetrics>,
    #[cfg(windows)]
    pub(super) paint_window: Option<raw_window_handle::Win32WindowHandle>,
    /// Coalesce supplemental paint requests until GPUI renders this view.
    #[cfg(windows)]
    pub(super) paint_window_pending: bool,
    /// The grid's top-left corner in window coordinates, used to map mouse positions.
    pub(super) origin:           Point<Pixels>,
    /// Scrolling that hasn't yet added up to a whole line (see `on_scroll`).
    pub(super) scroll_remainder: f32,
    pub(super) selecting: bool,
    pub(super) drag_scroll: Option<Task<()>>,
    pub(super) drag_scroll_edge: Option<(i32, usize)>,
    pub(super) pending_mouse_click: Option<Point<Pixels>>,
    pub(super) link_press: Option<(Point<Pixels>, String, bool)>,
    pub(super) link_menu: Option<(Point<Pixels>, String)>,
    pub(super) hover_link: Option<(usize, usize)>,
    cursor_blink: Option<Task<()>>,
    cursor_on: bool,
    last_cursor_input: Option<Instant>,
    last_visible_cursor: Option<(usize, usize)>,
    cursor_hide: Option<Task<()>>,
    exit_reported:               bool,
    _pump:                       Task<()>,
    _keys:                       Subscription,
    #[cfg(windows)]
    pub(super) preedit: Option<(gpui_kit::SharedString, std::ops::Range<usize>)>,
    pub(super) input_error: Option<TerminalInputNotice>,
    pub(super) prompt_input: Option<PromptInput>,
    pub(super) attachment_pending: bool,
    pub(super) attachments: Vec<tempfile::TempPath>,
    host_shortcut:               Option<fn(&gpui_kit::Keystroke) -> bool>,
    connection_reported: Option<ConnectionState>,
}

impl<T: Transport> TerminalView<T> {
    pub fn new(terminal: Terminal<T>, style: TerminalStyle, cx: &mut Context<Self>) -> Self {
        let wake = terminal.wake();
        // A wake queued before this ran - output, or an exit, while the view
        // was being built - is still in the channel, so nothing is missed.
        let pump = cx.spawn(async move |view, cx| {
                         while wake.recv().await.is_ok() {
                             if view.update(cx, |view, cx| view.pump(cx)).is_err() {
                                 break;
                             }
                             // Coalesce PTY output so a flood cannot keep the UI executor
                             // running terminal work continuously.
                             cx.background_executor().timer(std::time::Duration::from_millis(16)).await;
                         }
                     });
        let focus = cx.focus_handle();
        let keys = Self::take_keys(focus.clone(), cx);
        Self { terminal,
               focus,
               base_font_size: style.font_size,
               font_offset: None,
               style,
               metrics: None,
               #[cfg(windows)]
               paint_window: None,
               #[cfg(windows)]
               paint_window_pending: false,
               origin: Point::default(),
               scroll_remainder: 0.,
               selecting: false,
               drag_scroll: None,
               drag_scroll_edge: None,
               pending_mouse_click: None,
               link_press: None,
               link_menu: None,
               hover_link: None,
               cursor_blink: None,
               cursor_on: true,
               last_cursor_input: None,
               last_visible_cursor: None,
               cursor_hide: None,
               exit_reported: false,
               _pump: pump,
               #[cfg(windows)]
               preedit: None,
               input_error: None,
               prompt_input: None,
               attachment_pending: false,
               attachments: Vec::new(),
               host_shortcut: None,
               connection_reported: None,
               _keys: keys }
    }

    /// Reserve selected keystrokes for the host application's key bindings.
    pub fn with_host_shortcuts(mut self, predicate: fn(&gpui_kit::Keystroke) -> bool) -> Self {
        self.host_shortcut = Some(predicate);
        self
    }

    /// Enable prompt editing for a command that accepts a dedicated newline
    /// sequence and bracketed multi-line paste. Leave normal shell input alone.
    pub fn with_prompt_editing(mut self, capabilities: PromptInput) -> Self {
        self.prompt_input = Some(capabilities);
        self
    }

    /// While the view has focus, its keystrokes come to it before the app's
    /// key bindings do: GPUI matches bindings before it calls key-down
    /// listeners, so a listener would lose Tab to a framework's focus
    /// cycling, or Ctrl-C to a host's copy. A keystroke the view takes (see
    /// `handle_key`) stops there; one it leaves - an app chord - goes on to
    /// the bindings as usual.
    fn take_keys(focus: FocusHandle, cx: &mut Context<Self>) -> Subscription {
        let view = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
              if !focus.is_focused(window) {
                  return;
              }
              let taken = view.update(cx, |view, cx| {
                                    !view.host_shortcut.is_some_and(|test| test(&event.keystroke))
                                        && view.handle_key(&event.keystroke, cx)
                                })
                              .unwrap_or(false);
              if taken {
                  cx.stop_propagation();
              }
          })
    }

    pub fn terminal(&self) -> &Terminal<T> {
        &self.terminal
    }

    pub fn style(&self) -> &TerminalStyle {
        &self.style
    }

    pub(super) fn cursor_for_frame(
        &mut self,
        grid: &Grid,
        active: bool,
        cx: &mut Context<Self>,
    ) -> Option<(usize, usize)> {
        // A TUI can hide, redraw and show its cursor in separate PTY writes.
        // Keep its last position across those writes, with a deadline for a sustained hide.
        const HIDE_DELAY: Duration = Duration::from_millis(64);
        let visible = grid.visible_cursor();
        let size = grid.size();
        if let Some(position) = visible.filter(|_| active && grid.display_offset() == 0) {
            self.last_visible_cursor = Some(position);
            self.cursor_hide = None;
        } else if !active
            || grid.display_offset() != 0
            || self.last_visible_cursor.is_some_and(|(column, row)| {
                column >= size.columns || row >= size.rows
            })
        {
            self.last_visible_cursor = None;
            self.cursor_hide = None;
        } else if self.last_visible_cursor.is_some() && self.cursor_hide.is_none() {
            self.cursor_hide = Some(cx.spawn(async move |view, cx| {
                cx.background_executor().timer(HIDE_DELAY).await;
                let _ = view.update(cx, |view, cx| {
                    view.last_visible_cursor = None;
                    view.cursor_hide = None;
                    cx.notify();
                });
            }));
        }

        let show = self.show_cursor_phase(active && grid.cursor_blinks(), cx);
        if show { visible.or(self.last_visible_cursor) } else { None }
    }

    fn show_cursor_phase(&mut self, blink: bool, cx: &mut Context<Self>) -> bool {
        const INTERVAL: Duration = Duration::from_millis(500);
        if !blink {
            self.cursor_blink = None;
            self.cursor_on = true;
        } else if self.cursor_blink.is_none() {
            self.cursor_blink = Some(cx.spawn(async move |view, cx| {
                cx.background_executor().timer(INTERVAL).await;
                let _ = view.update(cx, |view, cx| {
                    let recently_typed = view.last_cursor_input
                        .is_some_and(|input| input.elapsed() < INTERVAL);
                    view.cursor_on = recently_typed || !view.cursor_on;
                    view.cursor_blink = None;
                    cx.notify();
                });
            }));
        }
        self.cursor_on
    }

    #[cfg(test)]
    pub(super) fn cursor_phase_is_on(&self) -> bool {
        self.cursor_on
    }

    pub(super) fn show_cursor_on_input(&mut self, cx: &mut Context<Self>) {
        self.last_cursor_input = Some(Instant::now());
        if !self.cursor_on {
            self.cursor_on = true;
            cx.notify();
        }
    }

    /// Applies the style. Font changes remeasure and refit on the next frame.
    /// A no-op when `style` is the one already in use.
    pub fn set_style(&mut self, mut style: TerminalStyle, cx: &mut Context<Self>) {
        self.base_font_size = style.font_size;
        style.font_size = self.panel_font_size();
        self.update_style(style, cx);
    }

    pub fn zoom_font(&mut self, step: i8, cx: &mut Context<Self>) {
        self.font_offset = (step != 0).then(|| {
            gpui_kit::px((self.style.font_size.as_f32() + f32::from(step)).clamp(8., 32.))
                - self.base_font_size
        });
        let mut style = self.style.clone();
        style.font_size = self.panel_font_size();
        self.update_style(style, cx);
    }

    fn panel_font_size(&self) -> Pixels {
        self.font_offset.map_or(self.base_font_size, |offset| {
            gpui_kit::px((self.base_font_size + offset).as_f32().clamp(8., 32.))
        })
    }

    fn update_style(&mut self, style: TerminalStyle, cx: &mut Context<Self>) {
        if self.style != style {
            if self.style.font_family != style.font_family || self.style.font_size != style.font_size
                || self.style.regular_weight != style.regular_weight {
                self.metrics = None;
            }
            self.style = style;
            cx.notify();
        }
    }

    /// Hands what the transport delivered to the frame: a repaint if the grid
    /// changed, the program's requests as events, and the exit, once.
    fn pump(&mut self, cx: &mut Context<Self>) {
        if self.terminal.take_dirty() {
            cx.notify();
            #[cfg(windows)]
            if let Some(window) = self.paint_window && !self.paint_window_pending {
                use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_PAINT};
                // A synthesized WM_PAINT is dispatched only when the Windows
                // message queue is idle. Post one after invalidating so
                // keyboard and PTY traffic cannot starve presentation.
                // SAFETY: GPUI supplied the HWND and WM_PAINT carries no pointers.
                self.paint_window_pending =
                    unsafe { PostMessageW(window.hwnd.get() as _, WM_PAINT, 0, 0) } != 0;
            }
        }
        if let Some(error) = self.terminal.take_input_error() {
            self.input_error = Some(TerminalInputNotice::External(error.to_string()));
            cx.emit(TerminalEvent::TransportFailed(error));
            cx.notify();
        }
        for event in self.terminal.drain_events(&self.style.palette) {
            if self.style.clipboard_writes
                && let TerminalEvent::ClipboardStore(text) = &event
                && text.len() <= 1024 * 1024
            {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.clone()));
            }
            cx.emit(event);
        }
        if let Some(state) = self.terminal.connection_state()
            && self.connection_reported.replace(state) != Some(state)
        {
            cx.emit(TerminalEvent::ConnectionChanged(state));
        }
        if !self.exit_reported
           && let Some(report) = self.terminal.exit_report()
        {
            self.exit_reported = true;
            cx.emit(TerminalEvent::Exited(report));
        }
    }

    pub(super) fn cell_metrics(&mut self, cx: &App) -> CellMetrics {
        *self.metrics
             .get_or_insert_with(|| CellMetrics::measure(&self.style, cx))
    }

    /// Sizes the terminal to `bounds`, the space its grid was laid out in.
    ///
    /// Runs in prepaint, where the bounds are first known, so a size change
    /// cannot repaint the frame it is in - GPUI ignores a refresh asked for
    /// mid-draw. The refresh is deferred to after it instead.
    pub(super) fn fit(&mut self, bounds: Bounds<Pixels>, window: &mut Window,
                      cx: &mut Context<Self>) {
        self.origin = bounds.origin;
        let Some(metrics) = self.metrics
        else {
            return;
        };
        let size = metrics.grid_size(bounds.size);
        if size != self.terminal.size() {
            let resized = self.terminal.resize(size);
            self.report(resized, cx);
            window.defer(cx, |window, _| window.refresh());
        }
    }

    /// Hands a failed transport call to the host.
    pub(super) fn report(&self, result: Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = result {
            cx.emit(TerminalEvent::TransportFailed(Arc::new(error)));
        }
    }
}

impl<T: Transport> EventEmitter<TerminalEvent> for TerminalView<T> {}

impl<T: Transport> Focusable for TerminalView<T> {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

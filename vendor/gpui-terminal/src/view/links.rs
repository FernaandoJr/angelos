use std::ops::Range;

use gpui_icons::LucideIcon;
use gpui_kit::component::{Sizable, Theme, button::{Button, ButtonVariants}};
use gpui_kit::*;

actions!(terminal_links, [OpenLinkSettings]);

fn link_icon(icon: LucideIcon, color: Hsla) -> Svg {
    svg()
        .path(icon.asset_path())
        .size(px(13.))
        .text_color(color)
}

use super::TerminalView;
use crate::{Grid, Transport};

pub(super) struct Link {
    url: String,
    pub(super) columns: Range<usize>,
}

fn web_url(text: &str) -> bool {
    let host = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"));
    host.is_some_and(|host| {
        !host
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default()
            .is_empty()
            && !text.contains(|ch: char| ch.is_whitespace() || ch.is_control())
    })
}

pub(super) fn link_at(grid: &Grid, column: usize, row: usize) -> Option<Link> {
    if let Some(url) = grid.hyperlink_at(column, row).filter(|url| web_url(url)) {
        let same = |x| grid.hyperlink_at(x, row).as_deref() == Some(url.as_str());
        let start = (0..column)
            .rev()
            .take_while(|&x| same(x))
            .last()
            .unwrap_or(column);
        let end = (column + 1..grid.size().columns)
            .find(|&x| !same(x))
            .unwrap_or(grid.size().columns);
        return Some(Link {
            url,
            columns: start..end,
        });
    }
    let width = grid.size().columns;
    let wrapped = |row| {
        grid.row_cells(row).last().is_some_and(|cell| {
            cell.flags
                .contains(alacritty_terminal::term::cell::Flags::WRAPLINE)
        })
    };
    let first = (0..row)
        .rev()
        .take(16)
        .take_while(|&y| wrapped(y))
        .last()
        .unwrap_or(row);
    let last = (row..grid.size().rows - 1)
        .take(16)
        .take_while(|&y| wrapped(y))
        .last()
        .map_or(row, |y| y + 1);
    let chars: Vec<_> = (first..=last)
        .flat_map(|y| grid.row_cells(y).map(|cell| cell.c))
        .collect();
    let target = (row - first) * width + column;
    let separator = |ch: char| ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '`');
    let start = chars[..target]
        .iter()
        .rposition(|&ch| separator(ch))
        .map_or(0, |i| i + 1);
    let end = chars[target..]
        .iter()
        .position(|&ch| separator(ch))
        .map_or(chars.len(), |i| target + i);
    let token: String = chars[start..end].iter().collect();
    let offset = token.find("https://").or_else(|| token.find("http://"))?;
    let url = token[offset..].trim_end_matches(['.', ',', ';', '!', ')', ']', '}']);
    let start = start + token[..offset].chars().count();
    let end = start + url.chars().count();
    let row_start = (row - first) * width;
    (web_url(url) && (start..end).contains(&target)).then(|| Link {
        url: url.to_owned(),
        columns: start.saturating_sub(row_start)..(end - row_start).min(width),
    })
}

impl<T: Transport> TerminalView<T> {
    pub(super) fn link_at(&self, position: Point<Pixels>) -> Option<String> {
        let (x, y) = self.cell_at(position)?;
        self.terminal
            .with_grid(|grid| link_at(grid, x, y).map(|link| link.url))
    }

    pub(super) fn link_popover(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let (position, url) = self.link_menu.as_ref()?;
        let metrics = self.metrics?;
        let size = self.terminal.size();
        let width = (size.columns as f32 * metrics.width).min(336.);
        let left = position
            .x
            .as_f32()
            .clamp(0., (size.columns as f32 * metrics.width - width).max(0.));
        let y = position.y.as_f32();
        const MENU_HEIGHT: f32 = 80.;
        let top = if y >= MENU_HEIGHT {
            y - MENU_HEIGHT
        } else {
            y + metrics.height
        };
        let top = top.clamp(0., (size.rows as f32 * metrics.height - MENU_HEIGHT).max(0.));
        let theme = Theme::global(cx);
        let muted = theme.muted_foreground;
        let border = theme.border;
        let hover = theme.accent;
        let open = url.clone();
        let copy = url.clone();
        Some(
            div()
                .id("terminal-link-menu")
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .occlude()
                .text_color(theme.popover_foreground)
                .rounded_md()
                .border_1()
                .border_color(border)
                .bg(theme.popover)
                .p_2()
                .flex()
                .flex_col()
                .gap_1()
                .text_size(px(13.))
                .line_height(px(19.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.link_menu = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .p_1()
                        .border_b_1()
                        .border_color(border)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(muted)
                                .child(url.clone()),
                        )
                        .child(
                            Button::new("copy-link")
                                .ghost()
                                .xsmall()
                                .compact()
                                .accessibility_label(self.style.link_copy_label.clone())
                                .tooltip(self.style.link_copy_label.clone())
                                .child(link_icon(LucideIcon::Copy, muted))
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                }),
                        )
                        .child(
                            Button::new("terminal-link-settings")
                                .ghost()
                                .xsmall()
                                .compact()
                                .accessibility_label(self.style.link_settings_label.clone())
                                .tooltip(self.style.link_settings_label.clone())
                                .child(link_icon(LucideIcon::Settings, muted))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.link_menu = None;
                                    cx.notify();
                                    window.defer(cx, |window, cx| {
                                        window.dispatch_action(Box::new(OpenLinkSettings), cx)
                                    });
                                })),
                        ),
                )
                .child(
                    div()
                        .id("open-link")
                        .flex()
                        .items_center()
                        .gap_2()
                        .p_1()
                        .cursor_pointer()
                        .hover(move |item| item.bg(hover))
                        .child(link_icon(LucideIcon::ExternalLink, muted))
                        .child(div().flex_1().child(self.style.link_browser_label.clone()))
                        .child(div().text_xs().text_color(muted).child(self.style.link_modifier_hint.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.open_url(&open);
                            this.link_menu = None;
                            cx.notify();
                        })),
                ),
        )
    }
}

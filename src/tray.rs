use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr,
    time::Duration,
};

use gpui_kit::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    System::Threading::{
        CreateEventW, EVENT_MODIFY_STATE, OpenEventW, SetEvent, WaitForSingleObject,
    },
    UI::{
        HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            DestroyIcon, HICON, HTCLOSE, HTMAXBUTTON, HTMINBUTTON, ICON_BIG, ICON_SMALL, IDC_HAND,
            IMAGE_ICON, LoadCursorW, LoadImageW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
            SW_HIDE, SW_SHOW, SendMessageW, SetCursor, ShowWindowAsync, WM_NCDESTROY, WM_SETCURSOR,
            WM_SETICON,
        },
    },
};

use crate::{
    diagnostics,
    i18n::{Language, translate},
    updates::UpdateCheckSource,
    workspace::Workspace,
};

struct DesktopTray {
    icon: Option<TrayIcon>,
    workspace: WeakEntity<Workspace>,
    activate: OwnedHandle,
    open: MenuItem,
    updates: MenuItem,
    quit: MenuItem,
    language: Language,
    confirm_quit: bool,
}

impl Global for DesktopTray {}

fn activation_name() -> Vec<u16> {
    format!("{}.Activate", crate::preview::window_namespace())
        .encode_utf16()
        .chain([0])
        .collect()
}

pub(crate) fn request_activation() {
    let name = activation_name();
    // The existing instance might still be initializing its desktop window.
    for _ in 0..15 {
        // SAFETY: The event name is NUL terminated and lives through the call.
        let raw = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
        if !raw.is_null() {
            // SAFETY: OpenEventW returned a new owned handle.
            let event = unsafe { OwnedHandle::from_raw_handle(raw) };
            // SAFETY: The handle grants EVENT_MODIFY_STATE and is live.
            unsafe { SetEvent(event.as_raw_handle()) };
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(crate) fn install(
    workspace: &Entity<Workspace>,
    window: &mut Window,
    cx: &mut App,
    title: &str,
) {
    if let Some(hwnd) = hwnd(window) {
        // SAFETY: The HWND belongs to this UI thread and the subclass holds no Rust state.
        unsafe { SetWindowSubclass(hwnd, Some(caption_cursor), 0, 0) };
    }
    let selection = crate::app_icon::selected(workspace.read(cx).layout.app_icon);
    apply_app_icon(selection, window, cx);
    let name = activation_name();
    // SAFETY: The name is NUL terminated and null selects default security attributes.
    let event = unsafe { CreateEventW(ptr::null(), 0, 0, name.as_ptr()) };
    if event.is_null() {
        diagnostics::event(
            "tray.activation_failed",
            serde_json::json!({
                "error": io::Error::last_os_error().to_string(),
            }),
        );
        return;
    }
    // SAFETY: The successful call transferred ownership of the event handle.
    let activate = unsafe { OwnedHandle::from_raw_handle(event) };
    let language = Language::resolve(workspace.read(cx).layout.language);
    let open = MenuItem::new(translate(language, "trayOpen", None), true, None);
    let updates = MenuItem::new(
        translate(language, "checkForUpdates", None),
        crate::preview::data().is_none(),
        None,
    );
    let quit = MenuItem::new(translate(language, "trayQuit", None), true, None);
    let icon = build_icon(&open, &updates, &quit, selection, title)
        .map_err(|error| {
            diagnostics::event(
                "tray.install_failed",
                serde_json::json!({"error": error.to_string()}),
            );
        })
        .ok();

    cx.set_global(DesktopTray {
        icon,
        workspace: workspace.downgrade(),
        activate,
        open,
        updates,
        quit,
        language,
        confirm_quit: false,
    });
    window.on_window_should_close(cx, |window, cx| !hide_on_close(window, cx));

    workspace.update(cx, |_, cx| {
        cx.spawn_in(window, async move |workspace, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                if workspace.update_in(cx, poll).is_err() {
                    break;
                }
            }
        })
        .detach();
    });
}

/// Overrides the caption cursor while Windows handles clicks, resizing, and Snap Layouts.
///
/// # Safety
/// Windows must call this on the owner thread with a live, subclassed HWND
/// and the original message parameters. The callback carries no Rust pointer.
unsafe extern "system" fn caption_cursor(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    subclass: usize,
    _: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        // SAFETY: This removes the active subclass from its window on its owner thread.
        unsafe { RemoveWindowSubclass(hwnd, Some(caption_cursor), subclass) };
    } else if message == WM_SETCURSOR
        && matches!(lparam as u16 as u32, HTMINBUTTON | HTMAXBUTTON | HTCLOSE)
    {
        // SAFETY: IDC_HAND is a system resource identified with a null module.
        let hand = unsafe { LoadCursorW(ptr::null_mut(), IDC_HAND) };
        if !hand.is_null() {
            // SAFETY: The shared system cursor returned above is valid for this call.
            unsafe { SetCursor(hand) };
            return 1;
        }
    }
    // SAFETY: Forward the HWND and message parameters received from Windows.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

fn build_icon(
    open: &MenuItem,
    updates: &MenuItem,
    quit: &MenuItem,
    selection: u8,
    title: &str,
) -> Result<TrayIcon, Box<dyn std::error::Error>> {
    let menu = Menu::new();
    menu.append_items(&[open, updates, &PredefinedMenuItem::separator(), quit])?;
    let icon = tray_image(selection)?;
    Ok(TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip(title)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?)
}

fn tray_image(selection: u8) -> Result<Icon, Box<dyn std::error::Error>> {
    let image = image::load_from_memory(crate::app_icon::png(selection))?
        .resize_exact(32, 32, image::imageops::FilterType::Lanczos3)
        .into_rgba8();
    Ok(Icon::from_rgba(image.into_raw(), 32, 32)?)
}

struct WindowIcons {
    dpi: u32,
    handles: [HICON; 2],
}

impl Global for WindowIcons {}

impl Drop for WindowIcons {
    fn drop(&mut self) {
        for icon in self.handles {
            if !icon.is_null() {
                // SAFETY: Each icon was loaded without LR_SHARED and is owned by this value.
                unsafe { DestroyIcon(icon) };
            }
        }
    }
}

fn window_dpi(hwnd: HWND) -> u32 {
    // SAFETY: The caller obtained the HWND from its live GPUI window.
    match unsafe { GetDpiForWindow(hwnd) } {
        0 => 96,
        dpi => dpi,
    }
}

pub(crate) fn apply_app_icon(selection: u8, window: &Window, cx: &mut App) {
    if let Some(hwnd) = hwnd(window) {
        let dpi = window_dpi(hwnd);
        let sizes = [(SM_CXSMICON, SM_CYSMICON), (SM_CXICON, SM_CYICON)];
        // SAFETY: A null name selects the current executable, which remains loaded.
        let module = unsafe { GetModuleHandleW(ptr::null()) };
        if !module.is_null() {
            let resource = usize::from(crate::app_icon::resource_id(selection)) as *const u16;
            let icons = WindowIcons {
                dpi,
                // SAFETY: The module is live and resource is an integer icon resource ID.
                handles: sizes.map(|(x, y)| unsafe {
                    let mut width = GetSystemMetricsForDpi(x, dpi);
                    let mut height = GetSystemMetricsForDpi(y, dpi);
                    // Explorer can use ICON_SMALL for a 24 logical pixel taskbar slot.
                    if x == SM_CXSMICON {
                        let taskbar_size = ((24 * dpi + 48) / 96) as i32;
                        width = width.max(taskbar_size);
                        height = height.max(taskbar_size);
                    }
                    LoadImageW(module, resource, IMAGE_ICON, width, height, 0)
                }),
            };
            if icons.handles.iter().all(|icon| !icon.is_null()) {
                // Keep both handles alive until Windows has accepted their replacements.
                for (kind, icon) in [ICON_SMALL, ICON_BIG].into_iter().zip(icons.handles) {
                    // SAFETY: The window and owned icon stay live through the synchronous call.
                    unsafe { SendMessageW(hwnd, WM_SETICON, kind as usize, icon as isize) };
                }
                cx.set_global(icons);
            }
        }
    }
    if let Some(tray) = cx
        .try_global::<DesktopTray>()
        .and_then(|tray| tray.icon.as_ref())
        && let Err(error) = tray_image(selection).and_then(|icon| Ok(tray.set_icon(Some(icon))?))
    {
        diagnostics::event(
            "tray.icon_failed",
            serde_json::json!({"error": error.to_string()}),
        );
    }
}

fn hwnd(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

pub(crate) fn hide_on_close(window: &Window, cx: &mut App) -> bool {
    let Some(tray) = cx.try_global::<DesktopTray>() else {
        return false;
    };
    if tray.confirm_quit {
        return true;
    }
    if tray.icon.is_none() {
        return false;
    }
    let Some(workspace) = tray.workspace.upgrade() else {
        return false;
    };
    if crate::preview::data().is_some() || workspace.read(cx).layout.quit_on_close {
        return false;
    }
    let Some(hwnd) = hwnd(window) else {
        return false;
    };
    // SAFETY: The HWND was obtained from the live window.
    if unsafe { ShowWindowAsync(hwnd, SW_HIDE) } == 0 {
        return false;
    }
    diagnostics::event("tray.window_hidden", serde_json::json!({}));
    true
}

fn restore(window: &Window) {
    if let Some(hwnd) = hwnd(window) {
        // SAFETY: The HWND was obtained from the live window.
        unsafe { ShowWindowAsync(hwnd, SW_SHOW) };
    }
    window.activate_window();
    diagnostics::event("tray.window_restored", serde_json::json!({}));
}

fn poll(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    if let Some(hwnd) = hwnd(window)
        && cx
            .try_global::<WindowIcons>()
            .is_some_and(|icons| icons.dpi != window_dpi(hwnd))
    {
        apply_app_icon(
            crate::app_icon::selected(workspace.layout.app_icon),
            window,
            cx,
        );
    }
    let language = Language::resolve(workspace.layout.language);
    let tray = cx.global_mut::<DesktopTray>();
    if tray.language != language {
        tray.open.set_text(translate(language, "trayOpen", None));
        tray.updates
            .set_text(translate(language, "checkForUpdates", None));
        tray.quit.set_text(translate(language, "trayQuit", None));
        tray.language = language;
    }
    // SAFETY: The tray owns the event handle for the duration of this non-blocking wait.
    let mut show =
        unsafe { WaitForSingleObject(tray.activate.as_raw_handle(), 0) } == WAIT_OBJECT_0;
    while let Ok(event) = TrayIconEvent::receiver().try_recv() {
        show |= matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        );
    }
    let mut check = false;
    let mut quit = false;
    while let Ok(event) = MenuEvent::receiver().try_recv() {
        show |= event.id == *tray.open.id();
        check |= event.id == *tray.updates.id();
        quit |= event.id == *tray.quit.id();
    }
    if show || check {
        restore(window);
    }
    if check {
        workspace.check_updates(UpdateCheckSource::ProfileMenu, window, cx);
    }
    if quit {
        quit_from_tray(workspace, window, cx, language);
    }
}

fn quit_from_tray(
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
    language: Language,
) {
    if cx.global::<DesktopTray>().confirm_quit {
        return;
    }
    if !workspace.has_active_agent_turns() {
        workspace.persist(cx);
        cx.quit();
        return;
    }
    cx.global_mut::<DesktopTray>().confirm_quit = true;
    restore(window);
    let result = window.prompt(
        PromptLevel::Warning,
        &translate(language, "trayQuitConfirm", None),
        None,
        &[
            translate(language, "trayQuit", None).as_str(),
            translate(language, "cancel", None).as_str(),
        ],
        cx,
    );
    cx.spawn(async move |workspace, cx| {
        let confirmed = result.await == Ok(0);
        let _ = workspace.update(cx, |workspace, cx| {
            cx.global_mut::<DesktopTray>().confirm_quit = false;
            if confirmed {
                workspace.persist(cx);
                cx.quit();
            }
        });
    })
    .detach();
}

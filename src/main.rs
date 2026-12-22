#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod account_rotation;
mod accounts;
mod app_icon;
mod assets;
mod automatic_window;
mod custom_themes;
mod delegations;
mod diagnostics;
mod git;
mod i18n;
mod live;
mod local_profile;
mod mcp;
mod platform;
mod preview;
mod project_dialog;
mod project_identity;
mod project_sessions;
mod projects;
mod provider;
mod settings;
// The protocol is introduced before PTY ownership moves to the host. Keep the
// contract compiled so desktop and host changes cannot drift between phases.
#[allow(dead_code)]
mod terminal_host;
#[cfg(test)]
mod test_support;
mod theme;
mod theme_ai;
mod theme_ai_ui;
mod theme_editor;
#[cfg(windows)]
mod tray;
mod ui;
mod updates;
mod usage;
mod usage_ui;
mod welcome;
#[cfg(feature = "whatsapp")]
mod whatsapp;
mod workspace;

use std::{env, io, io::Write, path::PathBuf};

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use workspace::Workspace;

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1).peekable();
    match args.peek().and_then(|arg| arg.to_str()) {
        Some("--terminal-host") => return terminal_host::run_host(),
        Some("--terminal-host-data") => {
            args.next();
            let data = args
                .next()
                .map(PathBuf::from)
                .ok_or_else(|| io::Error::other("missing terminal host data directory"))?;
            return terminal_host::run_host_at(data);
        }
        Some("--update-version") => return io::stdout().write_all(updates::INSTALLED.as_bytes()),
        Some("--apply-update") => {
            args.next();
            let plan = args
                .next()
                .ok_or_else(|| io::Error::other("missing update plan"))?;
            return updates::install::run_helper(PathBuf::from(plan).as_path());
        }
        _ => {}
    }
    let update_marker = if args.peek().is_some_and(|arg| arg == "--update-ready") {
        args.next();
        args.next().map(PathBuf::from)
    } else {
        None
    };
    if args.peek().is_some_and(|arg| arg == "agent") {
        args.next();
        preview::init_child_data()?;
        diagnostics::event("process.start", serde_json::json!({}));
        if args.peek().is_some_and(|arg| arg == "serve") {
            return mcp::serve();
        }
        if args.peek().is_some_and(|arg| arg == "hook") {
            args.next();
            provider::run_hook(args.next().and_then(|id| id.into_string().ok()));
            return Ok(());
        }
        #[cfg(windows)]
        attach_agent_console();
        return accounts::agent_cli(args);
    }
    let mode = preview::parse(&mut args);
    let default_desktop = matches!(mode, Ok(None));
    let result = mode.and_then(|mode| run_desktop(args, mode, update_marker));
    if let Err(error) = result {
        let saved_language = if default_desktop || preview::data().is_some() {
            accounts::saved_language()
        } else {
            None
        };
        let language = i18n::Language::resolve(saved_language);
        let detail = i18n::UiError::from(error).localized(language);
        eprintln!(
            "{}",
            i18n::message!(language, "appOpenFailed", detail = detail)
        );
        std::process::exit(1);
    }
    Ok(())
}

#[cfg(windows)]
fn attach_agent_console() {
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE},
    };

    // Keep redirected output intact. A GUI process launched from Explorer
    // has no parent console to attach to.
    // SAFETY: STD_OUTPUT_HANDLE is a valid selector. The returned handle is borrowed.
    let stdout = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    if stdout.is_null() || stdout == INVALID_HANDLE_VALUE {
        // SAFETY: ATTACH_PARENT_PROCESS is the documented parent-process selector.
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
}

fn run_desktop(
    args: impl Iterator<Item = std::ffi::OsString>,
    mode: Option<preview::Mode>,
    update_marker: Option<PathBuf>,
) -> io::Result<()> {
    let homes = args
        .map(|path| {
            let path = PathBuf::from(path);
            path.canonicalize().map_err(|error| {
                io::Error::new(
                    error.kind(),
                    i18n::UiError::context_with_args(
                        "startupDirectoryUnavailable",
                        error,
                        [("path", path.display().to_string())],
                    ),
                )
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    if homes.len() > 2
        || homes.iter().any(|home| !home.is_dir())
        || (homes.len() == 2 && homes[0] == homes[1])
    {
        return Err(i18n::io_message(
            io::ErrorKind::InvalidInput,
            "invalidStartupDirectories",
        ));
    }

    let preview = mode.map(preview::Preview::open).transpose()?;
    let language = i18n::Language::resolve(accounts::saved_language());
    diagnostics::event("process.start", serde_json::json!({}));
    let Some(_window_lock) = platform::acquire_window_lock()? else {
        diagnostics::event("process.window_already_open", serde_json::json!({}));
        #[cfg(windows)]
        tray::request_activation();
        return Ok(());
    };
    let launch_args: Vec<_> = preview
        .iter()
        .flat_map(preview::Preview::restart_args)
        .chain(homes.iter().map(|path| path.as_os_str().to_owned()))
        .collect();
    let title = preview
        .as_ref()
        .map_or_else(|| "Angelos".to_owned(), preview::Preview::title);
    gpui_kit::application()
        .with_assets(crate::assets::AngelosAssets)
        .with_restart_arguments(launch_args.clone())
        .run(move |cx| {
            gpui_kit::init(cx);
            if preview::data().is_some() {
                cx.on_app_restart(|_| preview::mark_restart()).detach();
            }
            Workspace::bind_keys(cx);
            let bounds = Bounds::centered(None, size(px(1060.), px(710.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..TitleBar::window_options()
            };
            if let Err(error) = gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title(&title);
                let workspace = Workspace::new(homes, window, cx);
                let navigation_writes = workspace.read(cx).navigation_writes();
                #[cfg(feature = "whatsapp")]
                let whatsapp = workspace.downgrade();
                cx.on_app_quit(move |cx| {
                    let writes = navigation_writes.clone();
                    #[cfg(feature = "whatsapp")]
                    let shutdown_whatsapp = whatsapp.upgrade().and_then(|workspace| {
                        workspace
                            .read(cx)
                            .whatsapp
                            .as_ref()
                            .map(whatsapp::Bridge::shutdown)
                    });
                    #[cfg(feature = "whatsapp")]
                    let whatsapp_timeout = cx
                        .background_executor()
                        .timer(std::time::Duration::from_secs(2));
                    cx.background_executor().spawn(async move {
                        if let Err(error) = writes.flush() {
                            diagnostics::event(
                                "workspace.navigation.quit_save_failed",
                                serde_json::json!({
                                    "kind": format!("{:?}", error.kind()),
                                }),
                            );
                        }
                        #[cfg(feature = "whatsapp")]
                        if let Some(shutdown) = shutdown_whatsapp {
                            use std::pin::pin;
                            let _ = futures_util::future::select(
                                pin!(shutdown),
                                pin!(whatsapp_timeout),
                            )
                            .await;
                        }
                    })
                })
                .detach();
                workspace.update(cx, |workspace, _| {
                    workspace.update_restart_args = launch_args
                });
                #[cfg(windows)]
                tray::install(&workspace, window, cx, &title);
                if preview::data().is_some() {
                    return workspace;
                }
                let weak = workspace.downgrade();
                window.on_next_frame(move |window, cx| {
                    if let Some(marker) = update_marker {
                        updates::install::confirm_startup(&marker);
                    }
                    if let Some(success) = updates::install::take_receipt() {
                        let _ = weak.update(cx, |workspace, cx| {
                            workspace.show_update_result(success, window, cx)
                        });
                    }
                });
                workspace
            }) {
                eprintln!(
                    "{}",
                    i18n::message!(language, "appOpenFailed", detail = format!("{error:#}"))
                );
                cx.quit();
            }
        });
    diagnostics::event("process.exit", serde_json::json!({}));
    if let Some(preview) = preview {
        preview.clean_up();
    }
    Ok(())
}

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

use crate::error::{AppError, AppResult};
use crate::window::{self, WindowManager};

#[derive(Default)]
pub struct AppLifecycle {
    quitting: AtomicBool,
}

impl AppLifecycle {
    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::Relaxed)
    }

    pub fn mark_quitting(&self) {
        self.quitting.store(true, Ordering::Relaxed);
    }
}

pub fn restore_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        if let Some(mgr) = app.try_state::<WindowManager>() {
            if let Ok(mut state) = mgr.state.lock() {
                state.visible = true;
                state.focused = true;
            }
            window::emit_window_state(app);
        }
    }
}

pub fn setup_tray(app: &AppHandle) -> AppResult<()> {
    let show = MenuItemBuilder::with_id("show", "Show Neiro").build(app)?;
    let play_pause = MenuItemBuilder::with_id("play_pause", "Play / Pause").build(app)?;
    let next = MenuItemBuilder::with_id("next", "Next Track").build(app)?;
    let prev = MenuItemBuilder::with_id("prev", "Previous Track").build(app)?;
    let mini = MenuItemBuilder::with_id("mini", "Toggle Mini Player").build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "Quit Neiro").build(app)?;

    let menu = MenuBuilder::new(app)
        .item(&show)
        .separator()
        .item(&play_pause)
        .item(&next)
        .item(&prev)
        .separator()
        .item(&mini)
        .separator()
        .item(&quit)
        .build()?;

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .tooltip("Neiro")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => restore_main_window(app),
            "play_pause" => {
                let _ = app.emit("neiro:player-command", "toggle");
            }
            "next" => {
                let _ = app.emit("neiro:player-command", "next");
            }
            "prev" => {
                let _ = app.emit("neiro:player-command", "prev");
            }
            "mini" => {
                let is_mini = app
                    .try_state::<WindowManager>()
                    .and_then(|m| m.state.lock().ok().map(|s| s.mini))
                    .unwrap_or(false);
                restore_main_window(app);
                let _ = window::set_mini_mode(app, !is_mini);
            }
            "quit" => {
                if let Some(lifecycle) = app.try_state::<AppLifecycle>() {
                    lifecycle.mark_quitting();
                }
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                restore_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder
        .build(app)
        .map_err(|e| AppError::Window(format!("tray build failed: {e}")))?;
    Ok(())
}

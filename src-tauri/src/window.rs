use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Position, Size, WebviewWindow};

use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::{WindowBounds, WindowRuntimeState};

static MICA_SUPPORTED: OnceLock<bool> = OnceLock::new();

pub const MAIN_MIN_WIDTH: f64 = 960.0;
pub const MAIN_MIN_HEIGHT: f64 = 600.0;
pub const MINI_WIDTH: f64 = 420.0;
pub const MINI_HEIGHT: f64 = 120.0;

pub struct WindowManager {
    pub state: Mutex<WindowRuntimeState>,
    pub normal_bounds: Mutex<Option<WindowBounds>>,
    pub pending_bounds: Mutex<Option<WindowBounds>>,
    pub debounce_seq: AtomicU64,
}

impl Default for WindowManager {
    fn default() -> Self {
        Self {
            state: Mutex::new(WindowRuntimeState::default()),
            normal_bounds: Mutex::new(None),
            pending_bounds: Mutex::new(None),
            debounce_seq: AtomicU64::new(0),
        }
    }
}

pub fn mica_supported() -> bool {
    *MICA_SUPPORTED.get_or_init(|| {
        #[cfg(target_os = "windows")]
        {
            windows_build_number().map(|b| b >= 22621).unwrap_or(false)
        }
        #[cfg(not(target_os = "windows"))]
        {
            false
        }
    })
}

#[cfg(target_os = "windows")]
fn windows_build_number() -> Option<u32> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    // Check kernel/OS version via `std::process` or registry/ntdll; reading CurrentBuildNumber from registry avoids extra deps.
    let output = std::process::Command::new("reg")
        .args([
            "query",
            r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "/v",
            "CurrentBuildNumber",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.split_whitespace().last()?.parse::<u32>().ok()
}

pub fn apply_mica(window: &WebviewWindow, enabled: bool) {
    #[cfg(target_os = "windows")]
    {
        if !mica_supported() {
            return;
        }
        if enabled {
            let _ = window_vibrancy::apply_mica(window, Some(true));
        } else {
            let _ = window_vibrancy::clear_mica(window);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, enabled);
    }
}

pub fn restore_window_bounds(window: &WebviewWindow, bounds: &WindowBounds) {
    let width = bounds.width.max(MAIN_MIN_WIDTH as u32) as f64;
    let height = bounds.height.max(MAIN_MIN_HEIGHT as u32) as f64;
    let _ = window.set_size(Size::Logical(LogicalSize::new(width, height)));

    let mut positioned = false;
    if let (Some(x), Some(y)) = (bounds.x, bounds.y) {
        if (-31999..=32000).contains(&x) && (-31999..=32000).contains(&y) {
            let win_left = x as f64;
            let win_top = y as f64;
            let win_right = win_left + width;
            let win_bottom = win_top + height;

            let visible_on_monitor = window
                .available_monitors()
                .ok()
                .map(|monitors| {
                    if monitors.is_empty() {
                        return true;
                    }
                    monitors.iter().any(|m| {
                        let scale = m.scale_factor();
                        let wa = m.work_area();
                        let m_left = wa.position.x as f64 / scale;
                        let m_top = wa.position.y as f64 / scale;
                        let m_right = m_left + (wa.size.width as f64 / scale);
                        let m_bottom = m_top + (wa.size.height as f64 / scale);
                        let overlap_x = (win_right.min(m_right) - win_left.max(m_left)).max(0.0);
                        let overlap_y = (win_bottom.min(m_bottom) - win_top.max(m_top)).max(0.0);
                        overlap_x >= 48.0 && overlap_y >= 48.0
                    })
                })
                .unwrap_or(true);

            if visible_on_monitor {
                let _ = window.set_position(Position::Logical(LogicalPosition::new(win_left, win_top)));
                positioned = true;
            }
        }
    }
    if !positioned && (bounds.x.is_some() || bounds.y.is_some()) {
        let _ = window.center();
    }

    if bounds.maximized {
        let _ = window.maximize();
    }
}

pub fn schedule_bounds_save(app: &AppHandle, bounds: WindowBounds) {
    if let (Some(x), Some(y)) = (bounds.x, bounds.y) {
        if x <= -32000 || y <= -32000 {
            return;
        }
    }
    let Some(mgr) = app.try_state::<WindowManager>() else {
        return;
    };
    if let Ok(mut pending) = mgr.pending_bounds.lock() {
        *pending = Some(bounds);
    }
    let seq = mgr.debounce_seq.fetch_add(1, Ordering::Relaxed) + 1;
    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let Some(mgr) = app_handle.try_state::<WindowManager>() else {
            return;
        };
        if mgr.debounce_seq.load(Ordering::Relaxed) != seq {
            return;
        }
        let next = mgr
            .pending_bounds
            .lock()
            .ok()
            .and_then(|mut g| g.take());
        if let Some(b) = next {
            let db_app = app_handle.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Some(db) = db_app.try_state::<Database>() {
                    let _ = db.save_window_state(&b);
                }
            })
            .await;
        }
    });
}

pub fn flush_bounds_save(app: &AppHandle) {
    let Some(mgr) = app.try_state::<WindowManager>() else {
        return;
    };
    let next = mgr
        .pending_bounds
        .lock()
        .ok()
        .and_then(|mut g| g.take());
    if let Some(b) = next {
        if let Some(db) = app.try_state::<Database>() {
            let _ = db.save_window_state(&b);
        }
    }
}

pub fn capture_window_bounds(window: &WebviewWindow) -> Option<WindowBounds> {
    let maximized = window.is_maximized().unwrap_or(false);
    let scale = window.scale_factor().unwrap_or(1.0);
    let size = window.inner_size().ok()?;
    let pos = window.outer_position().ok();

    Some(WindowBounds {
        x: pos.map(|p| (p.x as f64 / scale).round() as i32),
        y: pos.map(|p| (p.y as f64 / scale).round() as i32),
        width: ((size.width as f64 / scale).round() as u32).max(MAIN_MIN_WIDTH as u32),
        height: ((size.height as f64 / scale).round() as u32).max(MAIN_MIN_HEIGHT as u32),
        maximized,
    })
}

pub fn emit_window_state(app: &AppHandle) {
    let Some(mgr) = app.try_state::<WindowManager>() else {
        return;
    };
    let snapshot = mgr.state.lock().map(|g| g.clone()).unwrap_or_default();
    let _ = app.emit("neiro:window-state", snapshot);
}

pub fn set_mini_mode(app: &AppHandle, enable: bool) -> AppResult<WindowRuntimeState> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| AppError::Window("main window not found".into()))?;
    let mgr = app.state::<WindowManager>();

    {
        let state = mgr
            .state
            .lock()
            .map_err(|_| AppError::Internal("window state lock poisoned".into()))?;
        if state.mini == enable {
            return Ok(state.clone());
        }
    }

    if enable {
        flush_bounds_save(app);
        let was_maximized = window.is_maximized().unwrap_or(false);
        let captured = if was_maximized {
            app.try_state::<Database>()
                .and_then(|db| db.get_window_state().ok().flatten())
                .map(|mut b| {
                    b.maximized = true;
                    b
                })
                .or_else(|| capture_window_bounds(&window))
        } else {
            capture_window_bounds(&window)
        };
        if let Some(bounds) = captured {
            if let Ok(mut saved) = mgr.normal_bounds.lock() {
                *saved = Some(bounds);
            }
        }
        if let Ok(mut state) = mgr.state.lock() {
            state.mini = true;
        }
        if was_maximized {
            let _ = window.unmaximize();
        }
        if let Err(e) = window
            .set_min_size(Some(Size::Logical(LogicalSize::new(MINI_WIDTH, MINI_HEIGHT))))
            .and_then(|_| window.set_size(Size::Logical(LogicalSize::new(MINI_WIDTH, MINI_HEIGHT))))
        {
            if let Ok(mut state) = mgr.state.lock() {
                state.mini = false;
            }
            return Err(AppError::Window(e.to_string()));
        }
        let _ = window.set_resizable(false);
        let _ = window.set_always_on_top(true);
    } else {
        let _ = window.set_always_on_top(false);
        let _ = window.set_resizable(true);
        window
            .set_min_size(Some(Size::Logical(LogicalSize::new(
                MAIN_MIN_WIDTH,
                MAIN_MIN_HEIGHT,
            ))))
            .map_err(|e| AppError::Window(e.to_string()))?;

        let previous = mgr
            .normal_bounds
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        if let Some(bounds) = previous {
            restore_window_bounds(&window, &bounds);
        } else {
            let _ = window.set_size(Size::Logical(LogicalSize::new(1280.0, 820.0)));
        }
    }

    let snapshot = {
        let mut state = mgr
            .state
            .lock()
            .map_err(|_| AppError::Internal("window state lock poisoned".into()))?;
        state.mini = enable;
        state.maximized = if enable {
            false
        } else {
            window.is_maximized().unwrap_or(false)
        };
        state.clone()
    };

    let _ = app.emit("neiro:window-state", &snapshot);
    Ok(snapshot)
}

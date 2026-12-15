use std::sync::{Mutex, OnceLock};

use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Position, Size, WebviewWindow};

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
}

impl Default for WindowManager {
    fn default() -> Self {
        Self {
            state: Mutex::new(WindowRuntimeState::default()),
            normal_bounds: Mutex::new(None),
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

    if let (Some(x), Some(y)) = (bounds.x, bounds.y) {
        if (-32000..=32000).contains(&x) && (-32000..=32000).contains(&y) {
            let _ = window.set_position(Position::Logical(LogicalPosition::new(x as f64, y as f64)));
        }
    }

    if bounds.maximized {
        let _ = window.maximize();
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
        if let Some(bounds) = capture_window_bounds(&window) {
            if let Ok(mut saved) = mgr.normal_bounds.lock() {
                *saved = Some(bounds);
            }
        }
        if window.is_maximized().unwrap_or(false) {
            let _ = window.unmaximize();
        }
        window
            .set_min_size(Some(Size::Logical(LogicalSize::new(MINI_WIDTH, MINI_HEIGHT))))
            .map_err(|e| AppError::Window(e.to_string()))?;
        window
            .set_size(Size::Logical(LogicalSize::new(MINI_WIDTH, MINI_HEIGHT)))
            .map_err(|e| AppError::Window(e.to_string()))?;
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
        state.maximized = window.is_maximized().unwrap_or(false);
        state.clone()
    };

    let _ = app.emit("neiro:window-state", &snapshot);
    Ok(snapshot)
}

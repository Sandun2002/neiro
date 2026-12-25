use tauri::{AppHandle, WebviewWindow};

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};

    use tauri::{AppHandle, Emitter, WebviewWindow};
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateBitmap, CreateDIBSection, DeleteObject, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
        DIB_RGB_COLORS, HBITMAP,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        DefSubclassProc, ITaskbarList3, RemoveWindowSubclass, SetWindowSubclass, TaskbarList,
        THBF_DISABLED, THBF_ENABLED, THB_FLAGS, THB_ICON, THB_TOOLTIP, THUMBBUTTON,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconIndirect, DestroyIcon, RegisterWindowMessageW, HICON, ICONINFO, WM_COMMAND,
        WM_NCDESTROY,
    };

    const SUBCLASS_ID: usize = 0x4E45_4952; // "NEIR"
    const THBN_CLICKED: u32 = 0x1800;

    const BTN_PREV: u32 = 1001;
    const BTN_TOGGLE: u32 = 1002;
    const BTN_NEXT: u32 = 1003;

    #[derive(Clone, Copy)]
    struct Icons {
        prev: isize,
        play: isize,
        pause: isize,
        next: isize,
    }

    struct TaskbarState {
        hwnd: isize,
        taskbar_created_msg: u32,
        icons: Icons,
        is_playing: bool,
        has_track: bool,
    }

    static STATE: OnceLock<Mutex<Option<TaskbarState>>> = OnceLock::new();
    static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
    static ADDED: AtomicBool = AtomicBool::new(false);

    fn state_lock() -> &'static Mutex<Option<TaskbarState>> {
        STATE.get_or_init(|| Mutex::new(None))
    }

    fn copy_tooltip(dst: &mut [u16; 260], text: &str) {
        dst.fill(0);
        for (slot, unit) in dst.iter_mut().take(259).zip(text.encode_utf16()) {
            *slot = unit;
        }
    }

    /// Rasterizes a crisp 24x24 32-bit BGRA glyph into a Win32 HICON.
    fn create_glyph_icon(draw: impl Fn(f32, f32) -> f32) -> Option<HICON> {
        const SIZE: i32 = 24;
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE,
                biHeight: -SIZE, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut c_void = std::ptr::null_mut();
        // SAFETY: Valid BITMAPINFO for a 24x24 32-bit DIB section.
        let color_bmp: HBITMAP =
            unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()? };
        if bits.is_null() {
            unsafe {
                let _ = DeleteObject(color_bmp);
            }
            return None;
        }

        // 2x2 supersampling for clean anti-aliased edges
        // SAFETY: `bits` points to SIZE * SIZE * 4 bytes allocated by CreateDIBSection.
        let pixels = unsafe {
            std::slice::from_raw_parts_mut(bits as *mut u8, (SIZE * SIZE * 4) as usize)
        };
        for y in 0..SIZE {
            for x in 0..SIZE {
                let mut acc = 0.0f32;
                for sy in [0.25f32, 0.75] {
                    for sx in [0.25f32, 0.75] {
                        acc += draw(x as f32 + sx, y as f32 + sy).clamp(0.0, 1.0);
                    }
                }
                let alpha = ((acc * 0.25) * 255.0).round().clamp(0.0, 255.0) as u8;
                let idx = ((y * SIZE + x) * 4) as usize;
                // Premultiplied off-white BGRA (245, 245, 245)
                let premul = ((245u16 * alpha as u16) / 255) as u8;
                pixels[idx] = premul;
                pixels[idx + 1] = premul;
                pixels[idx + 2] = premul;
                pixels[idx + 3] = alpha;
            }
        }

        // Empty monochrome mask bitmap (alpha channel governs transparency)
        let mask_bmp = unsafe { CreateBitmap(SIZE, SIZE, 1, 1, None) };
        let icon_info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = unsafe { CreateIconIndirect(&icon_info).ok() };
        unsafe {
            let _ = DeleteObject(color_bmp);
            let _ = DeleteObject(mask_bmp);
        }
        icon
    }

    #[allow(clippy::too_many_arguments)]
    fn point_in_triangle(
        px: f32,
        py: f32,
        ax: f32,
        ay: f32,
        bx: f32,
        by: f32,
        cx: f32,
        cy: f32,
    ) -> bool {
        let sign = |x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32| {
            (x1 - x3) * (y2 - y3) - (x2 - x3) * (y1 - y3)
        };
        let d1 = sign(px, py, ax, ay, bx, by);
        let d2 = sign(px, py, bx, by, cx, cy);
        let d3 = sign(px, py, cx, cy, ax, ay);
        let has_neg = (d1 < 0.0) || (d2 < 0.0) || (d3 < 0.0);
        let has_pos = (d1 > 0.0) || (d2 > 0.0) || (d3 > 0.0);
        !(has_neg && has_pos)
    }

    fn build_icons() -> Option<Icons> {
        let play = create_glyph_icon(|x, y| {
            if point_in_triangle(x, y, 7.5, 4.5, 19.0, 12.0, 7.5, 19.5) {
                1.0
            } else {
                0.0
            }
        })?;
        let pause = create_glyph_icon(|x, y| {
            let in_y = (5.0..=19.0).contains(&y);
            let left = (6.5..=10.2).contains(&x);
            let right = (13.8..=17.5).contains(&x);
            if in_y && (left || right) {
                1.0
            } else {
                0.0
            }
        })?;
        let prev = create_glyph_icon(|x, y| {
            let bar = (5.0..=7.4).contains(&x) && (5.5..=18.5).contains(&y);
            let tri = point_in_triangle(x, y, 18.5, 5.5, 8.2, 12.0, 18.5, 18.5);
            if bar || tri {
                1.0
            } else {
                0.0
            }
        })?;
        let next = create_glyph_icon(|x, y| {
            let bar = (16.6..=19.0).contains(&x) && (5.5..=18.5).contains(&y);
            let tri = point_in_triangle(x, y, 5.5, 5.5, 15.8, 12.0, 5.5, 18.5);
            if bar || tri {
                1.0
            } else {
                0.0
            }
        })?;

        Some(Icons {
            prev: prev.0 as isize,
            play: play.0 as isize,
            pause: pause.0 as isize,
            next: next.0 as isize,
        })
    }

    fn build_buttons(icons: Icons, is_playing: bool, has_track: bool) -> [THUMBBUTTON; 3] {
        let flags = if has_track { THBF_ENABLED } else { THBF_DISABLED };
        let mask = THB_ICON | THB_TOOLTIP | THB_FLAGS;

        let mut prev = THUMBBUTTON {
            dwMask: mask,
            iId: BTN_PREV,
            hIcon: HICON(icons.prev as *mut c_void),
            dwFlags: flags,
            ..Default::default()
        };
        copy_tooltip(&mut prev.szTip, "Previous");

        let mut toggle = THUMBBUTTON {
            dwMask: mask,
            iId: BTN_TOGGLE,
            hIcon: HICON((if is_playing { icons.pause } else { icons.play }) as *mut c_void),
            dwFlags: flags,
            ..Default::default()
        };
        copy_tooltip(&mut toggle.szTip, if is_playing { "Pause" } else { "Play" });

        let mut next = THUMBBUTTON {
            dwMask: mask,
            iId: BTN_NEXT,
            hIcon: HICON(icons.next as *mut c_void),
            dwFlags: flags,
            ..Default::default()
        };
        copy_tooltip(&mut next.szTip, "Next");

        [prev, toggle, next]
    }

    fn apply_buttons_on_ui_thread(add_new: bool) {
        let snapshot = match state_lock().lock() {
            Ok(guard) => guard
                .as_ref()
                .map(|s| (s.hwnd, s.icons, s.is_playing, s.has_track)),
            Err(_) => None,
        };
        let Some((hwnd_raw, icons, is_playing, has_track)) = snapshot else {
            return;
        };

        // SAFETY: Called only on the main window UI thread (STA).
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let Ok(taskbar): windows::core::Result<ITaskbarList3> =
                CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)
            else {
                return;
            };
            if taskbar.HrInit().is_err() {
                return;
            }
            let hwnd = HWND(hwnd_raw as *mut c_void);
            let buttons = build_buttons(icons, is_playing, has_track);
            if add_new || !ADDED.load(Ordering::Relaxed) {
                if taskbar.ThumbBarAddButtons(hwnd, &buttons).is_ok() {
                    ADDED.store(true, Ordering::Relaxed);
                }
            } else {
                let _ = taskbar.ThumbBarUpdateButtons(hwnd, &buttons);
            }
        }
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _uid: usize,
        _ref_data: usize,
    ) -> LRESULT {
        let created_msg = state_lock()
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.taskbar_created_msg))
            .unwrap_or(0);

        if created_msg != 0 && msg == created_msg {
            ADDED.store(false, Ordering::Relaxed);
            apply_buttons_on_ui_thread(true);
        } else if msg == WM_COMMAND {
            let hi = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let lo = (wparam.0 & 0xFFFF) as u32;
            if hi == THBN_CLICKED {
                let cmd = match lo {
                    BTN_PREV => Some("prev"),
                    BTN_TOGGLE => Some("toggle"),
                    BTN_NEXT => Some("next"),
                    _ => None,
                };
                if let (Some(cmd), Some(app)) = (cmd, APP_HANDLE.get()) {
                    let _ = app.emit("neiro:player-command", cmd);
                }
                return LRESULT(0);
            }
        } else if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID);
            if let Ok(mut guard) = state_lock().lock() {
                if let Some(st) = guard.take() {
                    let _ = DestroyIcon(HICON(st.icons.prev as *mut c_void));
                    let _ = DestroyIcon(HICON(st.icons.play as *mut c_void));
                    let _ = DestroyIcon(HICON(st.icons.pause as *mut c_void));
                    let _ = DestroyIcon(HICON(st.icons.next as *mut c_void));
                }
            }
        }

        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    pub fn init(app: &AppHandle, win: &WebviewWindow) {
        let _ = APP_HANDLE.set(app.clone());
        let Ok(raw_hwnd) = win.hwnd() else {
            return;
        };
        let Some(icons) = build_icons() else {
            return;
        };
        let created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };

        if let Ok(mut guard) = state_lock().lock() {
            *guard = Some(TaskbarState {
                hwnd: raw_hwnd.0 as isize,
                taskbar_created_msg: created_msg,
                icons,
                is_playing: false,
                has_track: false,
            });
        }

        let hwnd_val = raw_hwnd.0 as isize;
        let _ = app.run_on_main_thread(move || {
            unsafe {
                let _ = SetWindowSubclass(
                    HWND(hwnd_val as *mut c_void),
                    Some(subclass_proc),
                    SUBCLASS_ID,
                    0,
                );
            }
            apply_buttons_on_ui_thread(true);
        });
    }

    pub fn update_playback(app: &AppHandle, is_playing: bool, has_track: bool) {
        if let Ok(mut guard) = state_lock().lock() {
            if let Some(st) = guard.as_mut() {
                if st.is_playing == is_playing && st.has_track == has_track {
                    return;
                }
                st.is_playing = is_playing;
                st.has_track = has_track;
            } else {
                return;
            }
        }
        let _ = app.run_on_main_thread(|| {
            apply_buttons_on_ui_thread(false);
        });
    }
}

pub fn init_taskbar_controls(app: &AppHandle, win: &WebviewWindow) {
    #[cfg(target_os = "windows")]
    imp::init(app, win);
    #[cfg(not(target_os = "windows"))]
    let _ = (app, win);
}

pub fn update_taskbar_playback_state(app: &AppHandle, is_playing: bool, has_track: bool) {
    #[cfg(target_os = "windows")]
    imp::update_playback(app, is_playing, has_track);
    #[cfg(not(target_os = "windows"))]
    let _ = (app, is_playing, has_track);
}

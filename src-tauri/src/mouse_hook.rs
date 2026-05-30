use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU64, Ordering};
use std::sync::OnceLock;
use tauri::{AppHandle, Emitter, Manager};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(serde::Serialize, Clone)]
struct RadialMenuPoint {
    x: i32,
    y: i32,
}

#[derive(serde::Serialize, Clone)]
struct RadialMenuDownPayload {
    x: i32,
    y: i32,
    theme: String,
}

static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static HOOK_HANDLE: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(core::ptr::null_mut());
static RADIAL_RIGHT_DOWN: AtomicBool = AtomicBool::new(false);
static RADIAL_START_X: AtomicI32 = AtomicI32::new(0);
static RADIAL_START_Y: AtomicI32 = AtomicI32::new(0);
static LAST_MOVE_EMIT_MS: AtomicU64 = AtomicU64::new(0);

const MOVE_THROTTLE_MS: u64 = 16;

fn screen_to_css(window: &tauri::WebviewWindow, screen_x: i32, screen_y: i32) -> Option<(i32, i32)> {
    let win_pos = window.outer_position().ok()?;
    let scale = window.scale_factor().ok().unwrap_or(1.0);
    let rel_x = ((screen_x - win_pos.x) as f64 / scale).round() as i32;
    let rel_y = ((screen_y - win_pos.y) as f64 / scale).round() as i32;
    Some((rel_x, rel_y))
}

unsafe extern "system" fn mouse_hook_callback(
    n_code: i32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    if n_code >= 0 {
        let msg = w_param.0 as u32;

        if msg == WM_RBUTTONDOWN {
            let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16) & 0x8000 != 0;
            let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16) & 0x8000 != 0;
            let alt = (GetAsyncKeyState(VK_MENU.0 as i32) as u16) & 0x8000 != 0;

            // Ctrl+Shift+RightClick → toggle main window
            if ctrl && shift {
                if let Some(app) = APP_HANDLE.get() {
                    if let Some(w) = app.get_webview_window("main") {
                        if w.is_visible().unwrap_or(false) {
                            let _ = w.hide();
                        } else {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                }
                return LRESULT(1);
            }

            // Ctrl+Alt+RightClick → show radial menu
            if ctrl && alt && !shift {
                if let Some(app) = APP_HANDLE.get() {
                    if let Some(window) = app.get_webview_window("radial-menu") {
                        crate::focus_guard::save_foreground_window();

                        let hook_struct = &*(l_param.0 as *const MSLLHOOKSTRUCT);
                        let sx = hook_struct.pt.x;
                        let sy = hook_struct.pt.y;

                        let scale = window.scale_factor().unwrap_or(1.0);
                        let half_w = (150.0 * scale) as i32;
                        let top_off = (30.0 * scale) as i32;

                        let css_x = ((half_w as f64) / scale).round() as i32;
                        let css_y = ((top_off as f64) / scale).round() as i32;

                        let _ = window.set_position(tauri::Position::Physical(
                            tauri::PhysicalPosition::new(sx - half_w, sy - top_off),
                        ));

                        RADIAL_RIGHT_DOWN.store(true, Ordering::SeqCst);
                        RADIAL_START_X.store(sx, Ordering::SeqCst);
                        RADIAL_START_Y.store(sy, Ordering::SeqCst);

                        let theme = "light".to_string();

                        let _ = app.emit("radial-menu-down", RadialMenuDownPayload { x: css_x, y: css_y, theme });
                        let _ = window.show();
                        let _ = window.set_focus();
                    }
                }
                return LRESULT(1);
            }
        }

        if msg == WM_MOUSEMOVE && RADIAL_RIGHT_DOWN.load(Ordering::SeqCst) {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let last = LAST_MOVE_EMIT_MS.load(Ordering::SeqCst);
            if now.saturating_sub(last) >= MOVE_THROTTLE_MS {
                LAST_MOVE_EMIT_MS.store(now, Ordering::SeqCst);

                if let Some(app) = APP_HANDLE.get() {
                    if let Some(window) = app.get_webview_window("radial-menu") {
                        let hook_struct = &*(l_param.0 as *const MSLLHOOKSTRUCT);
                        let sx = hook_struct.pt.x;
                        let sy = hook_struct.pt.y;

                        if let Some((cx, cy)) = screen_to_css(&window, sx, sy) {
                            let _ = app.emit("radial-menu-move", RadialMenuPoint { x: cx, y: cy });
                        }
                    }
                }
            }
        }

        if msg == WM_RBUTTONUP && RADIAL_RIGHT_DOWN.load(Ordering::SeqCst) {
            RADIAL_RIGHT_DOWN.store(false, Ordering::SeqCst);
            if let Some(app) = APP_HANDLE.get() {
                let _ = app.emit("radial-menu-up", ());
            }
            return LRESULT(1);
        }
    }

    let h = HHOOK(HOOK_HANDLE.load(Ordering::SeqCst));
    CallNextHookEx(Some(h), n_code, w_param, l_param)
}

pub fn install_mouse_hook(app: &AppHandle) {
    APP_HANDLE.set(app.clone()).ok();
    let hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_callback), None, 0) };
    match hook {
        Ok(h) => {
            HOOK_HANDLE.store(h.0, Ordering::SeqCst);
            log::info!("Global mouse hook installed (Ctrl+Shift+RightClick / Ctrl+Alt+RightClick)");
        }
        Err(e) => {
            log::warn!("Failed to install mouse hook: {}", e);
        }
    }
}

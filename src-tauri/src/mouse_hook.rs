use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};
use std::thread;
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

pub(crate) fn app_handle() -> Option<AppHandle> { APP_HANDLE.get().cloned() }
static HOOK_HANDLE: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(core::ptr::null_mut());
static KEYBOARD_HOOK_HANDLE: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(core::ptr::null_mut());
static RADIAL_RIGHT_DOWN: AtomicBool = AtomicBool::new(false);
static SCREENSHOT_LEFT_DOWN: AtomicBool = AtomicBool::new(false);
static CLIPBOARD_SHORTCUT_DOWN: AtomicBool = AtomicBool::new(false);
static TOGGLE_SHORTCUT_DOWN: AtomicBool = AtomicBool::new(false);
static TOGGLE_SHORTCUT_REGISTERED: AtomicBool = AtomicBool::new(false);
static RADIAL_START_X: AtomicI32 = AtomicI32::new(0);
static RADIAL_START_Y: AtomicI32 = AtomicI32::new(0);
static SCREENSHOT_START_X: AtomicI32 = AtomicI32::new(0);
static SCREENSHOT_START_Y: AtomicI32 = AtomicI32::new(0);
static LAST_MOVE_EMIT_MS: AtomicU64 = AtomicU64::new(0);

const MOVE_THROTTLE_MS: u64 = 16;
const RADIAL_MENU_WIDTH: i32 = 300;
const RADIAL_MENU_HEIGHT: i32 = 420;
const POPUP_CURSOR_MARGIN: i32 = 8;

fn is_screenshot_click(ctrl: bool, alt: bool, shift: bool) -> bool {
    ctrl && alt && !shift
}

unsafe fn windows_key_down() -> bool {
    (GetAsyncKeyState(VK_LWIN.0 as i32) | GetAsyncKeyState(VK_RWIN.0 as i32)) < 0
}

fn is_main_window_right_click(ctrl: bool, alt: bool, shift: bool, win: bool) -> bool {
    ctrl && shift && !alt && !win
}

fn within_click_distance(start_x: i32, start_y: i32, end_x: i32, end_y: i32) -> bool {
    (end_x as i64 - start_x as i64).abs() <= 8
        && (end_y as i64 - start_y as i64).abs() <= 8
}

#[cfg(test)]
mod screenshot_shortcut_tests {
    use super::{is_screenshot_click, within_click_distance};

    #[test]
    fn requires_exact_modifiers_and_a_click() {
        assert!(is_screenshot_click(true, true, false));
        assert!(!is_screenshot_click(true, true, true));
        assert!(!is_screenshot_click(true, false, false));
        assert!(within_click_distance(100, 100, 108, 92));
        assert!(!within_click_distance(100, 100, 109, 100));
    }

    #[test]
    fn only_the_exact_main_window_gesture_toggles_it() {
        for mask in 0..16 {
            assert_eq!(
                super::is_main_window_right_click(mask & 1 != 0, mask & 2 != 0, mask & 4 != 0, mask & 8 != 0),
                mask == 5
            );
        }
    }
}

fn popup_position_near_cursor(
    app: &AppHandle,
    cursor_x: i32,
    cursor_y: i32,
    popup_w: i32,
    popup_h: i32,
) -> tauri::PhysicalPosition<i32> {
    let monitor = app.available_monitors().ok().and_then(|monitors| {
        monitors
            .into_iter()
            .find(|m| {
                let p = m.position();
                let s = m.size();
                cursor_x >= p.x
                    && cursor_x < p.x + s.width as i32
                    && cursor_y >= p.y
                    && cursor_y < p.y + s.height as i32
            })
    }).or_else(|| app.primary_monitor().ok().flatten());

    let (left, top, right, bottom) = if let Some(m) = monitor {
        let p = m.position();
        let s = m.size();
        (p.x, p.y, p.x + s.width as i32, p.y + s.height as i32)
    } else {
        (0, 0, 1920, 1080)
    };

    let mut x = if cursor_x + POPUP_CURSOR_MARGIN + popup_w > right {
        cursor_x - POPUP_CURSOR_MARGIN - popup_w
    } else {
        cursor_x + POPUP_CURSOR_MARGIN
    };
    let mut y = if cursor_y + POPUP_CURSOR_MARGIN + popup_h > bottom {
        cursor_y - POPUP_CURSOR_MARGIN - popup_h
    } else {
        cursor_y + POPUP_CURSOR_MARGIN
    };

    x = x.clamp(left, (right - popup_w).max(left));
    y = y.clamp(top, (bottom - popup_h).max(top));
    tauri::PhysicalPosition::new(x, y)
}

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

        if msg == WM_LBUTTONDOWN {
            let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16) & 0x8000 != 0;
            let alt = (GetAsyncKeyState(VK_MENU.0 as i32) as u16) & 0x8000 != 0;
            let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16) & 0x8000 != 0;
            if is_screenshot_click(ctrl, alt, shift) && APP_HANDLE.get().is_some() {
                let point = (&*(l_param.0 as *const MSLLHOOKSTRUCT)).pt;
                SCREENSHOT_START_X.store(point.x, Ordering::SeqCst);
                SCREENSHOT_START_Y.store(point.y, Ordering::SeqCst);
                SCREENSHOT_LEFT_DOWN.store(true, Ordering::SeqCst);
                return LRESULT(1);
            }
        }

        if msg == WM_LBUTTONUP && SCREENSHOT_LEFT_DOWN.swap(false, Ordering::SeqCst) {
            let point = (&*(l_param.0 as *const MSLLHOOKSTRUCT)).pt;
            if within_click_distance(
                SCREENSHOT_START_X.load(Ordering::SeqCst),
                SCREENSHOT_START_Y.load(Ordering::SeqCst),
                point.x,
                point.y,
            ) {
                crate::launch_screenshot_from_hotkey();
            }
            return LRESULT(1);
        }

        if msg == WM_RBUTTONDOWN {
            let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16) & 0x8000 != 0;
            let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16) & 0x8000 != 0;
            let alt = (GetAsyncKeyState(VK_MENU.0 as i32) as u16) & 0x8000 != 0;

            // Ctrl+Shift+RightClick → toggle main window
            if is_main_window_right_click(ctrl, alt, shift, windows_key_down()) {
                if let Some(app) = APP_HANDLE.get() {
                    let app_handle = app.clone();
                    let state = app.state::<Arc<Mutex<crate::SlideState>>>().inner().clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = crate::toggle_main_window_impl(app_handle, state).await;
                    });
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
                        let popup_w = (RADIAL_MENU_WIDTH as f64 * scale).round() as i32;
                        let popup_h = (RADIAL_MENU_HEIGHT as f64 * scale).round() as i32;
                        let pos = popup_position_near_cursor(app, sx, sy, popup_w, popup_h);
                        let css_x = ((sx - pos.x) as f64 / scale).round() as i32;
                        let css_y = ((sy - pos.y) as f64 / scale).round() as i32;

                        let _ = window.set_position(tauri::Position::Physical(pos));

                        RADIAL_RIGHT_DOWN.store(true, Ordering::SeqCst);
                        RADIAL_START_X.store(sx, Ordering::SeqCst);
                        RADIAL_START_Y.store(sy, Ordering::SeqCst);

                        let theme = "light".to_string();

                        let _ = app.emit("radial-menu-down", RadialMenuDownPayload { x: css_x, y: css_y, theme });
                        crate::focus_guard::show_radial_menu_window(&window);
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

unsafe extern "system" fn keyboard_hook_callback(
    n_code: i32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    if n_code >= 0 {
        let msg = w_param.0 as u32;
        let kb = &*(l_param.0 as *const KBDLLHOOKSTRUCT);
        let is_v = kb.vkCode == 0x56;
        let is_c = kb.vkCode == 0x43;
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

        if is_v && is_up {
            CLIPBOARD_SHORTCUT_DOWN.store(false, Ordering::SeqCst);
        }
        if is_c && is_up {
            TOGGLE_SHORTCUT_DOWN.store(false, Ordering::SeqCst);
        }

        if is_c && is_down && !TOGGLE_SHORTCUT_REGISTERED.load(Ordering::SeqCst) {
            let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16) & 0x8000 != 0;
            let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16) & 0x8000 != 0;
            let alt = (GetAsyncKeyState(VK_MENU.0 as i32) as u16) & 0x8000 != 0;

            if alt && !ctrl && !shift && !windows_key_down() {
                if !TOGGLE_SHORTCUT_DOWN.swap(true, Ordering::SeqCst) {
                    if let Some(app) = APP_HANDLE.get() {
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move {
                            crate::toggle_main_window_now(&app);
                        });
                    }
                }
                return LRESULT(1);
            }
        }

        if is_v && is_down {
            let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16) & 0x8000 != 0;
            let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16) & 0x8000 != 0;
            let alt = (GetAsyncKeyState(VK_MENU.0 as i32) as u16) & 0x8000 != 0;

            if ctrl && shift && !alt {
                if !CLIPBOARD_SHORTCUT_DOWN.swap(true, Ordering::SeqCst) {
                    if let Some(app) = APP_HANDLE.get() {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = crate::show_clipboard_popup(app_clone).await;
                        });
                    }
                }
                return LRESULT(1);
            }
        }
    }

    let h = HHOOK(KEYBOARD_HOOK_HANDLE.load(Ordering::SeqCst));
    CallNextHookEx(Some(h), n_code, w_param, l_param)
}

pub fn set_toggle_shortcut_registered(registered: bool) {
    TOGGLE_SHORTCUT_REGISTERED.store(registered, Ordering::SeqCst);
    TOGGLE_SHORTCUT_DOWN.store(false, Ordering::SeqCst);
}

pub fn install_toggle_hotkey(app: &AppHandle) -> bool {
    const TOGGLE_HOTKEY_ID: i32 = 0x4301;

    let app = app.clone();
    let (status_tx, status_rx) = std::sync::mpsc::sync_channel(1);
    thread::spawn(move || unsafe {
        let modifiers = HOT_KEY_MODIFIERS(MOD_ALT.0 | MOD_NOREPEAT.0);
        let registered = RegisterHotKey(None, TOGGLE_HOTKEY_ID, modifiers, 0x43).is_ok();
        let _ = status_tx.send(registered);
        if !registered {
            return;
        }

        let mut message = MSG::default();
        loop {
            if !GetMessageW(&mut message, None, 0, 0).as_bool() {
                continue;
            }
            if message.message == WM_HOTKEY
                && message.wParam.0 == TOGGLE_HOTKEY_ID as usize
            {
                let toggle_app = app.clone();
                thread::spawn(move || {
                    crate::toggle_main_window_now(&toggle_app);
                });
            }
        }
    });

    let registered = status_rx
        .recv_timeout(std::time::Duration::from_secs(1))
        .unwrap_or(false);
    set_toggle_shortcut_registered(registered);
    registered
}

pub fn install_mouse_hook(app: &AppHandle) {
    APP_HANDLE.set(app.clone()).ok();
    let hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_callback), None, 0) };
    match hook {
        Ok(h) => {
            HOOK_HANDLE.store(h.0, Ordering::SeqCst);
            log::info!("Global mouse hook installed (Ctrl+Alt+LeftClick screenshot / right-click shortcuts)");
        }
        Err(e) => {
            log::warn!("Failed to install mouse hook: {}", e);
        }
    }

    let keyboard_hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_callback), None, 0) };
    match keyboard_hook {
        Ok(h) => {
            KEYBOARD_HOOK_HANDLE.store(h.0, Ordering::SeqCst);
            log::info!("Global keyboard hook installed (Ctrl+Shift+V / Alt+C fallback)");
        }
        Err(e) => {
            log::warn!("Failed to install keyboard hook: {}", e);
        }
    }
}

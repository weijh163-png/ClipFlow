use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use std::ptr;

pub static PASTING: AtomicBool = AtomicBool::new(false);
pub static LAST_INTERNAL_CLIPBOARD_SEQUENCE: AtomicU32 = AtomicU32::new(0);

#[cfg(target_os = "windows")]
static LAST_FOREGROUND_HWND: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(ptr::null_mut());

#[cfg(target_os = "windows")]
static OUR_HWND: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(ptr::null_mut());

#[cfg(target_os = "windows")]
static RADIAL_HWND: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(ptr::null_mut());

#[cfg(target_os = "windows")]
static CLIPBOARD_POPUP_HWND: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(ptr::null_mut());

#[cfg(target_os = "windows")]
pub fn register_radial_hwnd(window: &tauri::WebviewWindow) {
    let hwnd = window.hwnd().unwrap_or_default();
    RADIAL_HWND.store(hwnd.0, Ordering::SeqCst);
}

#[cfg(target_os = "windows")]
pub fn register_clipboard_popup_hwnd(window: &tauri::WebviewWindow) {
    let hwnd = window.hwnd().unwrap_or_default();
    CLIPBOARD_POPUP_HWND.store(hwnd.0, Ordering::SeqCst);
}

#[cfg(target_os = "windows")]
fn is_ignored_hwnd(hwnd: windows::Win32::Foundation::HWND) -> bool {
    let raw = hwnd.0;
    raw == OUR_HWND.load(Ordering::SeqCst)
        || raw == RADIAL_HWND.load(Ordering::SeqCst)
        || raw == CLIPBOARD_POPUP_HWND.load(Ordering::SeqCst)
}

#[cfg(target_os = "windows")]
pub fn save_foreground_window() {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    unsafe {
        let hwnd = GetForegroundWindow();
        if !hwnd.is_invalid() && !is_ignored_hwnd(hwnd) {
            LAST_FOREGROUND_HWND.store(hwnd.0, Ordering::SeqCst);
        }
    }
}

#[cfg(target_os = "windows")]
pub fn init_foreground_tracker(window: &tauri::WebviewWindow) {
    use windows::Win32::UI::Accessibility::SetWinEventHook;
    use windows::Win32::UI::WindowsAndMessaging::WINEVENT_OUTOFCONTEXT;

    const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;

    let our_hwnd = window.hwnd().unwrap_or_default();
    OUR_HWND.store(our_hwnd.0, Ordering::SeqCst);

    unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_change_hook),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
    }
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn foreground_change_hook(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    _event: u32,
    hwnd: windows::Win32::Foundation::HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if !hwnd.is_invalid() && !is_ignored_hwnd(hwnd) {
        LAST_FOREGROUND_HWND.store(hwnd.0, Ordering::SeqCst);
    }
}

use tauri::{AppHandle, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;
use std::time::Duration;

#[cfg(target_os = "windows")]
pub fn set_webview_window_opacity(window: &tauri::WebviewWindow, opacity: f64) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, SetLayeredWindowAttributes, SetWindowLongW,
        GWL_EXSTYLE, LWA_ALPHA, WS_EX_LAYERED,
    };

    let hwnd = window.hwnd().map_err(|e| e.to_string())?;
    unsafe {
        let ex_style = GetWindowLongW(hwnd.0 as _, GWL_EXSTYLE) as u32;
        SetWindowLongW(hwnd.0 as _, GWL_EXSTYLE, (ex_style | WS_EX_LAYERED) as _);
        SetLayeredWindowAttributes(
            hwnd.0 as _,
            0,
            (opacity.clamp(0.0, 1.0) * 255.0) as u8,
            LWA_ALPHA,
        );
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn set_webview_window_opacity(_window: &tauri::WebviewWindow, _opacity: f64) -> Result<(), String> {
    Ok(())
}

pub fn show_clipboard_popup_window(window: &tauri::WebviewWindow) {
    #[cfg(target_os = "windows")]
    {
        let _ = window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
        let _ = set_webview_window_opacity(window, 1.0);
    }
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
}

pub fn show_radial_menu_window(window: &tauri::WebviewWindow) {
    #[cfg(target_os = "windows")]
    {
        let _ = window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
        let _ = set_webview_window_opacity(window, 1.0);
    }
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
}

pub fn hide_radial_menu_window(app: &AppHandle) {
    if let Some(radial) = app.get_webview_window("radial-menu") {
        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, ShowWindow, SW_HIDE, SWP_HIDEWINDOW, SWP_NOACTIVATE,
                SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
            };

            let _ = set_webview_window_opacity(&radial, 0.0);
            let _ = radial.set_position(tauri::PhysicalPosition::new(-32000, -32000));
            if let Ok(hwnd) = radial.hwnd() {
                unsafe {
                    let _ = SetWindowPos(
                        hwnd.0 as _,
                        std::ptr::null_mut(),
                        -32000,
                        -32000,
                        0,
                        0,
                        SWP_HIDEWINDOW
                            | SWP_NOACTIVATE
                            | SWP_NOOWNERZORDER
                            | SWP_NOSIZE
                            | SWP_NOZORDER,
                    );
                    let _ = ShowWindow(hwnd.0 as _, SW_HIDE);
                }
            }
        }
        let _ = radial.hide();
    }
}

pub fn hide_clipboard_popup_window(app: &AppHandle) {
    if let Some(popup) = app.get_webview_window("clipboard-popup") {
        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, ShowWindow, SW_HIDE, SWP_HIDEWINDOW, SWP_NOACTIVATE,
                SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
            };

            let _ = set_webview_window_opacity(&popup, 0.0);
            let _ = popup.set_position(tauri::PhysicalPosition::new(-32000, -32000));
            if let Ok(hwnd) = popup.hwnd() {
                unsafe {
                    let _ = SetWindowPos(
                        hwnd.0 as _,
                        std::ptr::null_mut(),
                        -32000,
                        -32000,
                        0,
                        0,
                        SWP_HIDEWINDOW
                            | SWP_NOACTIVATE
                            | SWP_NOOWNERZORDER
                            | SWP_NOSIZE
                            | SWP_NOZORDER,
                    );
                    let _ = ShowWindow(hwnd.0 as _, SW_HIDE);
                }
            }
        }
        let _ = popup.hide();
    }
}

fn hide_transient_windows(app: &AppHandle) {
    hide_radial_menu_window(app);
    hide_clipboard_popup_window(app);
}

#[cfg(target_os = "windows")]
fn restore_foreground_window() {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;

    let last_hwnd = LAST_FOREGROUND_HWND.load(Ordering::SeqCst);
    if !last_hwnd.is_null() {
        unsafe {
            let _ = SetForegroundWindow(HWND(last_hwnd));
        }
    }
}

#[cfg(target_os = "windows")]
fn wait_for_shortcut_modifiers_released() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
    };

    let start = std::time::Instant::now();
    let timeout = Duration::from_millis(650);
    loop {
        let ctrl_up = unsafe { (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16) & 0x8000 } == 0;
        let alt_up = unsafe { (GetAsyncKeyState(VK_MENU.0 as i32) as u16) & 0x8000 } == 0;
        let shift_up = unsafe { (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16) & 0x8000 } == 0;
        if ctrl_up && alt_up && shift_up {
            break;
        }
        if start.elapsed() > timeout {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn simulate_paste_keystroke() -> Result<(), String> {
    let mut enigo = enigo::Enigo::new(&enigo::Settings::default())
        .map_err(|e| format!("enigo init: {}", e))?;

    #[cfg(target_os = "windows")]
    {
        use enigo::Keyboard;
        enigo.key(enigo::Key::Control, enigo::Direction::Press)
            .map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(30));
        enigo.key(enigo::Key::V, enigo::Direction::Click)
            .map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(10));
        enigo.key(enigo::Key::Control, enigo::Direction::Release)
            .map_err(|e| e.to_string())?;
    }

    #[cfg(target_os = "macos")]
    {
        use enigo::Keyboard;
        enigo.key(enigo::Key::Meta, enigo::Direction::Press)
            .map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(30));
        enigo.key(enigo::Key::V, enigo::Direction::Click)
            .map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(10));
        enigo.key(enigo::Key::Meta, enigo::Direction::Release)
            .map_err(|e| e.to_string())?;
    }

    Ok(())
}

fn paste_with_defocus(app: &AppHandle) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
        let _ = AllowSetForegroundWindow(0xFFFFFFFF);
    }

    hide_transient_windows(app);

    #[cfg(target_os = "windows")]
    {
        std::thread::sleep(Duration::from_millis(35));
        restore_foreground_window();
        wait_for_shortcut_modifiers_released();
        std::thread::sleep(Duration::from_millis(45));
    }

    #[cfg(not(target_os = "windows"))]
    {
        std::thread::sleep(Duration::from_millis(200));
    }

    simulate_paste_keystroke()
}

#[tauri::command]
pub fn paste_text(app: AppHandle, text: String) -> Result<(), String> {
    if PASTING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }

    if let Err(e) = app.clipboard().write_text(text) {
        PASTING.store(false, Ordering::SeqCst);
        return Err(e.to_string());
    }
    #[cfg(target_os = "windows")]
    LAST_INTERNAL_CLIPBOARD_SEQUENCE.store(crate::clipboard_win::clipboard_sequence_number(), Ordering::SeqCst);

    let handle = app.clone();
    std::thread::spawn(move || {
        let _guard = PasteGuard;
        paste_with_defocus(&handle).ok();
    });

    Ok(())
}

#[tauri::command]
pub fn paste_existing_clipboard(app: AppHandle) -> Result<(), String> {
    if PASTING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }

    let handle = app.clone();
    std::thread::spawn(move || {
        let _guard = PasteGuard;
        paste_with_defocus(&handle).ok();
    });

    Ok(())
}

struct PasteGuard;
impl Drop for PasteGuard {
    fn drop(&mut self) {
        PASTING.store(false, Ordering::SeqCst);
    }
}

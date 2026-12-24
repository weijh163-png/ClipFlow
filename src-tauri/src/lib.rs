#![recursion_limit = "512"]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;
use std::process::Command;
use std::net::TcpListener;
use std::io::{Read, Write};
use tauri::{Emitter, Manager, PhysicalPosition};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{TrayIconBuilder, MouseButton, MouseButtonState, TrayIconEvent};
use serde::Serialize;
pub mod clipboard_image;

mod clipboard_win;
mod clipboard_sync;
mod efficiency_backup;
mod reconciliation;
pub(crate) mod invoice_db;
mod joint_reconciliation;
mod joint_residual_export;
mod bank_balance_export;
mod xlsx_export;
mod yonyou_paste;
mod ai_review_budget;
mod ai_provider;
mod ai_news;
mod fast_ai;
mod ai_free_pool;
mod clipboard_ai;
mod action_advice;
pub mod notes;
mod ai_batch;
mod focus_guard;
mod mouse_hook;
mod edge_auto_hide;
mod ai_db;
pub mod deepseek_client;
mod ai_match_engine;
mod cloud_reconciliation;
mod format_adapter;
mod knowledge_graph;
mod business_knowledge;
pub mod batch_print;
pub mod light_screenshot;
pub mod shot_line;
mod quick_access;
pub mod decision_council;
mod stock_research;
use reconciliation::run_recon;
use focus_guard::{register_clipboard_popup_hwnd, register_radial_hwnd, show_clipboard_popup_window};

struct ShortcutBindings {
    preferred: HashMap<String, String>,
    active: HashMap<String, String>,
}

type ShortcutMap = Arc<Mutex<ShortcutBindings>>;

const SINGLE_INSTANCE_PORT: u16 = 19876;
const CLIPBOARD_POPUP_WIDTH: i32 = 320;
const CLIPBOARD_POPUP_HEIGHT: i32 = 420;
const POPUP_CURSOR_MARGIN: i32 = 8;

#[tauri::command]
async fn set_quick_access_desktop(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    // Window creation must run outside the Windows UI thread; serialize duplicate startup requests.
    static WINDOW_CHANGE: Mutex<()> = Mutex::new(());
    let _guard = WINDOW_CHANGE.lock().map_err(|e| e.to_string())?;
    if let Some(window) = app.get_webview_window("quick-access-desktop") {
        if enabled {
            window.show().map_err(|e| e.to_string())?;
            window.emit("quick-access-reveal", ()).map_err(|e| e.to_string())?;
        } else {
            window.close().map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    if enabled {
        tauri::WebviewWindowBuilder::new(&app, "quick-access-desktop", tauri::WebviewUrl::App("index.html?quick-access".into()))
            .title("快捷文件夹").inner_size(300.0, 400.0)
            .decorations(false).transparent(true).shadow(false).resizable(false)
            .always_on_top(true).skip_taskbar(true).visible(false).focused(false)
            .build().map_err(|e| format!("无法打开桌面快捷文件夹：{e}"))?;
    }
    Ok(())
}

#[tauri::command]
async fn open_quick_access_path(path: String, kind: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || quick_access::open(std::path::Path::new(&path), &kind))
        .await.map_err(|error| error.to_string())?
}

#[tauri::command]
async fn list_quick_access_recent_files(
    window: tauri::WebviewWindow,
    path: String,
) -> Result<Vec<quick_access::RecentFile>, String> {
    if !matches!(window.label(), "main" | "quick-access-desktop") {
        return Err("请在常用入口或桌面快捷面板查看最近文件".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        quick_access::recent_files(std::path::Path::new(&path))
    })
    .await
    .map_err(|error| error.to_string())?
}


fn default_shortcut_config() -> HashMap<String, String> {
    HashMap::from([
        ("toggle".into(), "Alt+C".into()),
        ("screenshot".into(), "Ctrl+Shift+X".into()),
        ("clipboard".into(), "Ctrl+Shift+V".into()),
        ("ai_reply".into(), "Alt+Z".into()),
        ("display_off".into(), "Ctrl+Alt+O".into()),
        ("business_lookup".into(), "Ctrl+Alt+K".into()),
        ("stock_privacy".into(), "Ctrl+Alt+J".into()),
    ])
}

fn shortcut_config_path() -> Option<std::path::PathBuf> {
    dirs_next::config_dir().map(|dir| dir.join("xiaomishu").join("shortcuts.json"))
}

fn load_shortcut_config() -> HashMap<String, String> {
    let mut config = default_shortcut_config();
    if let Some(path) = shortcut_config_path() {
        if let Ok(text) = std::fs::read_to_string(path) {
            if let Ok(saved) = serde_json::from_str::<HashMap<String, String>>(&text) {
                for (key, value) in saved {
                    // 空值是用户主动关闭某项快捷键的持久化选择，不能在重启后
                    // 又悄悄恢复为默认键。
                    if config.contains_key(&key) {
                        config.insert(key, value);
                    }
                }
            }
        }
    }
    config.insert("toggle".into(), "Alt+C".into());
    config
}

fn save_shortcut_config(config: &HashMap<String, String>) -> Result<(), String> {
    let Some(path) = shortcut_config_path() else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("保存快捷键配置目录失败: {}", e))?;
    }
    let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("保存快捷键配置失败: {}", e))
}

fn screenshot_shortcut_candidates(preferred: &str) -> Vec<String> {
    let mut candidates = vec![preferred.to_string()];
    for fallback in ["Ctrl+Shift+F11", "Ctrl+Alt+Shift+F11", "Ctrl+Alt+Shift+F12"] {
        if !candidates.iter().any(|item| item.eq_ignore_ascii_case(fallback)) {
            candidates.push(fallback.into());
        }
    }
    candidates
}

/// 只关闭显示器电源管理状态：不锁屏、不睡眠，也不影响正在运行的程序。
/// Windows 会在下一次鼠标移动或键盘输入时自行唤醒显示器。
#[cfg(windows)]
fn turn_off_displays() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, SC_MONITORPOWER, WM_SYSCOMMAND,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let modifiers = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN];
    while modifiers.iter().any(|&key| unsafe { GetAsyncKeyState(key as i32) } < 0) {
        if std::time::Instant::now() >= deadline { return; }
        thread::sleep(Duration::from_millis(10));
    }

    // Let Windows finish handling the release before switching off the display.
    thread::sleep(Duration::from_millis(100));
    unsafe {
        // Dispatch directly through Windows' default handler on a private
        // native window, so the command never enters a Tauri window's loop.
        let target = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, windows_sys::w!("STATIC"),
            std::ptr::null(), WS_POPUP, 0, 0, 0, 0, std::ptr::null_mut(),
            std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null(),
        );
        if target.is_null() {
            log::warn!("无法创建关屏所需的系统窗口：{}", std::io::Error::last_os_error());
            return;
        }
        DefWindowProcW(target, WM_SYSCOMMAND, SC_MONITORPOWER as usize, 2);
        DestroyWindow(target);
    }
}

#[cfg(desktop)]
fn shortcut_matches(configured: &str, pressed: &tauri_plugin_global_shortcut::Shortcut) -> bool {
    use std::str::FromStr;
    tauri_plugin_global_shortcut::Shortcut::from_str(configured)
        .is_ok_and(|shortcut| shortcut == *pressed)
}

#[cfg(desktop)]
fn is_main_shortcut(binding: &str) -> bool {
    binding.parse().is_ok_and(|shortcut| shortcut_matches("Alt+C", &shortcut))
}

#[cfg(test)]
mod shortcut_tests {
    use super::{screenshot_shortcut_candidates, shortcut_matches};
    use std::str::FromStr;
    use tauri_plugin_global_shortcut::Shortcut;

    #[test]
    fn keeps_preference_first_without_duplicate_fallbacks() {
        let candidates = screenshot_shortcut_candidates("Ctrl+Shift+X");
        assert_eq!(candidates, [
            "Ctrl+Shift+X", "Ctrl+Shift+F11", "Ctrl+Alt+Shift+F11", "Ctrl+Alt+Shift+F12",
        ]);
        assert_eq!(screenshot_shortcut_candidates("Ctrl+Shift+X")[0], "Ctrl+Shift+X");
        for candidate in candidates {
            assert!(Shortcut::from_str(&candidate).is_ok(), "{candidate}");
        }
    }

    #[test]
    fn screen_off_default_shortcut_is_valid() {
        assert!(Shortcut::from_str("Ctrl+Alt+O").is_ok());
        let configured = Shortcut::from_str("Ctrl+Alt+Q").unwrap();
        assert!(shortcut_matches("Ctrl+Alt+KeyQ", &configured));
        assert!(!shortcut_matches("Ctrl+Alt+O", &configured));
    }

    #[test]
    fn only_explicit_show_requests_wake_the_main_window() {
        use super::InstanceRequest;
        let requests = [
            ("", false), ("{}", false), (r#"{"show":false}"#, false),
            (r#"{"batch_print_manifest":"selected.json"}"#, false),
            (r#"{"batch_print_manifest":null,"show":true}"#, false),
            (r#"{"show":true}"#, true),
        ];
        for (payload, expected) in requests {
            let request = serde_json::from_str::<InstanceRequest>(payload);
            assert_eq!(matches!(request, Ok(InstanceRequest::MainWindow { show: true, .. })), expected);
        }
    }

    #[test]
    fn print_activation_requires_its_manifest() {
        use super::batch_print_manifest_arg;
        let parse = |args: &[&str]| batch_print_manifest_arg(args.iter().map(std::ffi::OsString::from));
        assert_eq!(parse(&[]), Ok(None));
        assert!(parse(&["--batch-print-manifest"]).is_err());
        assert!(parse(&["--batch-print-manifest", ""]).is_err());
        assert_eq!(parse(&["--batch-print-manifest", "批量打印.json"]), Ok(Some("批量打印.json".into())));
    }

    #[test]
    fn main_shortcut_aliases_are_reserved_for_the_native_handler() {
        assert!(super::is_main_shortcut("Alt+KeyC"));
        assert!(super::is_main_shortcut("Alt+C"));
        assert!(!super::is_main_shortcut("Ctrl+Alt+C"));
    }

    #[test]
    fn matches_registered_shortcut_despite_plugin_display_format() {
        let pressed = Shortcut::from_str("Ctrl+Shift+X").unwrap();
        assert_ne!(pressed.to_string().to_ascii_lowercase(), "ctrl+shift+x");
        assert!(shortcut_matches("Ctrl+Shift+X", &pressed));
        assert!(shortcut_matches("Shift+Control+KeyX", &pressed));
        assert!(!shortcut_matches("Ctrl+Shift+V", &pressed));
    }
}

fn popup_position_near_cursor(
    app: &tauri::AppHandle,
    cursor_x: i32,
    cursor_y: i32,
    popup_w: i32,
    popup_h: i32,
) -> PhysicalPosition<i32> {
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
    PhysicalPosition::new(x, y)
}

// QQ 风格侧滑状态
#[derive(Clone, Default)]
pub(crate) struct SlideState {
    visible: bool,
}

static MAIN_WINDOW_TOGGLING: AtomicBool = AtomicBool::new(false);

struct MainWindowToggleGuard;

impl Drop for MainWindowToggleGuard {
    fn drop(&mut self) {
        MAIN_WINDOW_TOGGLING.store(false, Ordering::SeqCst);
    }
}

fn set_main_window_visible(
    w: &tauri::WebviewWindow,
    state: &Arc<Mutex<SlideState>>,
    visible: bool,
) {
    if MAIN_WINDOW_TOGGLING.swap(true, Ordering::SeqCst) {
        return;
    }
    let _guard = MainWindowToggleGuard;
    let edge_state = w
        .app_handle()
        .state::<Arc<Mutex<edge_auto_hide::EdgeAutoHideState>>>()
        .inner()
        .clone();

    if visible {
        edge_auto_hide::prepare_for_external_show(w, &edge_state);
        #[cfg(windows)]
        {
            focus_guard::save_foreground_window();
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
                let _ = AllowSetForegroundWindow(0xFFFFFFFF);
            }
        }
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        edge_auto_hide::resume(w, &edge_state);
    } else {
        edge_auto_hide::suspend(&edge_state);
        let _ = w.hide();
    }
    state.lock().unwrap().visible = visible;
}

async fn slide_window_in(w: &tauri::WebviewWindow, state: &Arc<Mutex<SlideState>>) {
    set_main_window_visible(w, state, true);
}

async fn slide_window_out(w: &tauri::WebviewWindow, state: &Arc<Mutex<SlideState>>) {
    set_main_window_visible(w, state, false);
}

async fn slide_window_toggle(w: &tauri::WebviewWindow, state: &Arc<Mutex<SlideState>>) {
    let visible = w.is_visible().unwrap_or(false);
    set_main_window_visible(w, state, !visible);
}

async fn show_main_window_impl(app: tauri::AppHandle, state: Arc<Mutex<SlideState>>) -> Result<(), String> {
    let Some(w) = app.get_webview_window("main") else {
        return Err("主窗口不存在".into());
    };
    slide_window_in(&w, &state).await;
    Ok(())
}

async fn hide_main_window_impl(app: tauri::AppHandle, state: Arc<Mutex<SlideState>>) -> Result<(), String> {
    let Some(w) = app.get_webview_window("main") else {
        return Err("主窗口不存在".into());
    };
    slide_window_out(&w, &state).await;
    Ok(())
}

pub(crate) async fn toggle_main_window_impl(app: tauri::AppHandle, state: Arc<Mutex<SlideState>>) -> Result<(), String> {
    let Some(w) = app.get_webview_window("main") else {
        return Err("主窗口不存在".into());
    };
    slide_window_toggle(&w, &state).await;
    Ok(())
}

pub(crate) fn toggle_main_window_now(app: &tauri::AppHandle) {
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    let state = app.state::<Arc<Mutex<SlideState>>>().inner().clone();
    let visible = w.is_visible().unwrap_or(false);
    set_main_window_visible(&w, &state, !visible);
}

#[derive(Serialize, Clone)]
struct ClipboardPayload {
    r#type: String,
    content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    files: Option<Vec<clipboard_win::FileInfo>>,
}

/// 尝试成为主实例：启动 TCP 监听
fn try_become_primary() -> Option<TcpListener> {
    TcpListener::bind(("127.0.0.1", SINGLE_INSTANCE_PORT)).ok()
}

/// 唤醒已有实例
fn wake_existing_instance(manifest: Option<&std::path::Path>) -> bool {
    if let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", SINGLE_INSTANCE_PORT)) {
        #[cfg(windows)]
        if manifest.is_some() {
            if let Some(pid) = batch_print::print_listener_pid(SINGLE_INSTANCE_PORT) {
                unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid); }
            }
        }
        let payload = match manifest {
            Some(path) => serde_json::json!({"batch_print_manifest": path}),
            None => serde_json::json!({"show": true}),
        };
        stream.write_all(payload.to_string().as_bytes()).is_ok()
    } else {
        false
    }
}

#[derive(serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum InstanceRequest {
    BatchPrint { batch_print_manifest: std::path::PathBuf },
    MainWindow { show: bool, #[serde(default)] acknowledge: bool },
}

fn batch_print_manifest_arg(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<Option<PathBuf>, &'static str> {
    if args.any(|arg| arg == "--batch-print-manifest") {
        return args.next().filter(|path| !path.is_empty()).map(PathBuf::from)
            .map(Some).ok_or("批量打印启动参数缺少清单路径");
    }
    Ok(None)
}

fn read_batch_print_manifest(path: &std::path::Path) -> Vec<String> {
    let temp = std::env::temp_dir();
    let valid_name = path.file_name().and_then(|x| x.to_str())
        .is_some_and(|name| name.starts_with("xiaomishu-batch-") && name.ends_with(".json"));
    if !valid_name || path.parent() != Some(temp.as_path()) { return vec![]; }
    let result = (|| {
        if std::fs::metadata(path).ok()?.len() > 1_000_000 { return None; }
        let data = std::fs::read(path).ok()?;
        serde_json::from_slice::<Vec<String>>(&data).ok()
    })().unwrap_or_default();
    let _ = std::fs::remove_file(path);
    result
}

async fn open_batch_print_window(app: &tauri::AppHandle) -> Result<(), String> {
    static OPENING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _opening = OPENING.lock().await;
    let label = "batch-print";
    let window = match app.get_webview_window(label) {
        Some(window) => window,
        None => tauri::WebviewWindowBuilder::new(app, label, tauri::WebviewUrl::App("batch-print.html".into()))
            .title("批量打印").inner_size(1120.0, 760.0).min_inner_size(920.0, 600.0).center()
            .visible(false).focused(false).build().map_err(|e| format!("打开批量打印窗口失败：{e}"))?,
    };
    window.emit("batch-print-files-added", ()).map_err(|e| e.to_string())?;
    if window.is_minimized().map_err(|e| e.to_string())? {
        window.unminimize().map_err(|e| e.to_string())?;
    }
    window.show().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn open_batch_print(app: tauri::AppHandle) -> Result<(), String> { open_batch_print_window(&app).await }

#[tauri::command]
fn batch_print_take_pending(state: tauri::State<'_, Mutex<Vec<String>>>) -> Vec<String> {
    std::mem::take(&mut *state.lock().unwrap())
}

#[tauri::command]
async fn show_main_window(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<Mutex<SlideState>>>,
) -> Result<(), String> {
    show_main_window_impl(app, state.inner().clone()).await
}

#[tauri::command]
async fn hide_main_window(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<Mutex<SlideState>>>,
) -> Result<(), String> {
    hide_main_window_impl(app, state.inner().clone()).await
}

#[tauri::command]
async fn toggle_main_window(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<Mutex<SlideState>>>,
) -> Result<(), String> {
    toggle_main_window_impl(app, state.inner().clone()).await
}

#[tauri::command]
#[cfg(windows)]
fn set_window_opacity(window: tauri::Window, opacity: f64) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowLongW, GetWindowLongW, SetLayeredWindowAttributes,
        GWL_EXSTYLE, WS_EX_LAYERED, LWA_ALPHA,
    };
    let hwnd = window.hwnd().map_err(|e| format!("{}", e))?;
    let h = hwnd.0;
    unsafe {
        let ex_style = GetWindowLongW(h as _, GWL_EXSTYLE) as u32;
        SetWindowLongW(h as _, GWL_EXSTYLE, (ex_style | WS_EX_LAYERED) as _);
        SetLayeredWindowAttributes(h as _, 0, (opacity * 255.0) as u8, LWA_ALPHA);
    }
    Ok(())
}

#[cfg(not(windows))]
fn set_window_opacity(_window: tauri::Window, _opacity: f64) -> Result<(), String> {
    Ok(())
}

#[tauri::command]
fn schedule_shutdown(minutes: u32) -> Result<(), String> {
    Command::new("shutdown")
        .args(["/s", "/t", &(minutes * 60).to_string()])
        .spawn().map_err(|e| format!("关机命令失败: {}", e))?;
    Ok(())
}

#[tauri::command]
fn cancel_shutdown() -> Result<(), String> {
    Command::new("shutdown").arg("/a")
        .spawn().map_err(|e| format!("取消关机失败: {}", e))?;
    Ok(())
}

// ─── 剪贴板浮窗（Copy Creator 灵魂：快捷键调出+鼠标离开自动隐藏） ──

pub(crate) async fn show_clipboard_popup(app: tauri::AppHandle) -> Result<(), String> {
    let label = "clipboard-popup";
    focus_guard::save_foreground_window();

    // 获取光标位置
    #[cfg(windows)]
    let (cx, cy) = {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut pt = std::mem::MaybeUninit::uninit();
        if unsafe { GetCursorPos(pt.as_mut_ptr()) } != 0 {
            let pt = unsafe { pt.assume_init() };
            (pt.x, pt.y)
        } else { (100, 100) }
    };
    #[cfg(not(windows))]
    let (cx, cy) = (100, 100);

    let pos = popup_position_near_cursor(
        &app,
        cx,
        cy,
        CLIPBOARD_POPUP_WIDTH,
        CLIPBOARD_POPUP_HEIGHT,
    );

    if let Some(w) = app.get_webview_window(label) {
        let _ = w.set_position(pos);
        show_clipboard_popup_window(&w);
        let _ = w.emit("clipboard-popup-open", ());
        return Ok(());
    }

    let popup = tauri::WebviewWindowBuilder::new(&app, label, tauri::WebviewUrl::App("clipboard-popup.html".into()))
        .title("剪切板").inner_size(CLIPBOARD_POPUP_WIDTH as f64, CLIPBOARD_POPUP_HEIGHT as f64)
        .position(pos.x as f64, pos.y as f64)
        .decorations(false).always_on_top(true).skip_taskbar(true).resizable(false)
        .shadow(false)
        .visible(false).transparent(true)
        .build().map_err(|e| format!("{}", e))?;
    #[cfg(target_os = "windows")]
    {
        register_clipboard_popup_hwnd(&popup);
        let _ = popup.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
    }
    show_clipboard_popup_window(&popup);
    let _ = popup.emit("clipboard-popup-open", ());
    Ok(())
}

#[tauri::command]
async fn open_clipboard_popup(app: tauri::AppHandle) -> Result<(), String> {
    show_clipboard_popup(app).await
}

#[tauri::command]
fn hide_clipboard_popup(app: tauri::AppHandle) -> Result<(), String> {
    focus_guard::hide_clipboard_popup_window(&app);
    Ok(())
}


// ─── AI 回复窗口（剪贴板 / 便签共用）────────────────

#[derive(Default)]
struct AiReplyState {
    payload: std::sync::Mutex<Option<serde_json::Value>>,
    cancelled: std::sync::Mutex<std::collections::HashSet<u64>>,
    main_bounds_before_action: std::sync::Mutex<Option<(tauri::PhysicalPosition<i32>, tauri::PhysicalSize<u32>)>>,
    pending_note_actions: std::sync::Mutex<std::collections::HashMap<String, serde_json::Value>>,
}

fn place_note_action_preview_window(app: &tauri::AppHandle, result: &tauri::WebviewWindow) {
    let Some(main) = app.get_webview_window("main") else { return; };
    let monitor = main.current_monitor().ok().flatten()
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else { return; };
    let (Ok(main_position), Ok(main_size)) = (main.outer_position(), main.outer_size()) else { return; };
    let area = monitor.work_area();
    let scale = monitor.scale_factor().max(1.0);
    let width = (420.0 * scale).round().min(area.size.width as f64) as u32;
    let height = (650.0 * scale).round().min(area.size.height as f64) as u32;
    let gap = (12.0 * scale).round() as i32;
    let right = main_position.x + main_size.width as i32 + gap;
    let left = main_position.x - width as i32 - gap;
    let x = if right + width as i32 <= area.position.x + area.size.width as i32 {
        right
    } else if left >= area.position.x {
        left
    } else {
        main_position.x + (main_size.width as i32 - width as i32) / 2
    }.max(area.position.x)
        .min(area.position.x + area.size.width as i32 - width as i32);
    let y = (main_position.y + (main_size.height as i32 - height as i32) / 2)
        .max(area.position.y)
        .min(area.position.y + area.size.height as i32 - height as i32);
    let _ = result.set_size(tauri::PhysicalSize::new(width, height));
    let _ = result.set_position(tauri::PhysicalPosition::new(x, y));
}

fn arrange_note_action_windows(app: &tauri::AppHandle) -> Result<(), String> {
    let main = app.get_webview_window("main").ok_or("找不到财务小秘书主窗口")?;
    let result = app.get_webview_window("ai-reply").ok_or("行动建议结果窗口已关闭")?;
    let monitor = main.current_monitor().ok().flatten()
        .or_else(|| app.primary_monitor().ok().flatten())
        .ok_or("无法识别当前显示器")?;
    let (position, size) = (main.outer_position().map_err(|e| e.to_string())?, main.outer_size().map_err(|e| e.to_string())?);
    let area = monitor.work_area();
    let scale = monitor.scale_factor().max(1.0);
    let gap = (16.0 * scale).round() as i32;
    let width = size.width.min(((area.size.width as i32 - gap).max(2) / 2) as u32);
    let height = size.height.min(area.size.height);
    let shared_size = tauri::PhysicalSize::new(width, height);
    let pair_width = width as i32 * 2 + gap;
    let left = area.position.x + (area.size.width as i32 - pair_width).max(0) / 2;
    let top = position.y.max(area.position.y)
        .min(area.position.y + area.size.height as i32 - height as i32);
    {
        let state = app.state::<AiReplyState>();
        let mut previous = state.main_bounds_before_action.lock().unwrap();
        if previous.is_none() { *previous = Some((position, size)); }
    }
    main.set_size(shared_size).map_err(|e| format!("无法调整主窗口尺寸：{e}"))?;
    main.set_position(tauri::PhysicalPosition::new(left, top)).map_err(|e| format!("无法摆放主窗口：{e}"))?;
    result.set_size(shared_size).map_err(|e| format!("无法调整结果窗口尺寸：{e}"))?;
    result.set_position(tauri::PhysicalPosition::new(left + width as i32 + gap, top)).map_err(|e| format!("无法摆放结果窗口：{e}"))?;
    result.set_focus().map_err(|e| format!("无法聚焦结果窗口：{e}"))?;
    Ok(())
}

fn restore_main_after_action(app: &tauri::AppHandle) {
    let state = app.state::<AiReplyState>();
    let previous = state.main_bounds_before_action.lock().unwrap().take();
    if let (Some((position, size)), Some(main)) = (previous, app.get_webview_window("main")) {
        // The user may have put the main window away since requesting the side-by-side layout.
        let edge = app.state::<Arc<Mutex<edge_auto_hide::EdgeAutoHideState>>>();
        if !main.is_visible().unwrap_or(false) || main.is_minimized().unwrap_or(true)
            || main.is_maximized().unwrap_or(true) || edge.lock().unwrap().is_retracted() {
            return;
        }
        let _ = main.set_size(size);
        let _ = main.set_position(position);
    }
}

async fn open_ai_reply_window_impl(app: tauri::AppHandle, text: String, source: String, note_id: Option<String>, action: Option<String>, note_snapshot: Option<String>, result: Option<serde_json::Value>) -> Result<(), String> {
    let note_action = source == "note" && action.as_deref() == Some("note_actions");
    let has_result = result.is_some();
    let payload = serde_json::json!({ "text": text, "source": source, "noteId": note_id, "action": action, "noteSnapshot": note_snapshot, "result": result });
    *app.state::<AiReplyState>().payload.lock().unwrap() = Some(payload);
    if let Some(window) = app.get_webview_window("ai-reply") {
        if note_action { place_note_action_preview_window(&app, &window); let _ = window.set_title("便签行动建议"); }
        if note_action && !has_result { let _ = window.hide(); } else { let _ = window.show(); let _ = window.set_focus(); }
        let _ = app.emit("ai-reply-payload", ());
        return Ok(());
    }
    // 与 notes.rs 同一原因：在命令上下文里直接 build 可能得到空白 WebView2，
    // 必须切到主线程/事件循环里创建窗口，否则用户看到的就是白屏。
    let handle = app.clone();
    let (reply, ready) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let result = tauri::WebviewWindowBuilder::new(&handle, "ai-reply",
                tauri::WebviewUrl::App("index.html?window=ai-reply".into()))
            .title(if note_action { "便签行动建议" } else { "AI 处理" })
            .inner_size(if note_action { 420.0 } else { 500.0 }, if note_action { 650.0 } else { 680.0 })
            .min_inner_size(360.0, 440.0)
            .decorations(false).center().visible(!note_action || result.is_some())
            .build().map_err(|e| format!("打开 AI 回复窗口失败：{e}"));
        if let Ok(window) = &result {
            if note_action { place_note_action_preview_window(&handle, window); }
            let app = handle.clone();
            window.on_window_event(move |event| {
                if matches!(event, tauri::WindowEvent::Destroyed) {
                    restore_main_after_action(&app);
                }
            });
        }
        let _ = reply.send(result.map(|_| ()));
    }).map_err(|e| format!("AI 回复窗口调度失败：{e}"))?;
    ready.await.map_err(|_| "AI 回复窗口初始化中断".to_string())?.map(|_| ())?;
    Ok(())
}



#[tauri::command]
async fn open_ai_reply_window(app: tauri::AppHandle, text: String, source: String, note_id: Option<String>, action: Option<String>, note_snapshot: Option<String>) -> Result<(), String> {
    open_ai_reply_window_impl(app, text, source, note_id, action, note_snapshot, None).await
}

#[tauri::command]
async fn show_note_action_result(app: tauri::AppHandle, text: String, note_id: String, note_snapshot: String, output: String, model: String, advice: Option<serde_json::Value>) -> Result<(), String> {
    open_ai_reply_window_impl(app, text, "note".into(), Some(note_id), Some("note_actions".into()), Some(note_snapshot), Some(serde_json::json!({ "output": output, "model": model, "advice": advice }))).await
}

#[tauri::command]
fn queue_note_action_result(app: tauri::AppHandle, note_id: String, text: String, snapshot: String, output: String, model: String, advice: Option<serde_json::Value>) -> Result<(), String> {
    let result = serde_json::json!({ "text": text, "snapshot": snapshot, "output": output, "model": model, "advice": advice });
    app.state::<AiReplyState>().pending_note_actions.lock().unwrap().insert(note_id.clone(), result);
    app.emit("note-action-result-ready", note_id).map_err(|e| format!("通知便签结果失败：{e}"))
}

#[tauri::command]
fn take_note_action_result(app: tauri::AppHandle, note_id: String) -> Option<serde_json::Value> {
    app.state::<AiReplyState>().pending_note_actions.lock().unwrap().remove(&note_id)
}

#[tauri::command]
fn arrange_note_action_result(app: tauri::AppHandle) -> Result<(), String> {
    arrange_note_action_windows(&app)
}

#[tauri::command]
fn ai_reply_payload(app: tauri::AppHandle) -> Option<serde_json::Value> {
    app.state::<AiReplyState>().payload.lock().unwrap().clone()
}

/// 用户点“取消”：登记请求号，Rust 侧在模型返回后立即丢弃，不再做无谓的重试调用。








#[tauri::command]
fn ai_reply_cancel(app: tauri::AppHandle, id: u64) {
    app.state::<AiReplyState>().cancelled.lock().unwrap().insert(id);
}

pub fn ai_reply_cancelled(app: &tauri::AppHandle, id: u64) -> bool {
    app.state::<AiReplyState>().cancelled.lock().unwrap().contains(&id)
}

pub fn ai_reply_forget(app: &tauri::AppHandle, id: u64) {
    app.state::<AiReplyState>().cancelled.lock().unwrap().remove(&id);
}

#[tauri::command]
fn hide_radial_menu(app: tauri::AppHandle) -> Result<(), String> {
    focus_guard::hide_radial_menu_window(&app);
    Ok(())
}

// ─── 灵犀对账 ────────────────────────────────────────

#[tauri::command]
async fn open_bank_recon(app: tauri::AppHandle) -> Result<(), String> {
    let label = "bank-recon";
    if let Some(w) = app.get_webview_window(label) { let _ = w.set_focus(); return Ok(()); }
    tauri::WebviewWindowBuilder::new(&app, label, tauri::WebviewUrl::App("bank-recon.html".into()))
        .title("灵犀对账").inner_size(1100.0, 750.0).min_inner_size(800.0, 500.0).center()
        .build().map_err(|e| format!("{}", e))?;
    Ok(())
}

// ─── 发票对账工具 ────────────────────────────────────

#[tauri::command]
async fn open_invoice_recon(app: tauri::AppHandle) -> Result<(), String> {
    let label = "invoice-recon";
    if let Some(w) = app.get_webview_window(label) { let _ = w.set_focus(); return Ok(()); }
    tauri::WebviewWindowBuilder::new(&app, label, tauri::WebviewUrl::App("invoice-recon.html".into()))
        .title("发票对账与销项税额核销").inner_size(1200.0, 800.0).min_inner_size(900.0, 600.0).center()
        .build().map_err(|e| format!("{}", e))?;
    Ok(())
}

// ─── 语义知识库 ─────────────────────────────────────

#[tauri::command]
async fn open_knowledge_graph(app: tauri::AppHandle) -> Result<(), String> {
    let label = "knowledge";
    if let Some(w) = app.get_webview_window(label) { let _ = w.unminimize(); let _ = w.show(); let _ = w.set_focus(); return Ok(()); }
    tauri::WebviewWindowBuilder::new(&app, label, tauri::WebviewUrl::App("knowledge.html".into()))
        .title("语义知识库").inner_size(980.0, 730.0).min_inner_size(520.0, 440.0).center()
        .build().map_err(|e| format!("{}", e))?;
    Ok(())
}

#[tauri::command]
async fn open_ai_news(app: tauri::AppHandle) -> Result<(), String> {
    static OPENING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _opening = OPENING.lock().await;
    let label = "ai-news";
    let window = match app.get_webview_window(label) {
        Some(window) => window,
        None => tauri::WebviewWindowBuilder::new(&app, label, tauri::WebviewUrl::App("index.html?window=ai-news".into()))
            .title("AI 资讯").inner_size(640.0, 590.0).min_inner_size(340.0, 360.0)
            .center().visible(false).focused(false).build().map_err(|error| error.to_string())?,
    };
    if window.is_minimized().map_err(|error| error.to_string())? {
        window.unminimize().map_err(|error| error.to_string())?;
    }
    window.show().map_err(|error| error.to_string())?;
    window.set_focus().map_err(|error| error.to_string())
}

#[tauri::command]
fn ai_news_open_link(app: tauri::AppHandle, url: String) -> Result<(), String> {
    use tauri_plugin_shell::ShellExt;
    let url = ai_news::news_web_url(&url).ok_or("资讯链接不是有效的网页地址")?;
    #[allow(deprecated)]
    app.shell().open(url, None).map_err(|error| format!("无法打开系统浏览器：{error}"))
}

// ─── 快照管理 ────────────────────────────────────────

use std::path::PathBuf;
use serde::Deserialize;

#[derive(Debug, Serialize, Deserialize, Clone)]
struct SnapshotMeta { period: String, created_at: String, matched_count: usize, unmatched_count: usize, match_rate: f64, bank_balance: f64, book_balance: f64 }

fn snap_dir() -> PathBuf { std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| PathBuf::from(".")).join("snapshots") }

#[tauri::command]
async fn save_snapshot(period: String, meta: SnapshotMeta, data: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = snap_dir(); std::fs::create_dir_all(&dir).map_err(|e| format!("{}", e))?;
        std::fs::write(dir.join(format!("{}.json", period)), serde_json::json!({"meta":meta,"data":data}).to_string()).map_err(|e| format!("{}", e))
    }).await.map_err(|e| format!("保存快照异常: {}", e))?
}

#[tauri::command]
async fn load_snapshots() -> Result<Vec<serde_json::Value>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let dir = snap_dir(); if !dir.exists() { return Ok(vec![]); }
        let mut snaps = Vec::new();
        for entry in std::fs::read_dir(&dir).map_err(|e| format!("{}", e))? {
            let entry = entry.map_err(|e| format!("{}", e))?;
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("json") {
                if let Ok(meta) = std::fs::metadata(&p) { if meta.len() > 20_000_000 { continue; } }
                if let Ok(content) = std::fs::read_to_string(&p) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) {
                        if val.get("meta").is_some() { snaps.push(val); }
                    }
                }
            }
        }
        snaps.sort_by(|a,b| b["meta"]["period"].as_str().unwrap_or("").cmp(a["meta"]["period"].as_str().unwrap_or("")));
        Ok(snaps)
    }).await.map_err(|e| format!("加载快照异常: {}", e))?
}

#[tauri::command]
async fn load_snapshot_data(period: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = snap_dir().join(format!("{}.json", period));
        if !path.exists() { return Err("快照文件不存在".into()); }
        if let Ok(meta) = std::fs::metadata(&path) { if meta.len() > 20_000_000 { return Err("快照文件过大(>20MB)".into()); } }
        let content = std::fs::read_to_string(&path).map_err(|e| format!("读取失败:{}", e))?;
        let val: serde_json::Value = serde_json::from_str(&content).map_err(|e| format!("解析失败:{}", e))?;
        val["data"].as_str().map(|s| s.to_string()).ok_or("快照数据格式异常".into())
    }).await.map_err(|e| format!("加载快照数据异常: {}", e))?
}

#[tauri::command]
async fn delete_snapshot(period: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = snap_dir().join(format!("{}.json", period));
        if path.exists() { std::fs::remove_file(path).map_err(|e| format!("{}", e))?; }
        Ok(())
    }).await.map_err(|e| format!("删除快照异常: {}", e))?
}

// ─── 退出程序 ──────────────────────────────────────

#[tauri::command]
fn quit_app() {
    std::process::exit(0);
}

// ─── 剪贴板 + 短语查询（径向菜单浮窗使用） ──────────

fn open_efficiency_db(app: &tauri::AppHandle) -> Result<rusqlite::Connection, String> {
    let db_path = app.path().app_data_dir().map_err(|e| format!("数据目录: {}", e))?;
    std::fs::create_dir_all(&db_path).map_err(|e| format!("创建数据目录: {}", e))?;
    let db_file = db_path.join("efficiency.db");
    let conn = rusqlite::Connection::open(&db_file).map_err(|e| format!("打开数据库: {}", e))?;
    conn.busy_timeout(Duration::from_secs(2)).map_err(|e| format!("设置数据库等待时间: {}", e))?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS clipboard_items (
            id TEXT PRIMARY KEY, content TEXT NOT NULL, type TEXT NOT NULL,
            timestamp INTEGER NOT NULL, pinned INTEGER DEFAULT 0,
            file_path TEXT, file_name TEXT, file_size INTEGER, smart_form TEXT
        )",
        [],
    ).map_err(|e| format!("初始化剪贴板表: {}", e))?;
    for (col, ty) in [
        ("file_path", "TEXT"),
        ("file_name", "TEXT"),
        ("file_size", "INTEGER"),
        ("smart_form", "TEXT"),
    ] {
        let _ = conn.execute(&format!("ALTER TABLE clipboard_items ADD COLUMN {} {}", col, ty), []);
    }
    conn.execute(
        "CREATE TABLE IF NOT EXISTS snippets (
            id TEXT PRIMARY KEY, title TEXT NOT NULL, content TEXT NOT NULL,
            category TEXT, created_at INTEGER NOT NULL
        )",
        [],
    ).map_err(|e| format!("初始化短语表: {}", e))?;
    let _ = conn.execute("ALTER TABLE snippets ADD COLUMN category TEXT", []);
    Ok(conn)
}

fn persist_clipboard_payload(
    conn: &mut rusqlite::Connection,
    payload: &ClipboardPayload,
    timestamp: i64,
) -> rusqlite::Result<()> {
    let transaction = conn.transaction()?;
    let mut insert = transaction.prepare(
        "INSERT INTO clipboard_items (id, content, type, timestamp, pinned, file_path, file_name, file_size) \
         VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7)",
    )?;
    if payload.r#type == "files" {
        if let Some(files) = &payload.files {
            for file in files {
                insert.execute(rusqlite::params![
                    uuid::Uuid::new_v4().to_string(), file.path, "file", timestamp,
                    file.path, file.name, file.size as i64,
                ])?;
            }
        }
    } else {
        insert.execute(rusqlite::params![
            uuid::Uuid::new_v4().to_string(), payload.content, payload.r#type, timestamp,
            None::<String>, None::<String>, None::<i64>,
        ])?;
    }
    drop(insert);
    transaction.commit()
}

fn record_clipboard_change(app: &tauri::AppHandle, payload: ClipboardPayload) -> bool {
    let saved = open_efficiency_db(app).and_then(|mut conn| {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_millis() as i64;
        persist_clipboard_payload(&mut conn, &payload, timestamp).map_err(|e| e.to_string())
    });
    if let Err(error) = saved {
        log::error!("保存剪贴板记录失败，稍后重试: {}", error);
        return false;
    }
    let _ = app.emit("clipboard-change", serde_json::json!({"type":payload.r#type}));
    let _ = app.emit("clipboard-recorded", ());
    true
}

#[cfg(test)]
mod clipboard_persistence_tests {
    use super::*;

    #[test]
    fn saves_clipboard_without_webview_and_expands_file_copies() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE clipboard_items (
                id TEXT PRIMARY KEY, content TEXT NOT NULL, type TEXT NOT NULL,
                timestamp INTEGER NOT NULL, pinned INTEGER DEFAULT 0,
                file_path TEXT, file_name TEXT, file_size INTEGER, smart_form TEXT
            );",
        ).unwrap();
        persist_clipboard_payload(&mut conn, &ClipboardPayload {
            r#type: "text".into(), content: "后台复制".into(), files: None,
        }, 123).unwrap();
        persist_clipboard_payload(&mut conn, &ClipboardPayload {
            r#type: "files".into(), content: "a.xlsx, b.xlsx".into(),
            files: Some(["a.xlsx", "b.xlsx"].map(|name| clipboard_win::FileInfo {
                path: format!("C:\\{name}"), name: name.into(), extension: "xlsx".into(),
                size: 42, is_dir: false,
            }).to_vec()),
        }, 124).unwrap();
        let records: Vec<(String, String, Option<String>)> = conn.prepare(
            "SELECT content, type, file_name FROM clipboard_items ORDER BY timestamp, content",
        ).unwrap().query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap().map(Result::unwrap).collect();
        assert_eq!(records, vec![
            ("后台复制".into(), "text".into(), None),
            ("C:\\a.xlsx".into(), "file".into(), Some("a.xlsx".into())),
            ("C:\\b.xlsx".into(), "file".into(), Some("b.xlsx".into())),
        ]);
    }
}

#[tauri::command]
async fn get_clipboard_records(app: tauri::AppHandle, limit: Option<u32>) -> Result<Vec<serde_json::Value>, String> {
    let limit = limit.unwrap_or(200);
    let conn = open_efficiency_db(&app)?;
    let mut stmt = conn.prepare("SELECT id, content, type, timestamp, pinned, file_path, file_name, file_size, smart_form FROM clipboard_items ORDER BY timestamp DESC LIMIT ?1")
        .map_err(|e| format!("查询: {}", e))?;
    let rows = stmt.query_map(rusqlite::params![limit], |row| {
        Ok(serde_json::json!({
            "id": row.get::<_,String>(0)?,
            "content": row.get::<_,String>(1)?,
            "type": row.get::<_,String>(2)?,
            "timestamp": row.get::<_,i64>(3)?,
            "pinned": row.get::<_,i64>(4)? == 1,
            "file_path": row.get::<_,Option<String>>(5)?,
            "file_name": row.get::<_,Option<String>>(6)?,
            "file_size": row.get::<_,Option<i64>>(7)?,
            "smart_form": row.get::<_,Option<String>>(8)?,
        }))
    }).map_err(|e| format!("查询行: {}", e))?;
    let mut result = Vec::new();
    for r in rows { if let Ok(v) = r { result.push(v); } }
    Ok(result)
}

#[tauri::command]
async fn get_all_snippets(app: tauri::AppHandle) -> Result<Vec<serde_json::Value>, String> {
    let conn = notes::open_db(&app)?;
    let mut stmt = conn.prepare("SELECT id, title, content, category, created_at FROM sticky_notes ORDER BY updated_at DESC")
        .map_err(|e| format!("查询: {}", e))?;
    let rows = stmt.query_map([], |row| {
        Ok(serde_json::json!({
            "id": row.get::<_,String>(0)?,
            "title": row.get::<_,String>(1)?,
            "content": row.get::<_,String>(2)?,
            "category": row.get::<_,Option<String>>(3)?,
            "created_at": row.get::<_,i64>(4)?,
        }))
    }).map_err(|e| format!("查询行: {}", e))?;
    let mut result = Vec::new();
    for r in rows { if let Ok(v) = r { result.push(v); } }
    Ok(result)
}

// ─── 粘贴到前台窗口 ─────────────────────────────────

#[tauri::command]
fn paste_snippet(app: tauri::AppHandle, content: String) -> Result<(), String> {
    if content.is_empty() {
        focus_guard::paste_existing_clipboard(app)
    } else {
        focus_guard::paste_text(app, content)
    }
}

// ─── 动态快捷键更新 ─────────────────────────────────

#[tauri::command]
fn update_global_shortcut(
    app: tauri::AppHandle,
    state: tauri::State<'_, ShortcutMap>,
    action: String,
    new_shortcut: String,
) -> Result<String, String> {
    #[cfg(desktop)]
    {
        use tauri_plugin_global_shortcut::GlobalShortcutExt;
        let mut config = state.lock().unwrap();
        if !config.preferred.contains_key(&action) {
            return Err(format!("未知快捷键动作: {}", action));
        }
        let new_shortcut = new_shortcut.trim().to_string();
        let unbind = new_shortcut.is_empty();
        if action != "toggle" && is_main_shortcut(&new_shortcut) {
            return Err("Alt+C 已用于显示或收起主界面，请为此功能选择其他快捷键".into());
        }
        let old_shortcut = config.active.get(&action).cloned().unwrap_or_default();
        let old_preferred = config.preferred.get(&action).cloned().unwrap_or_default();
        if old_shortcut == new_shortcut && old_preferred == new_shortcut {
            return Ok(new_shortcut);
        }
        if action == "toggle" {
            if new_shortcut != "Alt+C" {
                return Err("当前 Windows 原生唤醒快捷键固定为 Alt+C".into());
            }
            return Ok(new_shortcut);
        }
        if !unbind && old_shortcut != new_shortcut {
            app.global_shortcut().register(new_shortcut.as_str()).map_err(|e| format!("快捷键注册失败: {} (可能被其他应用占用)", e))?;
        }
        let mut preferred = config.preferred.clone();
        preferred.insert(action.clone(), new_shortcut.clone());
        if let Err(error) = save_shortcut_config(&preferred) {
            if old_shortcut != new_shortcut {
                let _ = app.global_shortcut().unregister(new_shortcut.as_str());
            }
            return Err(error);
        }
        if !old_shortcut.is_empty() && old_shortcut != new_shortcut {
            let _ = app.global_shortcut().unregister(old_shortcut.as_str());
        }
        config.preferred = preferred;
        config.active.insert(action, new_shortcut.clone());
        return Ok(new_shortcut);
    }
    #[cfg(not(desktop))]
    { let _ = (app, state, action, new_shortcut); }
    #[cfg(not(desktop))]
    { Err("全局快捷键仅支持桌面版".into()) }
}

#[tauri::command]
fn get_shortcut_config(state: tauri::State<'_, ShortcutMap>) -> Result<HashMap<String, String>, String> {
    let config = state.lock().unwrap();
    let mut result = config.active.clone();
    result.insert("screenshot".into(), config.active.get("screenshot").cloned().unwrap_or_default());
    result.insert("screenshot_preferred".into(), config.preferred.get("screenshot").cloned().unwrap_or_default());
    // 空字符串代表用户明确关闭该快捷键；必须原样返回前端，不能回退到默认值。
    result.insert("business_lookup".into(), config.active.get("business_lookup").cloned().unwrap_or_default());
    result.insert("display_off".into(), config.active.get("display_off").cloned().unwrap_or_default());
    Ok(result)
}

#[cfg(windows)]
pub(crate) fn launch_screenshot_from_hotkey() {
    thread::spawn(|| {
        if let Some(app) = mouse_hook::app_handle() {
            if let Err(error) = light_screenshot::open(&app) {
                log::error!("打开截图窗口失败：{error}");
            }
        }
    });
}

#[tauri::command]
async fn trigger_screenshot(app: tauri::AppHandle) -> Result<String, String> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || light_screenshot::open(&app))
            .await.map_err(|e| format!("截图任务中断：{e}"))??;
        Ok("lightweight".into())
    }
    #[cfg(not(windows))]
    { Err("当前系统不支持截图".into()) }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let manifest = match batch_print_manifest_arg(std::env::args_os().skip(1)) {
        Ok(manifest) => manifest,
        Err(error) => { log::warn!("{error}"); return; }
    };
    let listener = match try_become_primary() {
        Some(l) => l,
        None => {
            wake_existing_instance(manifest.as_deref());
            std::process::exit(0);
        }
    };

    let initial_print_files = manifest.as_deref().map(read_batch_print_manifest).unwrap_or_default();
    let mut context = tauri::generate_context!();
    if manifest.is_some() {
        if let Some(main) = context.config_mut().app.windows.iter_mut().find(|window| window.label == "main") {
            main.visible = false;
            main.focus = false;
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_sql::Builder::default().build())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .manage(Arc::new(Mutex::new(SlideState::default())))
        .manage(Arc::new(Mutex::new(edge_auto_hide::EdgeAutoHideState::default())))
        .manage(notes::HoverState::default())
        .manage(notes::PrivacyState::default())
        .manage(stock_research::mobile::MobileState::default())
        .manage(AiReplyState::default())
        .manage(Mutex::new(initial_print_files.clone()))
        .invoke_handler(tauri::generate_handler![
            open_quick_access_path,
            list_quick_access_recent_files,
            set_quick_access_desktop,
            joint_reconciliation::joint_review_create,
            joint_reconciliation::joint_rerun_local,
            joint_reconciliation::joint_review_load,
            joint_reconciliation::assignment::joint_assignment_prepare,
            joint_reconciliation::assignment::joint_assignment_read,
            joint_reconciliation::assignment::joint_assignment_preview,
            joint_reconciliation::assignment::joint_assignment_commit,
            joint_residual_export::joint_residual_workbook,
            bank_balance_export::bank_balance_workbook,
            joint_reconciliation::joint_review_decide,
            joint_reconciliation::joint_review_manual,
            joint_reconciliation::ai::joint_review_ai,
            joint_reconciliation::ai::joint_cancel_ai,
            schedule_shutdown, cancel_shutdown,
            show_main_window, hide_main_window, toggle_main_window,
            set_window_opacity, open_bank_recon, open_invoice_recon, open_knowledge_graph,
            open_ai_news, ai_news_open_link, ai_news::ai_news_cached, ai_news::ai_news_refresh,
            // AI 决策委员会（独立模块，只新增命令，不改动既有 AI 路由）
            decision_council::dc_open,
            stock_research::stock_open,
            stock_research::stock_entry_visible,
            stock_research::stock_set_entry_visible,
            stock_research::stock_set_opacity,
            stock_research::mobile::stock_mobile_status,
            stock_research::mobile::stock_mobile_start,
            stock_research::mobile::stock_mobile_stop,
            stock_research::mobile::stock_mobile_invite,
            stock_research::mobile::stock_mobile_snapshot_qr,
            stock_research::mobile::stock_mobile_snapshot_pages,
            stock_research::mobile::stock_mobile_approve,
            stock_research::mobile::stock_mobile_revoke,
            stock_research::mobile::stock_mobile_cards,
            stock_research::stock_status,
            stock_research::stock_check_models,
            stock_research::stock_test_models,
            stock_research::stock_install,
            stock_research::stock_remove,
            stock_research::stock_run,
            stock_research::stock_update_history,
            stock_research::stock_intraday_refresh,
            stock_research::stock_screen,
            stock_research::stock_market_screen,
            stock_research::stock_v2_open,
            stock_research::stock_v2_validation,
            stock_research::stock_v2_analysis,
            stock_research::stock_v2_select,
            stock_research::stock_v2_report,
            stock_research::stock_v2_data_status,
            stock_research::stock_v2_refresh_industry,
            stock_research::stock_v2_refresh_valuation,
            stock_research::stock_v2_check_notices,
            stock_research::stock_v2_refresh_notice_index,
            stock_research::stock_v2_intraday,
            stock_research::stock_v2_refresh_history,
            stock_research::stock_v2_deep_research,
            stock_research::stock_v2_saved_research,
            stock_research::stock_odds_reference,
            stock_research::stock_screen_export,
            stock_research::stock_structure_chart,
            stock_research::stock_structure_update,
            stock_research::stock_structure_candidates,
            stock_research::stock_quick_selection,
            stock_research::stock_etf_watch,
            stock_research::stock_cancel,
            stock_research::stock_history,
            stock_research::stock_archive_size,
            decision_council::dc_model_status,
            decision_council::dc_set_preference,
            decision_council::dc_get_preferences,
            decision_council::dc_list_roles,
            decision_council::dc_save_role,
            decision_council::dc_delete_role,
            decision_council::dc_list_sessions,
            decision_council::dc_create_session,
            decision_council::dc_set_consent,
            decision_council::dc_get_session,
            decision_council::dc_start,
            decision_council::dc_start_discussion,
            decision_council::dc_remove_discussion_lens,
            decision_council::dc_invite_discussion_role,
            decision_council::dc_cancel_discussion,
            decision_council::dc_pause,
            decision_council::dc_resume,
            decision_council::dc_cancel,
            decision_council::dc_delete_session,
            decision_council::dc_user_message,
            decision_council::dc_user_message_with_target,
            decision_council::dc_add_evidence,
            decision_council::dc_mark_evidence,
            decision_council::dc_calc,
            decision_council::dc_request_recheck,
            decision_council::dc_submit_approval,
            decision_council::dc_update_contract,
            decision_council::dc_export_markdown,
            decision_council::dc_eval_cases,
            decision_council::dc_eval_run,
            decision_council::dc_eval_results,
            decision_council::dc_search_capability,
            decision_council::dc_add_pasted_source,
            decision_council::dc_read_sheet,
            decision_council::dc_locate_in_sheet,
            decision_council::dc_preview_outbound,
            decision_council::dc_quality_gates,
            decision_council::dc_probe_models,
            decision_council::dc_progress_detail,
            // 「历史抉择镜鉴」V6.2（委员会内部子能力，不新增顶层窗口）
            decision_council::dc_history_state,
            decision_council::dc_history_set_mode,
            decision_council::dc_history_run,
            decision_council::dc_history_cases,
            decision_council::dc_history_reverify,
            decision_council::dc_history_cache,
            decision_council::dc_history_review,
            decision_council::dc_set_decision_mode,
            decision_council::dc_decision_modes,
            decision_council::dc_skill_sources,
            decision_council::dc_list_lens_runs,
            // 「历史抉择镜鉴」V6.2（委员会内部子能力，不新增顶层窗口）
            paste_snippet, trigger_screenshot, light_screenshot::screenshot_get_capture, light_screenshot::screenshot_ready, light_screenshot::screenshot_show,
            light_screenshot::screenshot_copy, light_screenshot::screenshot_cancel,
            shot_line::shot_line, shot_line::shot_hang,
            quit_app, open_batch_print, batch_print_take_pending,
            batch_print::batch_print_inspect, batch_print::batch_print_image_data,
            batch_print::batch_print_list_folder,
            batch_print::batch_print_printers, batch_print::batch_print_one,
            batch_print::batch_print_shell_status, batch_print::batch_print_shell_readiness,
            batch_print::batch_print_shell_change,
            run_recon, save_snapshot, load_snapshots, load_snapshot_data, delete_snapshot,
            reconciliation::inspect_bank_file,
            format_adapter::ai_format_suggest,
            format_adapter::ai_format_confirm,
            update_global_shortcut, get_shortcut_config, open_clipboard_popup, hide_clipboard_popup, hide_radial_menu,
            focus_guard::paste_text, focus_guard::paste_existing_clipboard,
            clipboard_image::clipboard_copy_image, clipboard_image::image_viewer_open, clipboard_image::image_viewer_take,
            get_clipboard_records, clipboard_sync::get_clipboard_changes, efficiency_backup::restore_efficiency_backup, get_all_snippets,
            // Invoice Recon commands
            invoice_db::init_invoice_db,
            invoice_db::import_invoices,
            invoice_db::import_bank_transactions,
            invoice_db::import_bank_transactions_incremental,
            invoice_db::get_all_invoices,
            invoice_db::get_all_bank_transactions,
            invoice_db::get_receipt_ledger,
            invoice_db::refresh_receipt_project_recommendations,
            invoice_db::assign_bank_project,
            invoice_db::create_pending_project_and_assign,
            invoice_db::save_receipt_claim,
            invoice_db::clear_all_data,
            invoice_db::get_import_batches,
            invoice_db::delete_import_batch,
            invoice_db::delete_invoice,
            invoice_db::run_invoice_recon,
            invoice_db::get_match_results,
            invoice_db::get_red_match_results,
            invoice_db::save_manual_bank_match,
            invoice_db::remove_bank_match,
            invoice_db::confirm_bank_match,
            invoice_db::get_invoice_stats,
            invoice_db::get_ar_aging,
            invoice_db::get_invoice_stats_by_counterparty,
            invoice_db::get_recon_summary,
            invoice_db::parse_invoice_file,
            invoice_db::parse_bank_file,
            invoice_db::parse_project_mapping_file,
            invoice_db::parse_project_file,
            invoice_db::get_project_mappings,
            invoice_db::import_project_mappings,
            invoice_db::save_invoice_project,
            invoice_db::delete_project_mapping,
            invoice_db::get_projects,
            invoice_db::import_projects,
            invoice_db::save_project,
            invoice_db::approve_project,
            invoice_db::merge_projects,
            // Tax Recon commands
            invoice_db::parse_tax_file,
            invoice_db::import_tax_entries,
            invoice_db::get_all_tax_entries,
            invoice_db::clear_tax_data,
            invoice_db::run_tax_recon,
            invoice_db::get_tax_match_results,
            invoice_db::get_tax_recon_summary,
            invoice_db::save_manual_tax_match,
            invoice_db::remove_tax_match_group,
            invoice_db::confirm_tax_match_group,
            // AI Match Engine commands
            ai_match_engine::ai_further_match,
            cloud_reconciliation::cloud_reconcile_files,
            cloud_reconciliation::cloud_recon_decide,
            cloud_reconciliation::cloud_recon_load,
            cloud_reconciliation::cloud_recon_rules,
            cloud_reconciliation::cloud_recon_toggle_rule,
            cloud_reconciliation::alias_learning::cloud_recon_learn_alias,
            cloud_reconciliation::cloud_recon_local_matches,
            cloud_reconciliation::cloud_recon_cancel,
            cloud_reconciliation::cloud_recon_unfinished,
            // V5.0：免费候补发现与合格池
            ai_free_pool::ai_free_pool_status,
            ai_free_pool::ai_free_pool_configure,
            ai_free_pool::ai_free_pool_refresh,
            ai_match_engine::ai_confirm_match,
            ai_match_engine::ai_reject_match,
            ai_match_engine::ai_load_config,
            ai_match_engine::ai_load_provider_config,
            ai_match_engine::ai_provider_presets,
            ai_match_engine::ai_save_config,
            clipboard_ai::clipboard_ai_transform,
            clipboard_ai::note_ai_transform, clipboard_ai::ai_reply,
            clipboard_ai::quick_reply_load_config, clipboard_ai::quick_reply_save_config,
            clipboard_ai::quick_reply_list_candidates, clipboard_ai::quick_reply_test_connection,
            fast_ai::fast_ai_load_config, fast_ai::fast_ai_save_config, fast_ai::fast_ai_list_models,
            clipboard_ai::quick_reply_refresh_candidates,
            decision_council::dc_model_scan_status, decision_council::dc_cancel_model_scan,
            decision_council::dc_scan_free_models, decision_council::dc_apply_model_plan,
            open_ai_reply_window, show_note_action_result, arrange_note_action_result, queue_note_action_result, take_note_action_result, ai_reply_payload, ai_reply_cancel,
            notes::notes_list, notes::notes_get, notes::notes_create,
            notes::notes_update, notes::notes_delete, notes::notes_discard_blank, notes::notes_options, notes::notes_set_color,
            notes::notes_set_opacity, notes::notes_apply_opacity,
            notes::notes_set_display, notes::notes_set_hover_pct, notes::notes_set_full_editor,
            notes::notes_set_window_alpha, notes::notes_set_privacy,
            notes::notes_privacy_toggle_all, notes::notes_privacy_status,
            notes::notes_open_window, notes::notes_set_hover_collapsed, notes::notes_save_geometry, notes::notes_close_window,
            notes::notes_task_links, notes::notes_task_link_set, notes::notes_task_link_remove,
            ai_match_engine::ai_get_stats,
            ai_match_engine::ai_test_connection,
            ai_match_engine::ai_get_logs,
            ai_match_engine::ai_write_log,
            // Invoice Recon AI adapters
            ai_match_engine::ai_match_invoice,
            ai_match_engine::ai_match_tax,
            // Knowledge Graph commands
            business_knowledge::business_index,business_knowledge::business_change,
            business_knowledge::business_import,business_knowledge::business_export,
            business_knowledge::lookup_business,business_knowledge::take_business_search,
            batch_print::print_ai_match,batch_print::print_checks,batch_print::print_pdf_hints,
            knowledge_graph::kg_status,
            knowledge_graph::kg_sync,
            knowledge_graph::kg_import_files,
            knowledge_graph::kg_extract_text,
            knowledge_graph::kg_add_extracted,
            knowledge_graph::kg_search,
            knowledge_graph::kg_get_graph,
        ])
        .setup(move |app| {
            let notes_app = app.handle().clone();
            let print_on_start = !initial_print_files.is_empty();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                notes::restore_detached(&notes_app).await;
                if print_on_start {
                    if let Err(error) = open_batch_print_window(&notes_app).await {
                        log::error!("打开批量打印窗口失败：{error}");
                    }
                }
            });
            // V6.1：应用重启后清理"库中 RUNNING 但无活引擎"的僵尸会话，
            // 标记为可从检查点恢复的失败，避免既不能开始也不能恢复。
            let stale = decision_council::engine::recover_stale_sessions();
            if stale > 0 {
                log::info!("决策委员会：清理 {stale} 个中断会话（可从检查点继续）");
            }
            #[cfg(windows)]
            batch_print::repair_shell_target();
            // ─── 主窗口焦点追踪 + 径向菜单窗口 ────────
            {
                if let Some(main_win) = app.get_webview_window("main") {
                    focus_guard::init_foreground_tracker(&main_win);
                }
                let edge_state = app
                    .state::<Arc<Mutex<edge_auto_hide::EdgeAutoHideState>>>()
                    .inner()
                    .clone();
                edge_auto_hide::start(app.handle().clone(), edge_state);
                // Install global mouse hook for Ctrl+Alt+RightClick radial menu
                mouse_hook::install_mouse_hook(app.handle());

                use tauri::WebviewWindowBuilder;
                use tauri::WebviewUrl;
                let radial = WebviewWindowBuilder::new(
                    app,
                    "radial-menu",
                    WebviewUrl::App("radial-menu.html".into()),
                )
                .title("径向菜单")
                .inner_size(300.0, 420.0)
                .decorations(false)
                .transparent(true)
                .always_on_top(true)
                .visible(false)
                .shadow(true)
                .skip_taskbar(true)
                .resizable(false)
                .build()?;
                #[cfg(target_os = "windows")]
                {
                    register_radial_hwnd(&radial);
                    let _ = radial.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
                }
                focus_guard::hide_radial_menu_window(app.handle());

                let clipboard_popup = WebviewWindowBuilder::new(
                    app,
                    "clipboard-popup",
                    WebviewUrl::App("clipboard-popup.html".into()),
                )
                .title("剪切板")
                .inner_size(CLIPBOARD_POPUP_WIDTH as f64, CLIPBOARD_POPUP_HEIGHT as f64)
                .position(-32000.0, -32000.0)
                .decorations(false)
                .transparent(true)
                .always_on_top(true)
                .visible(false)
                .shadow(false)
                .skip_taskbar(true)
                .resizable(false)
                .build()?;
                #[cfg(target_os = "windows")]
                {
                    register_clipboard_popup_hwnd(&clipboard_popup);
                    let _ = clipboard_popup.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
                }
                focus_guard::hide_clipboard_popup_window(app.handle());
                let hide_clipboard_handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    focus_guard::hide_clipboard_popup_window(&hide_clipboard_handle);
                });
            }

            // ─── 系统托盘 ────────────────────────────
            let h_tray = app.handle().clone();
            let tray_slide_state: Arc<Mutex<SlideState>> = app.state::<Arc<Mutex<SlideState>>>().inner().clone();
            let tray_menu_slide_state = tray_slide_state.clone();
            let tray_icon_slide_state = tray_slide_state.clone();
            let show_item = MenuItemBuilder::with_id("show", "显示主界面").build(app)?;
            let news_item = MenuItemBuilder::with_id("ai-news", "AI 资讯").build(app)?;
            let quit_item = MenuItemBuilder::with_id("quit", "彻底退出程序").build(app)?;
            let tray_menu = MenuBuilder::new(app).items(&[&show_item, &news_item, &quit_item]).build()?;

            let tray = TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("小秘书")
                .menu(&tray_menu)
                .on_menu_event(move |_app, event| {
                    match event.id.as_ref() {
                        "show" => {
                            let app_handle = h_tray.clone();
                            let state = tray_menu_slide_state.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = show_main_window_impl(app_handle, state).await;
                            });
                        }
                        "ai-news" => {
                            let app_handle = h_tray.clone();
                            tauri::async_runtime::spawn(async move {
                                if let Err(error) = open_ai_news(app_handle).await {
                                    log::warn!("打开 AI 资讯失败：{error}");
                                }
                            });
                        }
                        "quit" => { std::process::exit(0); }
                        _ => {}
                    }
                })
                .on_tray_icon_event(move |tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        let app_handle = tray.app_handle().clone();
                        let state = tray_icon_slide_state.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = toggle_main_window_impl(app_handle, state).await;
                        });
                    }
                })
                .build(app)?;
            app.manage(tray);

            // ─── TCP 唤醒信号监听 ───────────────────
            let h_tcp = app.handle().clone();
            let tcp_slide: Arc<Mutex<SlideState>> = app.state::<Arc<Mutex<SlideState>>>().inner().clone();
            thread::spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let app_handle = h_tcp.clone();
                    let state = tcp_slide.clone();
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut payload = String::new();
                    if (&mut stream).take(4097).read_to_string(&mut payload).is_err() || payload.len() > 4096 {
                        continue;
                    }
                    match serde_json::from_str::<InstanceRequest>(&payload) {
                        Ok(InstanceRequest::BatchPrint { batch_print_manifest }) => {
                            let files = read_batch_print_manifest(&batch_print_manifest);
                            if !files.is_empty() {
                                app_handle.state::<Mutex<Vec<String>>>().lock().unwrap().extend(files);
                                tauri::async_runtime::spawn(async move {
                                    if let Err(error) = open_batch_print_window(&app_handle).await {
                                        log::error!("打开批量打印窗口失败：{error}");
                                    }
                                });
                            }
                        }
                        Ok(InstanceRequest::MainWindow { show: true, acknowledge }) => {
                            tauri::async_runtime::spawn(async move {
                                if show_main_window_impl(app_handle, state).await.is_ok() && acknowledge {
                                    let _ = stream.set_write_timeout(Some(Duration::from_millis(100)));
                                    let _ = stream.write_all(b"XMS_WINDOW_SHOWN\n");
                                }
                            });
                        }
                        _ => {}
                    }
                }
            });

            // ─── 全局快捷键：QQ 风格侧滑 toggle ──
            let hk_app = app.handle().clone();

            let preferred = load_shortcut_config();
            let shortcut_config: ShortcutMap = Arc::new(Mutex::new(ShortcutBindings {
                preferred,
                active: HashMap::from([("toggle".into(), "Alt+C".into())]),
            }));
            app.manage(shortcut_config.clone());

            #[cfg(desktop)]
            {
                use tauri_plugin_global_shortcut::GlobalShortcutExt;
                use tauri_plugin_global_shortcut::ShortcutState;

                let config = shortcut_config.clone();
                let hk_app2 = hk_app.clone();
                app.handle().plugin(
                    tauri_plugin_global_shortcut::Builder::new()
                        .with_handler(move |_app, shortcut, event| {
                            let cfg = config.lock().unwrap();
                            let matches_action = |action: &str| cfg.active.get(action)
                                .is_some_and(|configured| shortcut_matches(configured, shortcut));

                            if matches_action("display_off") {
                                #[cfg(windows)]
                                if event.state == ShortcutState::Released {
                                    thread::spawn(turn_off_displays);
                                }
                                return;
                            }
                            if event.state != ShortcutState::Pressed { return; }

                            if matches_action("business_lookup") {
                                business_knowledge::shortcut(hk_app2.clone());
                            } else if matches_action("stock_privacy") {
                                let app = hk_app2.clone();
                                tauri::async_runtime::spawn(async move {
                                    if let Err(error) = stock_research::toggle_stock_window(&app).await {
                                        log::warn!("股票研判隐私快捷键失败：{error}");
                                    }
                                });
                            } else if matches_action("ai_reply") {
                                let app_handle = hk_app2.clone();
                                tauri::async_runtime::spawn(async move {
                                    let text = arboard::Clipboard::new()
                                        .and_then(|mut clipboard| clipboard.get_text())
                                        .unwrap_or_default();
                                    let _ = open_ai_reply_window_impl(app_handle, text, "clipboard".into(), None, None, None, None).await;
                                });
                            } else if shortcut_matches("Ctrl+Alt+H", shortcut) {
                                // 便签隐私隐藏：按一次隐藏全部便签，再按恢复
                                let app_handle = hk_app2.clone();
                                tauri::async_runtime::spawn(async move {
                                    if let Err(error) = notes::notes_privacy_toggle_all(app_handle).await {
                                        log::warn!("便签隐私隐藏切换失败：{error}");
                                    }
                                });
                            } else if matches_action("screenshot") {
                                #[cfg(windows)]
                                { launch_screenshot_from_hotkey(); }
                            } else if matches_action("clipboard") {
                                let app_clone = hk_app2.clone();
                                tauri::async_runtime::spawn(async move {
                                    let _ = open_clipboard_popup(app_clone).await;
                                });
                            }
                        })
                        .build(),
                )?;

                let warm_app=app.handle().clone();
                thread::spawn(move||{
                    thread::sleep(std::time::Duration::from_millis(1200));
                    if let Err(e)=light_screenshot::warm(&warm_app){ log::warn!("截图预热失败 {e}") }
                    shot_line::warm(&warm_app);
                });
                if !mouse_hook::install_toggle_hotkey(app.handle()) {
                    log::warn!("Failed to register native Alt+C hotkey; using keyboard hook fallback");
                }
                // 便签隐私隐藏的固定快捷键；被占用时只记录状态并在便签设置里提示，不覆盖用户绑定
                let privacy_app = app.handle().clone();
                match app.global_shortcut().register("Ctrl+Alt+H") {
                    Ok(()) => notes::set_privacy_shortcut_status(&privacy_app, true, None),
                    Err(error) => {
                        log::warn!("便签隐私快捷键 Ctrl+Alt+H 注册失败：{error}");
                        notes::set_privacy_shortcut_status(&privacy_app, false, Some(error.to_string()));
                    }
                }
                let configured = shortcut_config.lock().unwrap().preferred.clone();
                for action in ["clipboard", "screenshot", "ai_reply", "display_off", "stock_privacy", "business_lookup"] {
                    let Some(preferred) = configured.get(action) else { continue };
                    if preferred.trim().is_empty() {
                        shortcut_config.lock().unwrap().active.insert(action.into(), String::new());
                        continue;
                    }
                    let candidates = if action == "screenshot" {
                        screenshot_shortcut_candidates(preferred)
                    } else if action == "ai_reply" && !preferred.trim().is_empty() && preferred != "Alt+Z" {
                        vec![preferred.clone(), "Alt+Z".into()]
                    } else {
                        vec![preferred.clone()]
                    };
                    for shortcut in candidates {
                        if is_main_shortcut(&shortcut) {
                            log::warn!("跳过与主界面快捷键冲突的配置：{action} {shortcut}");
                            continue;
                        }
                        match app.global_shortcut().register(shortcut.as_str()) {
                            Ok(()) => {
                                shortcut_config.lock().unwrap().active.insert(action.into(), shortcut.clone());
                                if shortcut != *preferred {
                                    log::warn!("Shortcut {} is occupied; using {}", preferred, shortcut);
                                }
                                break;
                            }
                            Err(e) => log::warn!("Failed to register shortcut {} ({}): {}", action, shortcut, e),
                        }
                    }
                }
            }

            // ─── 事件驱动剪贴板监听（快速唤醒） ──
            let clip_flag = Arc::new(AtomicBool::new(false));
            #[cfg(windows)]
            clipboard_win::start_clipboard_listener(clip_flag.clone());

            // ─── 剪贴板监控（Phase1: CF_HDROP文件 → Phase2: arboard文本/图片） ──
            let handle = app.handle().clone();

            thread::spawn(move || {
                let mut last_clipboard_key = String::new();
                // An existing OS clipboard value is not a new copy on startup.
                let mut last_sequence = clipboard_win::clipboard_sequence_number();
                thread::sleep(Duration::from_millis(500));
                loop {
                    // Windows 变化通知立即处理；通知失效时仍每 2 秒轮询一次。
                    if !clip_flag.swap(false, Ordering::SeqCst) {
                        for _ in 0..20 {
                            thread::sleep(Duration::from_millis(100));
                            if clip_flag.swap(false, Ordering::SeqCst) { break; }
                        }
                    }

                    let sequence = clipboard_win::clipboard_sequence_number();
                    if sequence != 0 && sequence == last_sequence { continue; }
                    if focus_guard::PASTING.load(Ordering::SeqCst)
                        || sequence != 0 && sequence == focus_guard::LAST_INTERNAL_CLIPBOARD_SEQUENCE.load(Ordering::SeqCst)
                    {
                        last_sequence = sequence;
                        continue;
                    }

                    // ── Phase 1: Windows 原生文件复制（CF_HDROP） ──
                    #[cfg(windows)]
                    {
                        if let Some(files) = clipboard_win::get_clipboard_files() {
                            if sequence != 0 && clipboard_win::clipboard_sequence_number() != sequence { continue; }
                            let fp = files.iter()
                                .map(|f| f.path.clone())
                                .collect::<Vec<_>>()
                                .join("|");
                            let key = format!("files:{fp}");
                            if last_clipboard_key != key && !fp.is_empty() {
                                if record_clipboard_change(&handle, ClipboardPayload {
                                    r#type: "files".into(),
                                    content: files.iter()
                                        .map(|f| f.name.clone())
                                        .collect::<Vec<_>>()
                                        .join(", "),
                                    files: Some(files),
                                }) {
                                    last_clipboard_key = key;
                                    last_sequence = sequence;
                                }
                            } else { last_sequence = sequence; }
                            continue;
                        }
                    }

                    // ── Phase 2: arboard 文本/图片 ────
                    let mut clipboard = match arboard::Clipboard::new() {
                        Ok(c) => c,
                        Err(_) => continue,
                    };

                    if let Ok(text) = clipboard.get_text() {
                        // 安全网：清洗富文本残留
                        let cleaned = text
                            .replace('\r', "")
                            .chars()
                            .filter(|&c| c != '\u{200B}' && c != '\u{FEFF}')
                            .collect::<String>()
                            .trim()
                            .to_string();

                        if !cleaned.is_empty() {
                            if sequence != 0 && clipboard_win::clipboard_sequence_number() != sequence { continue; }
                            let key = format!("text:{cleaned}");
                            if last_clipboard_key != key {
                                shot_line::clipboard_text(&handle, &cleaned, sequence);
                                if record_clipboard_change(&handle, ClipboardPayload {
                                    r#type: "text".into(),
                                    content: cleaned,
                                    files: None,
                                }) {
                                    last_clipboard_key = key;
                                    last_sequence = sequence;
                                }
                            } else { last_sequence = sequence; }
                            continue;
                        }
                    }

                    if let Ok(image_data) = clipboard.get_image() {
                        if sequence != 0 && clipboard_win::clipboard_sequence_number() != sequence { continue; }
                        let key = clipboard_image::fingerprint(&image_data);
                        if last_clipboard_key != key {
                            shot_line::clipboard_image(&handle, &image_data, sequence);
                            if clipboard_image::record(&handle, &image_data) {
                                last_clipboard_key = key;
                                last_sequence = sequence;
                            }
                        } else { last_sequence = sequence; }
                        continue;
                    }

                }
            });

            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "stock-research" && matches!(event, tauri::WindowEvent::Destroyed) {
                stock_research::cancel();
            }
            if window.label() == "main" {
                let edge_state = window
                    .app_handle()
                    .state::<Arc<Mutex<edge_auto_hide::EdgeAutoHideState>>>()
                    .inner()
                    .clone();
                edge_auto_hide::handle_window_event(window, event, &edge_state);
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    let edge_state = window
                        .app_handle()
                        .state::<Arc<Mutex<edge_auto_hide::EdgeAutoHideState>>>()
                        .inner()
                        .clone();
                    edge_auto_hide::suspend(&edge_state);
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .build(context)
        .expect("error while building tauri application")
        .run(|_, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                stock_research::cancel();
            }
        });
}

#[cfg(all(test, feature = "custom-protocol"))]
mod portable_asset_tests {
    #[test]
    fn release_context_embeds_frontend_instead_of_dev_server() {
        let context: tauri::Context<tauri::Wry> = tauri::generate_context!();
        assert!(!tauri::is_dev(), "发布版不能连接开发服务器");
        assert!(context.assets().iter().any(|(key, _)| key.as_ref() == "/index.html"), "缺少主页面");
        assert!(context.assets().iter().any(|(key, _)| key.as_ref() == "/image-viewer.html"), "缺少原图查看器");
        assert!(context.assets().iter().any(|(key, _)| key.as_ref().starts_with("/assets/") && key.as_ref().ends_with(".js")), "缺少前端脚本");
    }
}

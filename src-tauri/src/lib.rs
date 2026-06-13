use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;
use std::process::Command;
use std::net::TcpListener;
use std::io::Write;
use tauri::{Emitter, Manager, PhysicalPosition};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{TrayIconBuilder, MouseButton, MouseButtonState, TrayIconEvent};
use serde::Serialize;
use base64::Engine;

mod clipboard_win;
mod reconciliation;
mod invoice_db;
mod focus_guard;
mod mouse_hook;
mod ai_db;
mod deepseek_client;
mod ai_match_engine;
use reconciliation::run_recon;
use focus_guard::{register_clipboard_popup_hwnd, register_radial_hwnd, show_clipboard_popup_window};

type ShortcutMap = Arc<Mutex<HashMap<String, String>>>;

const SINGLE_INSTANCE_PORT: u16 = 19876;
const CLIPBOARD_POPUP_WIDTH: i32 = 320;
const CLIPBOARD_POPUP_HEIGHT: i32 = 420;
const POPUP_CURSOR_MARGIN: i32 = 8;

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
struct SlideState {
    visible: bool,
    saved_x: i32,
    saved_y: i32,
}

// QQ 风格窗口侧滑动效（easeOutCubic 逐帧动画）
async fn animate_slide_x(w: &tauri::WebviewWindow, target_x: i32, target_y: i32, duration_ms: u64) {
    let Ok(pos) = w.outer_position() else { return };
    let start_x = pos.x;
    let start_y = pos.y;
    let start = std::time::Instant::now();
    loop {
        let elapsed = start.elapsed().as_millis() as u64;
        if elapsed >= duration_ms { break }
        let t = elapsed as f64 / duration_ms as f64;
        let eased = 1.0 - (1.0 - t).powi(3);
        let cx = start_x + ((target_x - start_x) as f64 * eased) as i32;
        let cy = if target_y != start_y { start_y + ((target_y - start_y) as f64 * eased) as i32 } else { target_y };
        let _ = w.set_position(PhysicalPosition::new(cx, cy));
        tokio::time::sleep(Duration::from_millis(8)).await;
    }
    let _ = w.set_position(PhysicalPosition::new(target_x, target_y));
}

fn get_screen_width(w: &tauri::WebviewWindow) -> i32 {
    w.available_monitors().ok()
        .and_then(|m| m.into_iter().next())
        .map(|m| m.size().width as i32)
        .unwrap_or(1920)
}

async fn slide_window_in(w: &tauri::WebviewWindow, state: &Arc<Mutex<SlideState>>) {
    let target = {
        let mut s = state.lock().unwrap();
        if s.visible { return }
        let tx = s.saved_x.max(100);
        let ty = s.saved_y.max(0);
        if tx >= get_screen_width(w) - 50 { s.saved_x = get_screen_width(w) - 420; }
        w.show().ok(); w.unminimize().ok(); w.set_focus().ok();
        (s.saved_x, ty)
    };
    animate_slide_x(w, target.0, target.1, 220).await;
    state.lock().unwrap().visible = true;
}

async fn slide_window_out(w: &tauri::WebviewWindow, state: &Arc<Mutex<SlideState>>) {
    let edge_x = {
        let mut s = state.lock().unwrap();
        if !s.visible { return }
        let Ok(pos) = w.outer_position() else { return };
        s.saved_x = pos.x; s.saved_y = pos.y;
        let screen_w = get_screen_width(w);
        screen_w - 4
    };
    animate_slide_x(w, edge_x, w.outer_position().unwrap_or_default().y, 180).await;
    state.lock().unwrap().visible = false;
}

async fn slide_window_toggle(w: &tauri::WebviewWindow, state: &Arc<Mutex<SlideState>>) {
    if state.lock().unwrap().visible { slide_window_out(w, state).await }
    else { slide_window_in(w, state).await }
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
fn wake_existing_instance() -> bool {
    if let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", SINGLE_INSTANCE_PORT)) {
        let _ = stream.write(b"show");
        true
    } else {
        false
    }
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
        .title("发票对账").inner_size(1200.0, 800.0).min_inner_size(900.0, 600.0).center()
        .build().map_err(|e| format!("{}", e))?;
    Ok(())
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
    let conn = open_efficiency_db(&app)?;
    let mut stmt = conn.prepare("SELECT id, title, content, category, created_at FROM snippets ORDER BY created_at DESC")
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
) -> Result<(), String> {
    #[cfg(desktop)]
    {
        use tauri_plugin_global_shortcut::GlobalShortcutExt;
        let mut config = state.lock().unwrap();
        if let Some(old) = config.get(&action) {
            let _ = app.global_shortcut().unregister(old.as_str());
        }
        app.global_shortcut().register(new_shortcut.as_str()).map_err(|e| format!("快捷键注册失败: {} (可能被其他应用占用)", e))?;
        config.insert(action, new_shortcut);
    }
    #[cfg(not(desktop))]
    { let _ = (app, state, action, new_shortcut); }
    Ok(())
}

#[tauri::command]
fn get_shortcut_config(state: tauri::State<'_, ShortcutMap>) -> Result<HashMap<String, String>, String> {
    Ok(state.lock().unwrap().clone())
}

// ─── 原生截图 ───────────────────────────────────────

#[tauri::command]
fn trigger_screenshot() -> Result<(), String> {
    #[cfg(windows)]
    clipboard_win::trigger_native_screenshot();
    #[cfg(not(windows))]
    { let _ = (); }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let listener = match try_become_primary() {
        Some(l) => l,
        None => {
            wake_existing_instance();
            std::process::exit(0);
        }
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_sql::Builder::default().build())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .manage(Arc::new(Mutex::new(SlideState::default())))
        .invoke_handler(tauri::generate_handler![
            schedule_shutdown, cancel_shutdown,
            set_window_opacity, open_bank_recon, open_invoice_recon,
            paste_snippet, trigger_screenshot, quit_app,
            run_recon, save_snapshot, load_snapshots, load_snapshot_data, delete_snapshot,
            update_global_shortcut, get_shortcut_config, open_clipboard_popup, hide_clipboard_popup, hide_radial_menu,
            focus_guard::paste_text, focus_guard::paste_existing_clipboard,
            get_clipboard_records, get_all_snippets,
            // Invoice Recon commands
            invoice_db::init_invoice_db,
            invoice_db::import_invoices,
            invoice_db::import_bank_transactions,
            invoice_db::get_all_invoices,
            invoice_db::get_all_bank_transactions,
            invoice_db::clear_all_data,
            invoice_db::delete_invoice,
            invoice_db::run_invoice_recon,
            invoice_db::get_match_results,
            invoice_db::get_invoice_stats,
            invoice_db::get_ar_aging,
            invoice_db::get_invoice_stats_by_counterparty,
            invoice_db::get_recon_summary,
            invoice_db::parse_invoice_file,
            invoice_db::parse_bank_file,
            // AI Match Engine commands
            ai_match_engine::ai_further_match,
            ai_match_engine::ai_confirm_match,
            ai_match_engine::ai_reject_match,
            ai_match_engine::ai_load_config,
            ai_match_engine::ai_save_config,
            ai_match_engine::ai_get_stats,
            ai_match_engine::ai_test_connection,
            ai_match_engine::ai_get_logs,
            ai_match_engine::ai_write_log,
        ])
        .setup(|app| {
            // ─── 主窗口焦点追踪 + 径向菜单窗口 ────────
            {
                if let Some(main_win) = app.get_webview_window("main") {
                    focus_guard::init_foreground_tracker(&main_win);
                }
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
            let show_item = MenuItemBuilder::with_id("show", "显示主界面").build(app)?;
            let quit_item = MenuItemBuilder::with_id("quit", "彻底退出程序").build(app)?;
            let tray_menu = MenuBuilder::new(app).items(&[&show_item, &quit_item]).build()?;

            let _tray = TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("小秘书")
                .menu(&tray_menu)
                .on_menu_event(move |_app, event| {
                    match event.id.as_ref() {
                        "show" => {
                            if let Some(w) = h_tray.get_webview_window("main") {
                                let _ = w.show(); let _ = w.unminimize(); let _ = w.set_focus();
                            }
                        }
                        "quit" => { std::process::exit(0); }
                        _ => {}
                    }
                })
                .on_tray_icon_event(move |tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        if let Some(w) = tray.app_handle().get_webview_window("main") {
                            if w.is_visible().unwrap_or(false) {
                                let _ = w.hide();
                            } else {
                                // 定位到屏幕右上角，确保完整显示（留16px边距）
                                if let Ok(monitors) = tray.app_handle().primary_monitor() {
                                    if let Some(m) = monitors {
                                        let mp = m.position();
                                        let ms = m.size();
                                        // 动态获取真实窗口尺寸（fallback 380x650）
                                        let (win_w, win_h) = match w.outer_size() {
                                            Ok(s) => (s.width as i32, s.height as i32),
                                            Err(_) => (380, 650),
                                        };
                                        let margin = 16;
                                        let x = (mp.x + ms.width as i32 - win_w - margin).max(mp.x);
                                        let y = (mp.y + margin).max(mp.y);
                                        let _ = w.set_position(PhysicalPosition::new(x, y));
                                    }
                                }
                                let _ = w.show();
                                let _ = w.unminimize();
                                let _ = w.set_focus();
                            }
                        }
                    }
                })
                .build(app)?;

            // ─── TCP 唤醒信号监听 ───────────────────
            let h_tcp = app.handle().clone();
            let tcp_slide: Arc<Mutex<SlideState>> = app.state::<Arc<Mutex<SlideState>>>().inner().clone();
            thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    if let Some(w) = h_tcp.get_webview_window("main") {
                        let state = tcp_slide.clone();
                        tauri::async_runtime::spawn(async move { slide_window_in(&w, &state).await });
                    }
                    drop(stream);
                }
            });

            // ─── 全局快捷键：QQ 风格侧滑 toggle ──
            let hk_app = app.handle().clone();
            let hk_slide_state: Arc<Mutex<SlideState>> = app.state::<Arc<Mutex<SlideState>>>().inner().clone();

            let shortcut_config: ShortcutMap = Arc::new(Mutex::new(HashMap::from([
                ("toggle".into(), "Alt+C".into()),
                ("screenshot".into(), "Ctrl+Shift+X".into()),
                ("clipboard".into(), "Ctrl+Shift+V".into()),
            ])));
            app.manage(shortcut_config.clone());

            #[cfg(desktop)]
            {
                use tauri_plugin_global_shortcut::ShortcutState;

                let config = shortcut_config.clone();
                let cfg = config.lock().unwrap();
                let toggle_key = cfg["toggle"].clone();
                let screenshot_key = cfg["screenshot"].clone();
                let clipboard_key = cfg["clipboard"].clone();
                drop(cfg);

                let hk_app2 = hk_app.clone();
                let hk_slide = hk_slide_state.clone();
                app.handle().plugin(
                    tauri_plugin_global_shortcut::Builder::new()
                        .with_shortcuts([toggle_key.as_str(), screenshot_key.as_str(), clipboard_key.as_str()])?
                        .with_handler(move |_app, shortcut, event| {
                            if event.state != ShortcutState::Pressed { return; }
                            let pressed = shortcut.to_string();
                            let cfg = config.lock().unwrap();
                            let normalize_shortcut = |s: &str| {
                                s.replace("Control", "Ctrl")
                                    .replace(' ', "")
                                    .to_ascii_lowercase()
                            };
                            let pressed = normalize_shortcut(&pressed);
                            let toggle_shortcut = normalize_shortcut(&cfg["toggle"]);
                            let screenshot_shortcut = normalize_shortcut(&cfg["screenshot"]);
                            let clipboard_shortcut = normalize_shortcut(&cfg["clipboard"]);

                            if pressed == toggle_shortcut {
                                if let Some(w) = hk_app2.get_webview_window("main") {
                                    let state = hk_slide.clone();
                                    tauri::async_runtime::spawn(async move { slide_window_toggle(&w, &state).await });
                                }
                            } else if pressed == screenshot_shortcut {
                                #[cfg(windows)]
                                clipboard_win::trigger_native_screenshot();
                            } else if pressed == clipboard_shortcut {
                                let app_clone = hk_app2.clone();
                                tauri::async_runtime::spawn(async move {
                                    let _ = open_clipboard_popup(app_clone).await;
                                });
                            }
                        })
                        .build(),
                )?;
            }

            // ─── 事件驱动剪贴板监听（快速唤醒） ──
            let clip_flag = Arc::new(AtomicBool::new(false));
            #[cfg(windows)]
            clipboard_win::start_clipboard_listener(clip_flag.clone());

            // ─── 剪贴板监控（Phase1: CF_HDROP文件 → Phase2: arboard文本/图片） ──
            let handle = app.handle().clone();
            let last_text = Arc::new(Mutex::new(String::new()));
            let last_img_fp = Arc::new(Mutex::new(String::new()));
            let last_file_fp = Arc::new(Mutex::new(String::new()));

            thread::spawn(move || {
                let mut idle_count = 0u32;
                thread::sleep(Duration::from_millis(500));
                loop {
                    // 事件驱动等待：收到剪贴板变化信号时立即唤醒，否则每 2s 轮询
                    let woke = loop {
                        if clip_flag.swap(false, Ordering::SeqCst) { break true; }
                        thread::sleep(Duration::from_millis(200));
                        if clip_flag.swap(false, Ordering::SeqCst) { break true; }
                        break false; // 超过200ms无事件则轮询
                    };
                    if !woke {
                        thread::sleep(Duration::from_millis(if idle_count > 30 { 5000 } else { 2000 }));
                    }

                    if focus_guard::PASTING.load(Ordering::SeqCst) {
                        continue;
                    }

                    // ── Phase 1: Windows 原生文件复制（CF_HDROP） ──
                    #[cfg(windows)]
                    {
                        if let Some(files) = clipboard_win::get_clipboard_files() {
                            let fp = files.iter()
                                .map(|f| f.path.clone())
                                .collect::<Vec<_>>()
                                .join("|");
                            let mut last = last_file_fp.lock().unwrap();
                            if *last != fp && !fp.is_empty() {
                                *last = fp.clone();
                                let _ = handle.emit("clipboard-change", ClipboardPayload {
                                    r#type: "files".into(),
                                    content: files.iter()
                                        .map(|f| f.name.clone())
                                        .collect::<Vec<_>>()
                                        .join(", "),
                                    files: Some(files),
                                });
                                idle_count = 0;
                            }
                            continue;
                        }
                    }

                    // ── Phase 2: arboard 文本/图片 ────
                    let mut clipboard = match arboard::Clipboard::new() {
                        Ok(c) => c,
                        Err(_) => { idle_count += 1; continue; }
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
                            let mut last = last_text.lock().unwrap();
                            if *last != cleaned {
                                *last = cleaned.clone();
                                let _ = handle.emit("clipboard-change", ClipboardPayload {
                                    r#type: "text".into(),
                                    content: cleaned,
                                    files: None,
                                });
                                idle_count = 0;
                            }
                            continue;
                        }
                    }

                    if let Ok(image_data) = clipboard.get_image() {
                        let fp = format!("{}x{}-{:?}", image_data.width, image_data.height,
                            &image_data.bytes.iter().take(64).collect::<Vec<_>>());
                        let mut last = last_img_fp.lock().unwrap();
                        if *last != fp {
                            *last = fp.clone();
                            if image_data.bytes.len() > 10_000_000 {
                                let _ = handle.emit("clipboard-change", ClipboardPayload {
                                    r#type: "image".into(),
                                    content: format!("data:image/png;base64,(图片过大:{}MB)", image_data.bytes.len() / 1_000_000),
                                    files: None,
                                });
                            } else if let Some(data_url) = image_to_data_url(&image_data) {
                                let _ = handle.emit("clipboard-change", ClipboardPayload {
                                    r#type: "image".into(),
                                    content: data_url,
                                    files: None,
                                });
                            }
                            idle_count = 0;
                        }
                        continue;
                    }

                    idle_count += 1;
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
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

fn image_to_data_url(img: &arboard::ImageData) -> Option<String> {
    let w = img.width as u32;
    let h = img.height as u32;
    if w == 0 || h == 0 || img.bytes.len() < 4 { return None; }
    let rgba: Vec<u8> = img.bytes.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
    let img_buffer = image::RgbaImage::from_raw(w, h, rgba)?;
    let thumb = if w > 800 || h > 800 {
        let ratio = 800.0 / w.max(h) as f64;
        image::imageops::resize(&img_buffer, (w as f64 * ratio) as u32, (h as f64 * ratio) as u32, image::imageops::FilterType::Triangle)
    } else { img_buffer };
    let mut png_bytes = Vec::new();
    { let mut cursor = std::io::Cursor::new(&mut png_bytes); thumb.write_to(&mut cursor, image::ImageFormat::Png).ok()?; }
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    Some(format!("data:image/png;base64,{}", b64))
}

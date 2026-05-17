use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use std::process::Command;
use std::net::TcpListener;
use std::io::Write;
use tauri::{Emitter, Manager, PhysicalPosition};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{TrayIconBuilder, MouseButton, MouseButtonState, TrayIconEvent};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
use serde::Serialize;
use base64::Engine;

const SINGLE_INSTANCE_PORT: u16 = 19876;

#[derive(Clone, Default)]
struct EdgeHideState {
    hidden: bool,
    saved_x: i32,
    saved_y: i32,
    edge: String, // "top" | "left" | "right" | ""
    screen_y: i32,
    screen_x: i32,
    screen_w: i32,
    screen_h: i32,
}

#[tauri::command]
fn set_edge_hidden(state: tauri::State<'_, Arc<Mutex<EdgeHideState>>>, hidden: bool, x: i32, y: i32, edge: String, sx: i32, sy: i32, sw: i32, sh: i32) {
    let mut s = state.lock().unwrap();
    s.hidden = hidden;
    s.saved_x = x;
    s.saved_y = y;
    s.edge = edge;
    s.screen_x = sx;
    s.screen_y = sy;
    s.screen_w = sw;
    s.screen_h = sh;
}

#[derive(Serialize, Clone)]
struct ClipboardPayload {
    r#type: String,
    content: String,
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
    Ok(()) // non-Windows: no-op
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 单实例检查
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
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .manage(Arc::new(Mutex::new(EdgeHideState::default())))
        .invoke_handler(tauri::generate_handler![schedule_shutdown, cancel_shutdown, set_edge_hidden, set_window_opacity])
        .setup(|app| {
            // 全局光标轮询 → 唤醒贴边隐藏的窗口
            let h = app.handle().clone();
            let edge_state: tauri::State<'_, Arc<Mutex<EdgeHideState>>> = app.state();
            let es = edge_state.inner().clone();
            thread::spawn(move || {
                loop {
                    thread::sleep(Duration::from_millis(100));
                    let s = es.lock().unwrap();
                    if !s.hidden { drop(s); continue; }
                    let edge = s.edge.clone();
                    let saved_x = s.saved_x;
                    let saved_y = s.saved_y;
                    let screen_y = s.screen_y;
                    let screen_x = s.screen_x;
                    let screen_w = s.screen_w;
                    let screen_h = s.screen_h;
                    drop(s);

                    // 获取全局光标位置
                    let (mx, my) = {
                        #[cfg(windows)] {
                            let mut pt = std::mem::MaybeUninit::uninit();
                            let ret = unsafe { GetCursorPos(pt.as_mut_ptr()) };
                            if ret == 0 { continue; }
                            let pt = unsafe { pt.assume_init() };
                            (pt.x, pt.y)
                        }
                        #[cfg(not(windows))] {
                            continue;
                        }
                    };

                    // 判断光标是否触及隐藏窗口的呼吸线区域
                    let in_zone = match edge.as_str() {
                        "top" => my >= screen_y && my <= screen_y + 20 && mx >= screen_x && mx <= screen_w,
                        "left" => mx >= screen_x && mx <= screen_x + 20 && my >= screen_y && my <= screen_h,
                        "right" => mx >= screen_w - 20 && mx <= screen_w && my >= screen_y && my <= screen_h,
                        _ => false,
                    };

                    if in_zone {
                        if let Some(w) = h.get_webview_window("main") {
                            let _ = w.set_position(PhysicalPosition::new(saved_x, saved_y));
                        }
                        let mut s2 = es.lock().unwrap();
                        s2.hidden = false;
                        s2.edge = "".into();
                    }
                }
            });

            // 系统托盘
            // 系统托盘
            let h = app.handle().clone();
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
                            if let Some(w) = h.get_webview_window("main") {
                                let _ = w.show();
                                let _ = w.unminimize();
                                let _ = w.set_focus();
                            }
                        }
                        "quit" => { std::process::exit(0); }
                        _ => {}
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        let app = tray.app_handle();
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.unminimize();
                            let _ = w.set_focus();
                        }
                    }
                })
                .build(app)?;

            // 监听 TCP 唤醒信号
            let h2 = app.handle().clone();
            thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    if let Some(w) = h2.get_webview_window("main") {
                        let _ = w.show();
                        let _ = w.unminimize();
                        let _ = w.set_focus();
                    }
                    drop(stream);
                }
            });

            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }

            // 剪贴板监控
            let handle = app.handle().clone();
            let last_fp = Arc::new(Mutex::new(String::new()));

            thread::spawn(move || {
                thread::sleep(Duration::from_millis(500));
                loop {
                    thread::sleep(Duration::from_millis(800));
                    let mut clipboard = match arboard::Clipboard::new() {
                        Ok(c) => c,
                        Err(_) => continue,
                    };
                    if let Ok(text) = clipboard.get_text() {
                        let trimmed = text.trim().to_string();
                        if !trimmed.is_empty() {
                            let mut last = last_fp.lock().unwrap();
                            if *last != trimmed {
                                *last = trimmed.clone();
                                let _ = handle.emit("clipboard-change", ClipboardPayload { r#type: "text".into(), content: trimmed });
                            }
                            continue;
                        }
                    }
                    if let Ok(image_data) = clipboard.get_image() {
                        if let Some(data_url) = image_to_data_url(&image_data) {
                            let fp = format!("{}x{}-{:?}", image_data.width, image_data.height,
                                &image_data.bytes.iter().take(64).collect::<Vec<_>>());
                            let mut last = last_fp.lock().unwrap();
                            if *last != fp {
                                *last = fp;
                                let _ = handle.emit("clipboard-change", ClipboardPayload { r#type: "image".into(), content: data_url });
                            }
                        }
                    }
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // 关闭 → 隐藏到托盘
                api.prevent_close();
                let _ = window.hide();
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
    let mut png_bytes = Vec::new();
    { let mut cursor = std::io::Cursor::new(&mut png_bytes); img_buffer.write_to(&mut cursor, image::ImageFormat::Png).ok()?; }
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    Some(format!("data:image/png;base64,{}", b64))
}

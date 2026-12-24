//! Warm only the editor. A shortcut takes exactly one frame, never while idle.
use base64::Engine;
use std::{
    borrow::Cow,
    sync::{
        atomic::{AtomicU32, Ordering},
        Mutex,
    },
};
use tauri::{Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

const LABEL: &str = "screenshot";
static OPENING: Mutex<()> = Mutex::new(());
static FRAME: Mutex<Option<Frame>> = Mutex::new(None);
static NEXT: AtomicU32 = AtomicU32::new(1);
struct Frame {
    descriptor: [u32; 3],
    bgra: Option<Vec<u8>>,
    visible: bool,
}
fn editor(app: &tauri::AppHandle) -> Result<WebviewWindow, String> {
    if let Some(w) = app.get_webview_window(LABEL) {
        return Ok(w);
    }
    let w = tauri::WebviewWindowBuilder::new(
        app,
        LABEL,
        tauri::WebviewUrl::App("screenshot.html".into()),
    )
    .title("截图与标注")
    .inner_size(320., 180.)
    .transparent(true)
    .shadow(false)
    .background_color(tauri::window::Color(0, 0, 0, 0))
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .visible(false)
    .focused(false)
    .build()
    .map_err(|e| e.to_string())?;
    let owner = app.clone();
    w.on_window_event(move |ev| {
        if matches!(ev, tauri::WindowEvent::Destroyed) {
            release_frame(&owner);
        }
    });
    Ok(w)
}
pub fn warm(app: &tauri::AppHandle) -> Result<(), String> {
    let _guard = OPENING.lock().unwrap();
    editor(app).map(drop)
}

#[cfg(windows)]
fn capture_monitor(x: i32, y: i32, width: u32, height: u32) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Graphics::Gdi::*;
    let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = width as i32;
    info.bmiHeader.biHeight = -(height as i32); // top-down pixels
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    let mut bits = std::ptr::null_mut();
    let result = unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return Err("无法访问屏幕".into());
        }
        let memory = CreateCompatibleDC(screen);
        if memory.is_null() {
            ReleaseDC(std::ptr::null_mut(), screen);
            return Err("无法创建截图缓冲区".into());
        }
        let bitmap = CreateDIBSection(
            screen,
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        if bitmap.is_null() || bits.is_null() {
            DeleteDC(memory);
            ReleaseDC(std::ptr::null_mut(), screen);
            return Err("无法创建截图图像".into());
        }
        let original = SelectObject(memory, bitmap);
        let copied = BitBlt(
            memory,
            0,
            0,
            width as i32,
            height as i32,
            screen,
            x,
            y,
            SRCCOPY | CAPTUREBLT,
        );
        let pixels = if copied != 0 && GdiFlush() != 0 {
            std::slice::from_raw_parts(bits as *const u8, width as usize * height as usize * 4)
                .to_vec()
        } else {
            Vec::new()
        };
        SelectObject(memory, original);
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
        pixels
    };
    if result.is_empty() {
        return Err("屏幕截图失败".into());
    }
    Ok(result)
}

pub fn open(app: &tauri::AppHandle) -> Result<(), String> {
    let _guard = OPENING.lock().unwrap();
    let window = editor(app)?;
    if FRAME.lock().unwrap().is_some() {
        if window.is_visible().unwrap_or(false) {
            let _ = window.set_focus();
        }
        return Ok(());
    }
    let cursor = app.cursor_position().map_err(|e| e.to_string())?;
    let monitor = app
        .monitor_from_point(cursor.x, cursor.y)
        .map_err(|e| e.to_string())?
        .or_else(|| app.primary_monitor().ok().flatten())
        .ok_or("未找到显示器")?;
    let p = *monitor.position();
    let s = *monitor.size();
    if window.inner_position().ok() != Some(p) {
        window
            .set_position(PhysicalPosition::new(p.x, p.y))
            .map_err(|e| e.to_string())?;
    }
    if window.inner_size().ok() != Some(s) {
        window
            .set_size(PhysicalSize::new(s.width, s.height))
            .map_err(|e| e.to_string())?;
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    #[cfg(windows)]
    let bgra =
        super::shot_line::without_line(app, id, || capture_monitor(p.x, p.y, s.width, s.height))?;
    #[cfg(not(windows))]
    let bgra: Vec<u8> = return Err("当前系统不支持截图".into());
    *FRAME.lock().unwrap() = Some(Frame {
        descriptor: [id, s.width, s.height],
        bgra: Some(bgra),
        visible: false,
    });
    // The startup query covers the first invocation before JS has installed its listener.
    if let Err(e) = window.emit("screenshot-refresh", ()) {
        FRAME.lock().unwrap().take();
        super::shot_line::capture_done(app, id);
        return Err(e.to_string());
    }
    let owner = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(6)).await;
        let mut frame = FRAME.lock().unwrap();
        if frame
            .as_ref()
            .is_some_and(|f| f.descriptor[0] == id && !f.visible)
        {
            frame.take();
            drop(frame);
            super::shot_line::capture_done(&owner, id);
            log::warn!("截图窗口无响应，释放未显示的画面");
        }
    });
    Ok(())
}
#[tauri::command]
pub fn screenshot_ready(window: WebviewWindow) -> Option<[u32; 3]> {
    if window.label() != LABEL {
        return None;
    }
    FRAME.lock().unwrap().as_ref().map(|f| f.descriptor)
}
#[tauri::command]
pub fn screenshot_show(window: WebviewWindow, id: u32) -> Result<(), String> {
    if window.label() != LABEL {
        return Err("仅截图窗口可用".into());
    }
    {
        let mut guard = FRAME.lock().unwrap();
        let Some(f) = guard
            .as_mut()
            .filter(|f| f.descriptor[0] == id && !f.visible)
        else {
            return Ok(());
        };
        f.visible = true;
    }
    if let Err(e) = window.show().and_then(|_| window.set_focus()) {
        close(window.app_handle());
        return Err(e.to_string());
    }
    Ok(())
}
#[tauri::command]
pub async fn screenshot_get_capture(
    window: WebviewWindow,
    id: u32,
) -> Result<tauri::ipc::Response, String> {
    if window.label() != LABEL {
        return Err("仅截图窗口可用".into());
    }
    let pixels = FRAME
        .lock()
        .unwrap()
        .as_mut()
        .filter(|f| f.descriptor[0] == id)
        .and_then(|f| f.bgra.take())
        .ok_or("截图已失效")?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut rgba = pixels;
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        tauri::ipc::Response::new(rgba)
    })
    .await
    .map_err(|e| e.to_string())
}

pub(super) fn copy_png(png: &[u8]) -> Result<(), String> {
    let rgba = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(|e| format!("截图数据损坏：{e}"))?
        .into_rgba8();
    let (width, height) = rgba.dimensions();
    arboard::Clipboard::new()
        .and_then(|mut clipboard| {
            clipboard.set_image(arboard::ImageData {
                width: width as usize,
                height: height as usize,
                bytes: Cow::Owned(rgba.into_raw()),
            })
        })
        .map_err(|e| format!("复制截图失败：{e}"))?;
    super::shot_line::copied();
    Ok(())
}

#[tauri::command]
pub async fn screenshot_copy(
    app: tauri::AppHandle,
    png_base64: String,
    hang: Option<bool>,
) -> Result<(), String> {
    let png = base64::engine::general_purpose::STANDARD
        .decode(png_base64)
        .map_err(|e| e.to_string())?;
    copy_png(&png)?;
    if hang.unwrap_or(true) {
        if let Err(e) = super::shot_line::add_png(&app, png, false) {
            log::warn!("已复制截图，挂图失败：{e}");
        }
    }
    close(&app);
    Ok(())
}

fn release_frame(app: &tauri::AppHandle) {
    let frame = FRAME.lock().unwrap().take();
    if let Some(frame) = frame {
        super::shot_line::capture_done(app, frame.descriptor[0]);
    }
}
pub(super) fn close(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
        release_frame(app);
        let _ = window.emit("screenshot-refresh", ());
    } else {
        release_frame(app);
    }
}
#[tauri::command]
pub fn screenshot_cancel(app: tauri::AppHandle) {
    close(&app);
}

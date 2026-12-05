//! Small, self-contained screen capture backend. The editor is the screenshot webview.
use std::borrow::Cow;
use std::io::Cursor;
use std::sync::{Mutex, OnceLock};

use base64::Engine;
use tauri::{Manager, PhysicalPosition, PhysicalSize, Position, Size};

static CAPTURE: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static PLACEMENT: OnceLock<Mutex<Option<(i32, i32, u32, u32)>>> = OnceLock::new();

fn capture_slot() -> &'static Mutex<Option<String>> {
    CAPTURE.get_or_init(|| Mutex::new(None))
}

fn placement_slot() -> &'static Mutex<Option<(i32, i32, u32, u32)>> {
    PLACEMENT.get_or_init(|| Mutex::new(None))
}

#[cfg(windows)]
fn capture_monitor(x: i32, y: i32, width: u32, height: u32) -> Result<String, String> {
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
        if screen.is_null() { return Err("无法访问屏幕".into()); }
        let memory = CreateCompatibleDC(screen);
        if memory.is_null() {
            ReleaseDC(std::ptr::null_mut(), screen);
            return Err("无法创建截图缓冲区".into());
        }
        let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if bitmap.is_null() || bits.is_null() {
            DeleteDC(memory);
            ReleaseDC(std::ptr::null_mut(), screen);
            return Err("无法创建截图图像".into());
        }
        let original = SelectObject(memory, bitmap);
        let copied = BitBlt(memory, 0, 0, width as i32, height as i32, screen, x, y, SRCCOPY | CAPTUREBLT);
        let pixels = if copied != 0 {
            std::slice::from_raw_parts(bits as *const u8, width as usize * height as usize * 4).to_vec()
        } else { Vec::new() };
        SelectObject(memory, original);
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
        pixels
    };
    if result.is_empty() { return Err("屏幕截图失败".into()); }
    let mut rgba = result;
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2); // GDI BGRA -> RGBA
        pixel[3] = 255;
    }
    let image = image::RgbaImage::from_raw(width, height, rgba).ok_or("屏幕图像尺寸无效")?;
    let mut png = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| format!("截图编码失败：{e}"))?;
    Ok(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png.into_inner())))
}

pub fn open(app: &tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("screenshot") {
        if window.is_visible().unwrap_or(false) { let _ = window.set_focus(); }
        return Ok(());
    }
    let cursor = app.cursor_position().map_err(|e| e.to_string())?;
    let monitors = app.available_monitors().map_err(|e| e.to_string())?;
    let monitor = monitors.into_iter().find(|monitor| {
        let p = monitor.position();
        let s = monitor.size();
        cursor.x >= p.x as f64 && cursor.x < (p.x + s.width as i32) as f64 &&
        cursor.y >= p.y as f64 && cursor.y < (p.y + s.height as i32) as f64
    }).or_else(|| app.primary_monitor().ok().flatten()).ok_or("未找到显示器")?;
    let p = monitor.position();
    let s = monitor.size();
    #[cfg(windows)]
    let png = capture_monitor(p.x, p.y, s.width, s.height)?;
    #[cfg(not(windows))]
    let png = return Err("当前系统不支持截图".into());
    *capture_slot().lock().map_err(|e| e.to_string())? = Some(png);
    *placement_slot().lock().map_err(|e| e.to_string())? = Some((p.x, p.y, s.width, s.height));

    let scale = monitor.scale_factor();
    tauri::WebviewWindowBuilder::new(app, "screenshot", tauri::WebviewUrl::App("screenshot.html".into()))
        .title("截图")
        .inner_size(s.width as f64 / scale, s.height as f64 / scale)
        .position(-32000.0, -32000.0)
        .background_color(tauri::window::Color(32, 37, 41, 255))
        .decorations(false).always_on_top(true).skip_taskbar(true).resizable(false)
        .visible(false)
        .build().map_err(|e| format!("无法打开截图窗口：{e}"))?;
    Ok(())
}

#[tauri::command]
pub fn screenshot_ready(app: tauri::AppHandle) -> Result<(), String> {
    let window = app.get_webview_window("screenshot").ok_or("截图窗口已关闭")?;
    let (x, y, width, height) = placement_slot().lock().map_err(|e| e.to_string())?.ok_or("截图位置已失效")?;
    window.set_size(Size::Physical(PhysicalSize::new(width, height))).map_err(|e| e.to_string())?;
    window.set_position(Position::Physical(PhysicalPosition::new(x, y))).map_err(|e| e.to_string())?;
    window.show().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn screenshot_get_capture() -> Result<String, String> {
    capture_slot().lock().map_err(|e| e.to_string())?.clone().ok_or("截图已失效".into())
}

#[tauri::command]
pub fn screenshot_copy(app: tauri::AppHandle, png_base64: String) -> Result<(), String> {
    let png = base64::engine::general_purpose::STANDARD.decode(png_base64).map_err(|e| e.to_string())?;
    let rgba = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .map_err(|e| format!("截图数据损坏：{e}"))?.into_rgba8();
    let (width, height) = rgba.dimensions();
    arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_image(arboard::ImageData {
        width: width as usize, height: height as usize, bytes: Cow::Owned(rgba.into_raw()),
    })).map_err(|e| format!("复制截图失败：{e}"))?;
    close(&app);
    Ok(())
}

fn close(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("screenshot") { let _ = window.close(); }
    if let Ok(mut slot) = capture_slot().lock() { *slot = None; }
    if let Ok(mut slot) = placement_slot().lock() { *slot = None; }
}

#[tauri::command]
pub fn screenshot_cancel(app: tauri::AppHandle) { close(&app); }

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tauri::Emitter;
use serde::Serialize;
use base64::Engine;

#[derive(Serialize, Clone)]
struct ClipboardPayload {
    r#type: String,
    content: String,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_sql::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }

            let handle = app.handle().clone();
            let last_fingerprint = Arc::new(Mutex::new(String::new()));
            let last_fp = last_fingerprint.clone();

            thread::spawn(move || {
                thread::sleep(Duration::from_millis(500));

                loop {
                    thread::sleep(Duration::from_millis(800));

                    let mut clipboard = match arboard::Clipboard::new() {
                        Ok(c) => c,
                        Err(_) => continue,
                    };

                    // 先尝试读文本
                    if let Ok(text) = clipboard.get_text() {
                        let trimmed = text.trim().to_string();
                        if !trimmed.is_empty() {
                            let mut last = last_fp.lock().unwrap();
                            if *last != trimmed {
                                *last = trimmed.clone();
                                let _ = handle.emit("clipboard-change", ClipboardPayload {
                                    r#type: "text".into(),
                                    content: trimmed,
                                });
                            }
                            continue;
                        }
                    }

                    // 文本为空，尝试读图片
                    if let Ok(image_data) = clipboard.get_image() {
                        if let Some(data_url) = image_to_data_url(&image_data) {
                            // 用尺寸+前几十个字节做指纹去重
                            let fp = format!(
                                "{}x{}-{:?}",
                                image_data.width,
                                image_data.height,
                                &image_data.bytes.iter().take(64).collect::<Vec<_>>()
                            );
                            let mut last = last_fp.lock().unwrap();
                            if *last != fp {
                                *last = fp;
                                let _ = handle.emit("clipboard-change", ClipboardPayload {
                                    r#type: "image".into(),
                                    content: data_url,
                                });
                            }
                        }
                    }
                }
            });

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// 将 arboard 的 ImageData 转为 PNG base64 Data URL
fn image_to_data_url(img: &arboard::ImageData) -> Option<String> {
    let w = img.width as u32;
    let h = img.height as u32;

    // arboard 在 Windows 上返回 BGRA 字节，需转为 RGBA
    // 对于极小图片（如图标）直接跳过避免开销
    if w == 0 || h == 0 || img.bytes.len() < 4 {
        return None;
    }

    let rgba: Vec<u8> = img
        .bytes
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0], p[3]]) // BGRA → RGBA
        .collect();

    let img_buffer = image::RgbaImage::from_raw(w, h, rgba)?;

    let mut png_bytes = Vec::new();
    {
        let mut cursor = std::io::Cursor::new(&mut png_bytes);
        img_buffer
            .write_to(&mut cursor, image::ImageFormat::Png)
            .ok()?;
    }

    let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    Some(format!("data:image/png;base64,{}", b64))
}

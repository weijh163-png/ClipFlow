use base64::{engine::general_purpose::STANDARD, Engine};
use image::{codecs::png::PngEncoder, ImageEncoder};
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

const PNG: &str = "data:image/png;base64,";
pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS clipboard_previews(id TEXT PRIMARY KEY, preview TEXT NOT NULL) WITHOUT ROWID;
CREATE TRIGGER IF NOT EXISTS clipboard_preview_delete AFTER DELETE ON clipboard_items BEGIN
    DELETE FROM clipboard_previews WHERE id=OLD.id;
END;
CREATE TRIGGER IF NOT EXISTS clipboard_preview_update AFTER UPDATE OF content,type ON clipboard_items BEGIN
    DELETE FROM clipboard_previews WHERE id=OLD.id;
END;
CREATE TRIGGER IF NOT EXISTS clipboard_preview_insert AFTER INSERT ON clipboard_items BEGIN
    DELETE FROM clipboard_previews WHERE id=NEW.id;
END;";

pub fn fingerprint(img: &arboard::ImageData) -> String {
    format!(
        "image:{}x{}-{:x}",
        img.width,
        img.height,
        Sha256::digest(&img.bytes)
    )
}

fn encode(bytes: &[u8], width: u32, height: u32) -> Result<String, String> {
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(bytes, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    Ok(format!("{PNG}{}", STANDARD.encode(png)))
}

fn store(conn: &mut Connection, img: &arboard::ImageData, id: &str) -> Result<(), String> {
    let (w, h) = (img.width as u32, img.height as u32);
    if w == 0
        || h == 0
        || img
            .width
            .checked_mul(img.height)
            .and_then(|n| n.checked_mul(4))
            != Some(img.bytes.len())
    {
        return Err("图片尺寸无效".into());
    }
    // arboard supplies RGBA, including on Windows. Keep every pixel in the portable record.
    let original = encode(&img.bytes, w, h)?;
    let preview = if w.max(h) > 480 {
        let source = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(w, h, img.bytes.as_ref())
            .ok_or("无法读取图片")?;
        let (tw, th) = (
            (w as u64 * 480 / w.max(h) as u64).max(1) as u32,
            (h as u64 * 480 / w.max(h) as u64).max(1) as u32,
        );
        let thumb = image::imageops::thumbnail(&source, tw, th);
        Some(encode(&thumb, tw, th)?)
    } else {
        None
    };
    conn.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO clipboard_items(id,content,type,timestamp,pinned) VALUES(?1,?2,'image',?3,0)",
        params![id, original, chrono::Utc::now().timestamp_millis()],
    )
    .map_err(|e| e.to_string())?;
    if let Some(thumb) = preview {
        tx.execute(
            "INSERT INTO clipboard_previews VALUES(?1,?2)",
            params![id, thumb],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

pub fn record(app: &AppHandle, img: &arboard::ImageData) -> bool {
    if let Err(e) = super::open_efficiency_db(app)
        .and_then(|mut conn| store(&mut conn, img, &uuid::Uuid::new_v4().to_string()))
    {
        log::error!("保存剪贴板原图失败：{e}");
        return false;
    }
    let _ = app.emit("clipboard-change", serde_json::json!({"type":"image"}));
    let _ = app.emit("clipboard-recorded", ());
    true
}

fn lookup(conn: &Connection, id: &str) -> Result<String, String> {
    let data: String = conn
        .query_row(
            "SELECT content FROM clipboard_items WHERE type='image' AND id=?1",
            [id],
            |r| r.get(0),
        )
        .map_err(|_| "图片记录已移除或暂时无法读取")?;
    if !data.starts_with(PNG) || data.contains("(图片过大") {
        return Err("旧版未保存这张原图，请从来源重新复制".into());
    }
    Ok(data)
}

#[tauri::command]
pub async fn clipboard_copy_image(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let data = lookup(&super::open_efficiency_db(&app)?, &id)?;
        let png = STANDARD
            .decode(&data[PNG.len()..])
            .map_err(|_| "图片记录损坏")?;
        super::light_screenshot::copy_png(&png)?;
        super::focus_guard::LAST_INTERNAL_CLIPBOARD_SEQUENCE.store(
            super::clipboard_win::clipboard_sequence_number(),
            std::sync::atomic::Ordering::SeqCst,
        );
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| e.to_string())?
}

// A one-shot handoff keyed by the native window. No image bytes in URLs or temporary files.
static PENDING: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);

#[tauri::command]
pub async fn image_viewer_open(
    app: AppHandle,
    window: WebviewWindow,
    id: Option<String>,
    data: Option<String>,
) -> Result<(), String> {
    let src = if let Some(id) = id {
        let handle = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            lookup(&super::open_efficiency_db(&handle)?, &id)
        })
        .await
        .map_err(|e| e.to_string())??
    } else {
        data.filter(|s| s.starts_with(PNG) || s.starts_with("data:image/jpeg;base64,"))
            .ok_or("图片格式不受支持")?
    };
    let label = format!("image-viewer-{}", uuid::Uuid::new_v4());
    let mut builder = tauri::WebviewWindowBuilder::new(
        &app,
        &label,
        tauri::WebviewUrl::App("image-viewer.html".into()),
    )
    .title("原图查看")
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .visible(false)
    .background_color(tauri::window::Color(0, 0, 0, 0));
    if let Ok(Some(m)) = window.current_monitor() {
        let p = m.position().to_logical::<f64>(m.scale_factor());
        builder = builder.position(p.x + 16., p.y + 16.);
    }
    PENDING.lock().unwrap().insert(label.clone(), src);
    let viewer = builder.build().map_err(|e| {
        PENDING.lock().unwrap().remove(&label);
        e.to_string()
    })?;
    viewer.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            PENDING.lock().unwrap().remove(&label);
        }
    });
    viewer
        .set_fullscreen(true)
        .and_then(|_| viewer.show())
        .and_then(|_| viewer.set_focus())
        .map_err(|e| {
            let _ = viewer.destroy();
            e.to_string()
        })
}

#[tauri::command]
pub fn image_viewer_take(window: WebviewWindow) -> Result<String, String> {
    PENDING
        .lock()
        .unwrap()
        .remove(window.label())
        .ok_or("原图已释放，请重新打开".into())
}

pub fn close_viewers(app: &AppHandle) {
    for (label, window) in app.webview_windows() {
        if label.starts_with("image-viewer-") {
            let _ = window.destroy();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn high_dpi_rgba_round_trip_and_retention() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE clipboard_items(id TEXT PRIMARY KEY, content TEXT, type TEXT, timestamp INTEGER, pinned INTEGER);").unwrap();
        let mut pixels = [219, 73, 27, 255].repeat(2400 * 1350);
        let img = arboard::ImageData {
            width: 2400,
            height: 1350,
            bytes: std::borrow::Cow::Borrowed(&pixels),
        };
        let key = fingerprint(&img);
        drop(img);
        pixels[5_000_003] = 103;
        let img = arboard::ImageData {
            width: 2400,
            height: 1350,
            bytes: std::borrow::Cow::Borrowed(&pixels),
        };
        assert_ne!(key, fingerprint(&img));
        store(&mut db, &img, "a").unwrap();
        db.execute("UPDATE clipboard_items SET pinned=1", [])
            .unwrap();
        let decode = |src: &str| {
            image::load_from_memory(&STANDARD.decode(src.strip_prefix(PNG).unwrap()).unwrap())
                .unwrap()
                .into_rgba8()
        };
        let full = decode(&lookup(&db, "a").unwrap());
        assert_eq!(full.dimensions(), (2400, 1350));
        assert_eq!(full.as_raw(), &pixels);
        let preview: String = db
            .query_row("SELECT preview FROM clipboard_previews", [], |r| r.get(0))
            .unwrap();
        assert_eq!(decode(&preview).dimensions(), (480, 270));
        db.execute("DELETE FROM clipboard_items", []).unwrap();
        assert!(lookup(&db, "a").is_err());
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM clipboard_previews", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}

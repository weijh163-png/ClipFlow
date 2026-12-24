use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager};
use std::{collections::HashSet, sync::Mutex};

#[derive(Default)]
pub struct HoverState(Mutex<HashSet<String>>);

/// 隐私隐藏的全局状态：记录隐藏前的可见窗口，恢复时只还原这些。
#[derive(Default)]
pub struct PrivacyState {
    hidden: Mutex<Option<Vec<String>>>,
    shortcut: Mutex<(bool, Option<String>)>,
}

pub fn set_privacy_shortcut_status(app: &tauri::AppHandle, ok: bool, error: Option<String>) {
    *app.state::<PrivacyState>().shortcut.lock().unwrap() = (ok, error);
}

fn is_collapsed(app: &tauri::AppHandle, id: &str) -> bool {
    app.state::<HoverState>().0.lock().unwrap().contains(id)
}

fn tab_x(x: i32, width: u32, scale: f64) -> i32 {
    x.saturating_add(width as i32).saturating_sub((46.0 * scale).round() as i32)
}

#[derive(Clone, Serialize)]
pub struct Note {
    id: String,
    title: String,
    content: String,
    category: Option<String>,
    created_at: i64,
    updated_at: i64,
    pinned: bool,
    auto_hide: bool,
    opacity: f64,
    color: String,
    detached: bool,
    x: Option<i32>,
    y: Option<i32>,
    width: Option<u32>,
    height: Option<u32>,
    /// normal | desktop(贴在桌面) | hover(鼠标感应)
    display_mode: String,
    /// 鼠标感应离开后的不透明度百分比 1-30
    hover_inactive_pct: u32,
    /// 桌面纸片是否显示完整编辑工具栏
    full_editor: bool,
    /// 单张隐私隐藏
    privacy_local: bool,
}

#[derive(Deserialize)]
pub struct NoteUpdate {
    id: String,
    title: String,
    content: String,
    category: Option<String>,
    updated_at: i64,
}

/// 便签清单项与正式待办之间的轻量来源关联，只存在于便签专属表里，
/// 不修改 tasks 表结构。
#[derive(Clone, Serialize)]
pub struct NoteTaskLink {
    note_id: String,
    item_key: String,
    task_id: String,
    title: String,
    created_at: i64,
}

pub fn open_db(app: &tauri::AppHandle) -> Result<Connection, String> {
    let mut conn = super::open_efficiency_db(app)?;
    ensure_schema(&mut conn)?;
    Ok(conn)
}

pub fn ensure_schema(conn: &mut Connection) -> Result<(), String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    ensure_schema_in_transaction(&tx)?;
    tx.commit().map_err(|e| e.to_string())
}

pub(super) fn ensure_schema_in_transaction(tx: &rusqlite::Transaction<'_>) -> Result<(), String> {
    tx.execute_batch("CREATE TABLE IF NOT EXISTS sticky_notes (
        id TEXT PRIMARY KEY, title TEXT NOT NULL, content TEXT NOT NULL,
        category TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
        pinned INTEGER NOT NULL DEFAULT 0, auto_hide INTEGER NOT NULL DEFAULT 0,
        detached INTEGER NOT NULL DEFAULT 0, x INTEGER, y INTEGER, width INTEGER, height INTEGER,
        color TEXT NOT NULL DEFAULT 'yellow', opacity REAL NOT NULL DEFAULT 1.0
    ); CREATE TABLE IF NOT EXISTS note_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS note_task_links (
        note_id TEXT NOT NULL, item_key TEXT NOT NULL, task_id TEXT NOT NULL,
        title TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL,
        PRIMARY KEY (note_id, item_key)
    );
    CREATE INDEX IF NOT EXISTS idx_note_task_links_task ON note_task_links(task_id);")
        .map_err(|e| e.to_string())?;
    let has_color = tx.prepare("PRAGMA table_info(sticky_notes)").map_err(|e| e.to_string())?
        .query_map([], |r| r.get::<_, String>(1)).map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?
        .iter().any(|name| name == "color");
    if !has_color {
        tx.execute("ALTER TABLE sticky_notes ADD COLUMN color TEXT NOT NULL DEFAULT 'yellow'", [])
            .map_err(|e| e.to_string())?;
    }
    let has_opacity = tx.prepare("PRAGMA table_info(sticky_notes)").map_err(|e| e.to_string())?
        .query_map([], |r| r.get::<_, String>(1)).map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?
        .iter().any(|name| name == "opacity");
    if !has_opacity {
        tx.execute("ALTER TABLE sticky_notes ADD COLUMN opacity REAL NOT NULL DEFAULT 1.0", [])
            .map_err(|e| e.to_string())?;
    }
    // 显示模式与隐私显示的最小扩展：只加便签自己的列，不碰业务表。
    for (column, ddl) in [
        ("display_mode", "ALTER TABLE sticky_notes ADD COLUMN display_mode TEXT NOT NULL DEFAULT 'normal'"),
        ("hover_inactive_pct", "ALTER TABLE sticky_notes ADD COLUMN hover_inactive_pct INTEGER NOT NULL DEFAULT 3"),
        ("full_editor", "ALTER TABLE sticky_notes ADD COLUMN full_editor INTEGER NOT NULL DEFAULT 0"),
        ("privacy_local", "ALTER TABLE sticky_notes ADD COLUMN privacy_local INTEGER NOT NULL DEFAULT 0"),
    ] {
        let exists = tx.prepare("PRAGMA table_info(sticky_notes)").map_err(|e| e.to_string())?
            .query_map([], |r| r.get::<_, String>(1)).map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?
            .iter().any(|name| name == column);
        if !exists {
            tx.execute(ddl, []).map_err(|e| e.to_string())?;
        }
    }
    // Undo the previous release's incorrect pin/auto-hide migration when a
    // one-time recovery marker was prepared from that user's database backup.
    let hover_restore: Option<String> = tx.query_row(
        "SELECT value FROM note_meta WHERE key='restore_hover_from_pin_fix'", [], |r| r.get(0)
    ).optional().map_err(|e| e.to_string())?;
    if let Some(ids) = hover_restore {
        for id in ids.split(',').filter(|id| valid_id(id)).take(100) {
            tx.execute("UPDATE sticky_notes SET auto_hide=1 WHERE id=?1 AND pinned=1 AND auto_hide=0", [id])
                .map_err(|e| e.to_string())?;
        }
        tx.execute("DELETE FROM note_meta WHERE key='restore_hover_from_pin_fix'", [])
            .map_err(|e| e.to_string())?;
    }
    // Older releases used `notes` for a different schema (tags/color and ISO
    // timestamps). Keep that table intact and import its rows only once.
    let legacy_notes_exist: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='notes')",
        [], |r| r.get(0),
    ).map_err(|e| e.to_string())?;
    let legacy_migrated: Option<String> = tx.query_row(
        "SELECT value FROM note_meta WHERE key='legacy_notes_migrated'", [], |r| r.get(0)
    ).optional().map_err(|e| e.to_string())?;
    if legacy_notes_exist && legacy_migrated.is_none() {
        tx.execute("INSERT OR IGNORE INTO sticky_notes
                    (id,title,content,created_at,updated_at,pinned)
                    SELECT id,title,content,
                      COALESCE(CASE WHEN typeof(created_at)='integer' THEN created_at
                        ELSE CAST(strftime('%s',created_at) AS INTEGER)*1000 END,0),
                      COALESCE(CASE WHEN typeof(updated_at)='integer' THEN updated_at
                        ELSE CAST(strftime('%s',updated_at) AS INTEGER)*1000 END,0),
                      pinned FROM notes", [])
            .map_err(|e| format!("迁移旧便签失败：{e}"))?;
        tx.execute("INSERT INTO note_meta (key,value) VALUES ('legacy_notes_migrated','1')", [])
            .map_err(|e| e.to_string())?;
    }
    if legacy_notes_exist {
        let has_legacy_color = tx.prepare("PRAGMA table_info(notes)").map_err(|e| e.to_string())?
            .query_map([], |r| r.get::<_, String>(1)).map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?
            .iter().any(|name| name == "color");
        let colors_migrated: Option<String> = tx.query_row(
            "SELECT value FROM note_meta WHERE key='legacy_colors_migrated'", [], |r| r.get(0)
        ).optional().map_err(|e| e.to_string())?;
        if has_legacy_color && colors_migrated.is_none() {
            tx.execute("UPDATE sticky_notes SET color=(SELECT notes.color FROM notes WHERE notes.id=sticky_notes.id)
                WHERE color='yellow' AND id IN (SELECT id FROM notes WHERE color IN ('yellow','pink','blue','green','purple'))", [])
                .map_err(|e| e.to_string())?;
            tx.execute("INSERT INTO note_meta (key,value) VALUES ('legacy_colors_migrated','1')", [])
                .map_err(|e| e.to_string())?;
        }
    }
    let migrated: Option<String> = tx.query_row(
        "SELECT value FROM note_meta WHERE key='snippets_migrated'", [], |r| r.get(0)
    ).optional().map_err(|e| e.to_string())?;
    if migrated.is_none() {
        tx.execute("INSERT OR IGNORE INTO sticky_notes (id,title,content,category,created_at,updated_at)
                    SELECT id,title,content,category,created_at,created_at FROM snippets", [])
            .map_err(|e| format!("迁移旧短语失败：{e}"))?;
        tx.execute("INSERT INTO note_meta (key,value) VALUES ('snippets_migrated','1')", [])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn note_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Note> {
    Ok(Note {
        id: row.get(0)?, title: row.get(1)?, content: row.get(2)?, category: row.get(3)?,
        created_at: row.get(4)?, updated_at: row.get(5)?,
        pinned: row.get::<_, i64>(6)? != 0, auto_hide: row.get::<_, i64>(7)? != 0,
        detached: row.get::<_, i64>(8)? != 0, x: row.get(9)?, y: row.get(10)?,
        width: row.get(11)?, height: row.get(12)?, color: row.get(13)?, opacity: row.get(14)?,
        display_mode: row.get(15)?, hover_inactive_pct: row.get(16)?,
        full_editor: row.get::<_, i64>(17)? != 0, privacy_local: row.get::<_, i64>(18)? != 0,
    })
}

const COLUMNS: &str = "id,title,content,category,created_at,updated_at,pinned,auto_hide,detached,x,y,width,height,color,opacity,display_mode,hover_inactive_pct,full_editor,privacy_local";

const HAS_CONTENT: &str = "trim(content)<>'' OR (trim(title)<>'' AND trim(title)<>'未命名便签')";
const LISTED_NOTE: &str = "trim(content)<>'' OR (trim(title)<>'' AND trim(title)<>'未命名便签') OR updated_at>created_at";

fn load(conn: &Connection, id: &str) -> Result<Note, String> {
    conn.query_row(&format!("SELECT {COLUMNS} FROM sticky_notes WHERE id=?1"), [id], note_from_row)
        .optional().map_err(|e| e.to_string())?.ok_or_else(|| "便签不存在".into())
}

fn changed(app: &tauri::AppHandle, id: &str) {
    let _ = app.emit("notes-changed", id);
}

#[tauri::command]
pub fn notes_list(app: tauri::AppHandle) -> Result<Vec<Note>, String> {
    let conn = open_db(&app)?;
    let mut stmt = conn.prepare(&format!("SELECT {COLUMNS} FROM sticky_notes WHERE {LISTED_NOTE} ORDER BY updated_at DESC"))
        .map_err(|e| e.to_string())?;
    let notes = stmt.query_map([], note_from_row).map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?;
    Ok(notes)
}

#[tauri::command]
pub fn notes_get(app: tauri::AppHandle, id: String) -> Result<Note, String> {
    let conn = open_db(&app)?;
    load(&conn, &id)
}

#[tauri::command]
pub fn notes_create(app: tauri::AppHandle) -> Result<Note, String> {
    let conn = open_db(&app)?;
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().timestamp_millis();
    conn.execute("INSERT INTO sticky_notes (id,title,content,created_at,updated_at) VALUES (?1,'','',?2,?2)",
        params![id, now]).map_err(|e| e.to_string())?;
    changed(&app, &id);
    load(&conn, &id)
}

#[tauri::command]
pub fn notes_discard_blank(app: tauri::AppHandle, id: String) -> Result<bool, String> {
    if app.get_webview_window(&format!("note-{id}")).is_some() { return Ok(false); }
    let conn = open_db(&app)?;
    let removed = conn.execute(&format!("DELETE FROM sticky_notes WHERE id=?1 AND NOT ({HAS_CONTENT}) AND updated_at=created_at"), [&id])
        .map_err(|e| e.to_string())?;
    if removed > 0 { changed(&app, &id); }
    Ok(removed > 0)
}

#[tauri::command]
pub async fn notes_update(app: tauri::AppHandle, window: tauri::WebviewWindow, note: NoteUpdate) -> Result<Note, String> {
    let owner = app.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        let conn = open_db(&owner)?;
        persist_note_update(&conn, &note, chrono::Utc::now().timestamp_millis())
    }).await.map_err(|e| e.to_string())??;
    if let Some(floating) = app.get_webview_window(&format!("note-{}", saved.id)) {
        let _ = floating.set_title(if saved.title.trim().is_empty() { "便签" } else { saved.title.trim() });
    }
    // The editor receives this row in the command result. Only other views need to reload.
    let _ = app.emit_filter("notes-changed", &saved.id, |target| match target {
        tauri::EventTarget::WebviewWindow { label } | tauri::EventTarget::Webview { label }
        | tauri::EventTarget::Window { label } => label != window.label(),
        _ => true,
    });
    Ok(saved)
}

fn persist_note_update(conn: &Connection, note: &NoteUpdate, now: i64) -> Result<Note, String> {
    let title = note.title.trim();
    if note.updated_at == 0 {
        if !valid_id(&note.id) || (note.content.trim().is_empty() && (title.is_empty() || title == "未命名便签")) {
            return Err("请先输入便签内容或标题".into());
        }
        conn.execute("INSERT INTO sticky_notes (id,title,content,category,created_at,updated_at)
            VALUES (?1,?2,?3,?4,?5,?5)",
            params![note.id, title, note.content, note.category, now])
            .map_err(|e| e.to_string())?;
    } else {
        let changed_rows = conn.execute(
            "UPDATE sticky_notes SET title=?1, content=?2, category=?3, updated_at=MAX(updated_at+1,?4)
             WHERE id=?5 AND updated_at=?6",
            params![title, note.content, note.category, now, note.id, note.updated_at]
        ).map_err(|e| e.to_string())?;
        if changed_rows == 0 { return Err("便签已在另一窗口更新。请复制当前编辑内容，再重新打开，避免覆盖新内容。".into()); }
    }
    load(conn, &note.id)
}

#[tauri::command]
pub fn notes_delete(app: tauri::AppHandle, id: String) -> Result<(), String> {
    if app.get_webview_window(&format!("note-{id}")).is_some() {
        return Err("请先关闭这张便签的悬浮窗，再删除。".into());
    }
    let conn = open_db(&app)?;
    conn.execute("DELETE FROM sticky_notes WHERE id=?1", [&id]).map_err(|e| e.to_string())?;
    // 便签删除只清理便签侧的关联记录，不动正式待办。
    conn.execute("DELETE FROM note_task_links WHERE note_id=?1", [&id]).map_err(|e| e.to_string())?;
    changed(&app, &id);
    Ok(())
}

fn valid_item_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 32 && key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

#[tauri::command]
pub fn notes_task_links(app: tauri::AppHandle, id: String) -> Result<Vec<NoteTaskLink>, String> {
    let conn = open_db(&app)?;
    let mut stmt = conn.prepare(
        "SELECT note_id,item_key,task_id,title,created_at FROM note_task_links WHERE note_id=?1 ORDER BY created_at"
    ).map_err(|e| e.to_string())?;
    let links = stmt.query_map([&id], |row| Ok(NoteTaskLink {
        note_id: row.get(0)?, item_key: row.get(1)?, task_id: row.get(2)?,
        title: row.get(3)?, created_at: row.get(4)?,
    })).map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?;
    Ok(links)
}

#[tauri::command]
pub fn notes_task_link_set(app: tauri::AppHandle, note_id: String, item_key: String, task_id: String, title: String) -> Result<(), String> {
    if !valid_id(&note_id) { return Err("便签标识无效".into()); }
    if !valid_item_key(&item_key) { return Err("清单项标识无效".into()); }
    if !valid_id(&task_id) { return Err("待办标识无效".into()); }
    let conn = open_db(&app)?;
    if !conn.query_row("SELECT EXISTS(SELECT 1 FROM sticky_notes WHERE id=?1)", [&note_id], |r| r.get::<_, i64>(0))
        .map_err(|e| e.to_string())? == 1 {
        return Err("便签不存在".into());
    }
    conn.execute("INSERT INTO note_task_links (note_id,item_key,task_id,title,created_at) VALUES (?1,?2,?3,?4,?5)
        ON CONFLICT(note_id,item_key) DO UPDATE SET task_id=excluded.task_id, title=excluded.title, created_at=excluded.created_at",
        params![note_id, item_key, task_id, title, chrono::Utc::now().timestamp_millis()])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn notes_task_link_remove(app: tauri::AppHandle, note_id: String, item_key: String) -> Result<(), String> {
    let conn = open_db(&app)?;
    conn.execute("DELETE FROM note_task_links WHERE note_id=?1 AND item_key=?2", params![note_id, item_key])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn notes_options(app: tauri::AppHandle, id: String, pinned: bool, auto_hide: bool) -> Result<Note, String> {
    let conn = open_db(&app)?;
    conn.execute("UPDATE sticky_notes SET pinned=?1, auto_hide=?2 WHERE id=?3",
        params![pinned, auto_hide, id]).map_err(|e| e.to_string())?;
    if let Some(window) = app.get_webview_window(&format!("note-{id}")) {
        window.set_always_on_top(pinned).map_err(|e| e.to_string())?;
    }
    if !auto_hide && is_collapsed(&app, &id) {
        notes_set_hover_collapsed(app.clone(), id.clone(), false).await?;
    }
    changed(&app, &id);
    load(&conn, &id)
}

#[tauri::command]
pub fn notes_set_color(app: tauri::AppHandle, id: String, color: String) -> Result<Note, String> {
    if !matches!(color.as_str(), "yellow" | "pink" | "blue" | "green" | "purple") {
        return Err("便签颜色无效".into());
    }
    let conn = open_db(&app)?;
    if conn.execute("UPDATE sticky_notes SET color=?1 WHERE id=?2", params![color, id])
        .map_err(|e| e.to_string())? == 0 { return Err("便签不存在".into()); }
    changed(&app, &id);
    load(&conn, &id)
}

fn valid_opacity(opacity: f64) -> bool { opacity.is_finite() && (0.4..=1.0).contains(&opacity) }

pub(super) async fn apply_window_opacity(window: tauri::WebviewWindow, opacity: f64) -> Result<(), String> {
    #[cfg(windows)]
    {
        let raw = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
        let alpha = (opacity * 255.0).round() as u8;
        let (reply, ready) = tokio::sync::oneshot::channel();
        window.run_on_main_thread(move || {
            use windows_sys::Win32::Foundation::HWND;
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowLongPtrW,
                GWL_EXSTYLE, LWA_ALPHA, WS_EX_LAYERED,
            };
            let hwnd = raw as HWND;
            let result = unsafe {
                let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                if alpha == 255 {
                    // Layering a newly created opaque WebView2 window can make it render blank.
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style & !(WS_EX_LAYERED as isize));
                    Ok(())
                } else {
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED as isize);
                    if SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA) == 0 {
                        let error = std::io::Error::last_os_error();
                        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
                        Err(format!("设置窗口透明度失败：{error}"))
                    } else { Ok(()) }
                }
            };
            let _ = reply.send(result);
        }).map_err(|e| e.to_string())?;
        ready.await.map_err(|_| "便签透明度设置中断".to_string())?
    }
    #[cfg(not(windows))]
    { let _ = (window, opacity); Ok(()) }
}

#[tauri::command]
pub async fn notes_set_opacity(app: tauri::AppHandle, id: String, opacity: f64) -> Result<Note, String> {
    if !valid_opacity(opacity) { return Err("便签透明度须在 40% 至 100% 之间".into()); }
    { let conn = open_db(&app)?; load(&conn, &id)?; }
    if let Some(window) = app.get_webview_window(&format!("note-{id}")) {
        apply_window_opacity(window, opacity).await?;
    }
    let conn = open_db(&app)?;
    conn.execute("UPDATE sticky_notes SET opacity=?1 WHERE id=?2", params![opacity, id])
        .map_err(|e| e.to_string())?;
    changed(&app, &id);
    load(&conn, &id)
}

#[tauri::command]
pub async fn notes_apply_opacity(app: tauri::AppHandle, id: String) -> Result<(), String> {
    let opacity = { let conn = open_db(&app)?; load(&conn, &id)?.opacity };
    if let Some(window) = app.get_webview_window(&format!("note-{id}")) {
        apply_window_opacity(window, opacity).await?;
    }
    Ok(())
}

#[tauri::command]
pub fn notes_set_display(app: tauri::AppHandle, id: String, mode: String) -> Result<Note, String> {
    if !matches!(mode.as_str(), "normal" | "desktop" | "hover") {
        return Err("显示模式无效".into());
    }
    let conn = open_db(&app)?;
    if conn.execute("UPDATE sticky_notes SET display_mode=?1 WHERE id=?2", params![mode, id])
        .map_err(|e| e.to_string())? == 0 { return Err("便签不存在".into()); }
    let note = load(&conn, &id)?;
    if let Some(window) = app.get_webview_window(&format!("note-{id}")) {
        // “贴在桌面”落到桌面层；置顶优先，两种状态不会同时成立
        let _ = window.set_always_on_bottom(mode == "desktop" && !note.pinned);
        if mode != "desktop" { let _ = window.set_always_on_top(note.pinned); }
    }
    changed(&app, &id);
    Ok(note)
}

#[tauri::command]
pub fn notes_set_hover_pct(app: tauri::AppHandle, id: String, pct: u32) -> Result<Note, String> {
    if !(1..=30).contains(&pct) { return Err("鼠标感应不透明度须在 1% 至 30% 之间".into()); }
    let conn = open_db(&app)?;
    if conn.execute("UPDATE sticky_notes SET hover_inactive_pct=?1 WHERE id=?2", params![pct, id])
        .map_err(|e| e.to_string())? == 0 { return Err("便签不存在".into()); }
    changed(&app, &id);
    load(&conn, &id)
}

#[tauri::command]
pub fn notes_set_full_editor(app: tauri::AppHandle, id: String, visible: bool) -> Result<Note, String> {
    let conn = open_db(&app)?;
    if conn.execute("UPDATE sticky_notes SET full_editor=?1 WHERE id=?2", params![visible, id])
        .map_err(|e| e.to_string())? == 0 { return Err("便签不存在".into()); }
    changed(&app, &id);
    load(&conn, &id)
}

/// 鼠标感应的淡入淡出只改窗口原生透明度，不写数据库。
#[tauri::command]
pub async fn notes_set_window_alpha(app: tauri::AppHandle, id: String, alpha: f64) -> Result<(), String> {
    if !alpha.is_finite() || !(0.0..=1.0).contains(&alpha) { return Err("透明度无效".into()); }
    if let Some(window) = app.get_webview_window(&format!("note-{id}")) {
        apply_window_opacity(window, alpha).await?;
    }
    Ok(())
}

/// 单张隐私隐藏 / 恢复：只隐藏窗口，不动内容、位置、颜色和状态。
#[tauri::command]
pub async fn notes_set_privacy(app: tauri::AppHandle, id: String, hidden: bool) -> Result<(), String> {
    {
        let conn = open_db(&app)?;
        conn.execute("UPDATE sticky_notes SET privacy_local=?1 WHERE id=?2", params![hidden, id])
            .map_err(|e| e.to_string())?;
    }
    if hidden {
        app.state::<HoverState>().0.lock().unwrap().remove(&id);
        if let Some(window) = app.get_webview_window(&format!("note-{id}")) {
            window.hide().map_err(|e| e.to_string())?;
        }
    } else {
        open_window(&app, &id, None).await?;
    }
    changed(&app, &id);
    Ok(())
}

fn visible_note_ids(app: &tauri::AppHandle) -> Vec<String> {
    let Ok(conn) = open_db(app) else { return Vec::new() };
    let Ok(mut stmt) = conn.prepare("SELECT id FROM sticky_notes WHERE detached=1 AND privacy_local=0") else { return Vec::new() };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else { return Vec::new() };
    rows.filter_map(|r| r.ok()).collect()
}

fn local_hidden_ids(app: &tauri::AppHandle) -> Vec<String> {
    let Ok(conn) = open_db(app) else { return Vec::new() };
    let Ok(mut stmt) = conn.prepare("SELECT id FROM sticky_notes WHERE privacy_local=1") else { return Vec::new() };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else { return Vec::new() };
    rows.filter_map(|r| r.ok()).collect()
}

/// 全局隐藏 / 恢复：只记录并还原隐藏前真正可见的窗口，单张隐藏的不受影响。
#[tauri::command]
pub async fn notes_privacy_toggle_all(app: tauri::AppHandle) -> Result<bool, String> {
    let restore = { app.state::<PrivacyState>().hidden.lock().unwrap().take() };
    if restore.is_none() { crate::clipboard_image::close_viewers(&app); }
    crate::shot_line::privacy(&app, restore.is_none());
    if let Some(ids) = restore {
        for id in ids {
            if let Err(error) = open_window(&app, &id, None).await {
                log::warn!("恢复便签 {id} 失败：{error}");
            }
        }
        return Ok(false);
    }
    let mut snapshot = Vec::new();
    for id in visible_note_ids(&app) {
        if let Some(window) = app.get_webview_window(&format!("note-{id}")) {
            if window.is_visible().unwrap_or(false) {
                snapshot.push(id);
                let _ = window.hide();
            }
        }
    }
    *app.state::<PrivacyState>().hidden.lock().unwrap() = Some(snapshot);
    Ok(true)
}

#[tauri::command]
pub fn notes_privacy_status(app: tauri::AppHandle) -> serde_json::Value {
    let all_hidden = app.state::<PrivacyState>().hidden.lock().unwrap().is_some();
    let (ok, error) = app.state::<PrivacyState>().shortcut.lock().unwrap().clone();
    let local_hidden = local_hidden_ids(&app);
    serde_json::json!({
        "all_hidden": all_hidden,
        "local_hidden": local_hidden,
        "shortcut_ok": ok,
        "shortcut_error": error,
    })
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// 屏幕工作区：x, y, 宽, 高, 缩放比。
type WorkArea = (i32, i32, i32, i32, f64);

fn monitor_work_area(app: &tauri::AppHandle, point: (f64, f64)) -> Option<WorkArea> {
    let monitors = app.available_monitors().ok()?;
    let monitor = monitors.into_iter().find(|m| {
        let p = m.position();
        let s = m.size();
        point.0 >= p.x as f64 && point.0 < (p.x + s.width as i32) as f64
            && point.1 >= p.y as f64 && point.1 < (p.y + s.height as i32) as f64
    })?;
    let area = monitor.work_area();
    Some((area.position.x, area.position.y, area.size.width as i32, area.size.height as i32,
        monitor.scale_factor()))
}

/// 与已有便签窗口错开：PaperTodo 用 40 边距、22 步长、被占满后回卷一次。
fn nudge_point(mut x: i32, mut y: i32, w: i32, h: i32, area: WorkArea, others: &[(i32, i32)]) -> (i32, i32) {
    let (ax, ay, aw, ah, scale) = area;
    let margin = (40.0 * scale).round() as i32;
    let step = (22.0 * scale).round().max(1.0) as i32;
    let min_x = ax + margin;
    let max_x = (ax + aw - w - margin).max(min_x);
    let min_y = ay + margin;
    let max_y = (ay + ah - h - margin).max(min_y);
    let occupied = |x: i32, y: i32| others.iter().any(|(ox, oy)| (x - ox).abs() < 5 && (y - oy).abs() < 5);
    let mut wrapped = false;
    let mut attempts = 0;
    while occupied(x, y) && attempts <= others.len() {
        x += step;
        y += step;
        if x > max_x || y > max_y {
            if wrapped { break; }
            wrapped = true;
            x = min_x;
            y = min_y;
        }
        attempts += 1;
    }
    (x, y)
}

fn nudge_away_from_notes(app: &tauri::AppHandle, skip: &str, x: i32, y: i32,
    w: i32, h: i32, area: WorkArea) -> (i32, i32) {
    let skip_label = format!("note-{skip}");
    let others: Vec<(i32, i32)> = app.webview_windows().into_iter()
        .filter(|(label, _)| label.starts_with("note-") && label != &skip_label)
        .filter_map(|(_, window)| window.outer_position().ok().map(|p| (p.x, p.y)))
        .collect();
    nudge_point(x, y, w, h, area, &others)
}

/// 新建便签的位置：优先沿用已保存位置；从另一张便签新建时偏移 30；
/// 其余情况按 PaperTodo 的光标居中规则（8 像素边距）再避让已有窗口。
fn planned_position(app: &tauri::AppHandle, id: &str, note: &Note, width: u32, height: u32,
    from: Option<&str>) -> Option<(i32, i32)> {
    if let (Some(x), Some(y)) = (note.x, note.y) {
        let visible = app.available_monitors().unwrap_or_default().iter().any(|m| {
            let p = m.position();
            let s = m.size();
            x + 80 > p.x && y + 60 > p.y && x < p.x + s.width as i32 && y < p.y + s.height as i32
        });
        if visible { return Some((x, y)); }
    }

    let (mut x, mut y, mut scale_hint) = (None, None, 1.0);
    if let Some(source_id) = from {
        if let Some(source) = app.get_webview_window(&format!("note-{source_id}")) {
            if let (Ok(position), Ok(scale)) = (source.outer_position(), source.scale_factor()) {
                let step = (30.0 * scale).round() as i32;
                x = Some(position.x + step);
                y = Some(position.y + step);
                scale_hint = scale;
            }
        }
    }

    let (x, y) = match (x, y) {
        (Some(x), Some(y)) => (x, y),
        _ => {
            let cursor = app.cursor_position().ok()?;
            let (ax, ay, aw, ah, scale) = monitor_work_area(app, (cursor.x, cursor.y))?;
            let w = (width as f64 * scale).round() as i32;
            let h = (height as f64 * scale).round() as i32;
            let margin = (8.0 * scale).round() as i32;
            let min_x = ax + margin;
            let max_x = (ax + aw - w - margin).max(min_x);
            let min_y = ay + margin;
            let max_y = (ay + ah - h - margin).max(min_y);
            scale_hint = scale;
            (
                ((cursor.x - w as f64 / 2.0).round() as i32).clamp(min_x, max_x),
                ((cursor.y - h as f64 / 2.0).round() as i32).clamp(min_y, max_y),
            )
        }
    };

    let area = monitor_work_area(app, (x as f64, y as f64))
        .or_else(|| monitor_work_area(app, (0.0, 0.0)))
        .unwrap_or((0, 0, 1920, 1080, scale_hint));
    let w = (width as f64 * area.4).round() as i32;
    let h = (height as f64 * area.4).round() as i32;
    Some(nudge_away_from_notes(app, id, x, y, w, h, area))
}

pub async fn open_window(app: &tauri::AppHandle, id: &str, from: Option<&str>) -> Result<(), String> {
    if !valid_id(id) { return Err("便签标识无效".into()); }
    if is_collapsed(app, id) {
        notes_set_hover_collapsed(app.clone(), id.to_owned(), false).await?;
    }
    let conn = open_db(app)?;
    let note = load(&conn, id)?;
    drop(conn);
    // 新建便签的落点按 PaperTodo 规则计算：已保存位置 → 源窗口 +30 → 光标居中 + 避让
    let width = note.width.unwrap_or(320).clamp(240, 900);
    let height = note.height.unwrap_or(360).clamp(180, 900);
    let placement = planned_position(app, id, &note, width, height, from);
    // Adapted from ikohnt/Sticky-Note: schedule WebView2 creation on the
    // event loop; a synchronous command can leave the new window blank.
    let handle = app.clone();
    let note_id = id.to_owned();
    let (reply, ready) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let result = (|| -> Result<(), String> {
            let label = format!("note-{note_id}");
            if let Some(window) = handle.get_webview_window(&label) {
                window.show().map_err(|e| e.to_string())?;
                window.set_focus().map_err(|e| e.to_string())?;
                return Ok(());
            }
            let window = tauri::WebviewWindowBuilder::new(&handle, label,
                tauri::WebviewUrl::App(format!("note.html?id={note_id}").into()))
                .title(if note.title.trim().is_empty() { "便签" } else { &note.title })
                .inner_size(width as f64, height as f64)
                .min_inner_size(240.0, 180.0).center().decorations(false)
                .resizable(true).skip_taskbar(true).always_on_top(note.pinned)
                .always_on_bottom(note.display_mode == "desktop" && !note.pinned)
                // 先隐藏创建：定位完成后再一次性显示，避免中央闪现再跳位
                .visible(false)
                .build().map_err(|e| format!("打开便签失败：{e}"))?;
            if let Some((x, y)) = placement {
                window.set_position(tauri::PhysicalPosition::new(x, y)).map_err(|e| e.to_string())?;
            }
            window.show().map_err(|e| e.to_string())?;
            Ok(())
        })();
        let _ = reply.send(result);
    }).map_err(|e| format!("便签窗口调度失败：{e}"))?;
    ready.await.map_err(|_| "便签窗口初始化中断".to_string())??;
    let conn = open_db(app)?;
    conn.execute("UPDATE sticky_notes SET detached=1 WHERE id=?1", [id]).map_err(|e| e.to_string())?;
    changed(app, id);
    Ok(())
}

#[tauri::command]
pub async fn notes_open_window(app: tauri::AppHandle, id: String, from: Option<String>) -> Result<(), String> {
    open_window(&app, &id, from.as_deref()).await
}

#[tauri::command]
pub async fn notes_set_hover_collapsed(app: tauri::AppHandle, id: String, collapsed: bool) -> Result<bool, String> {
    if !valid_id(&id) { return Err("便签标识无效".into()); }
    let Some(window) = app.get_webview_window(&format!("note-{id}")) else { return Err("便签窗口不存在".into()); };
    if is_collapsed(&app, &id) == collapsed { return Ok(collapsed); }
    if collapsed {
        if !load(&open_db(&app)?, &id)?.auto_hide { return Ok(false); }
        notes_save_geometry(app.clone(), id.clone()).await?;
        let mut pos = window.outer_position().map_err(|e| e.to_string())?;
        let size = window.outer_size().map_err(|e| e.to_string())?;
        let scale = window.scale_factor().map_err(|e| e.to_string())?;
        let mut compact_x = tab_x(pos.x, size.width, scale);
        let mut compact_y = pos.y;
        if let Some(monitor) = window.current_monitor().map_err(|e| e.to_string())? {
            let origin = &monitor.work_area().position;
            let bounds = &monitor.work_area().size;
            let right = origin.x.saturating_add(bounds.width as i32);
            let bottom = origin.y.saturating_add(bounds.height as i32);
            let corrected = tauri::PhysicalPosition::new(
                pos.x.clamp(origin.x, right.saturating_sub(size.width as i32).max(origin.x)),
                pos.y.clamp(origin.y, bottom.saturating_sub(size.height as i32).max(origin.y)),
            );
            if corrected != pos {
                window.set_position(corrected).map_err(|e| e.to_string())?;
                notes_save_geometry(app.clone(), id.clone()).await?;
                pos = corrected;
            }
            let tab_px = (46.0 * scale).round() as i32;
            compact_x = tab_x(pos.x, size.width, scale)
                .clamp(origin.x, right.saturating_sub(tab_px).max(origin.x));
            compact_y = pos.y.clamp(origin.y, bottom.saturating_sub(tab_px).max(origin.y));
        }
        app.state::<HoverState>().0.lock().unwrap().insert(id.clone());
        let result = (|| -> Result<(), String> {
            window.set_min_size(Some(tauri::LogicalSize::new(46.0, 46.0))).map_err(|e| e.to_string())?;
            window.set_size(tauri::LogicalSize::new(46.0, 46.0)).map_err(|e| e.to_string())?;
            window.set_position(tauri::PhysicalPosition::new(compact_x, compact_y))
                .map_err(|e| e.to_string())
        })();
        if let Err(error) = result {
            app.state::<HoverState>().0.lock().unwrap().remove(&id);
            let _ = window.set_position(pos);
            let _ = window.set_size(size);
            let _ = window.set_min_size(Some(tauri::LogicalSize::new(240.0, 180.0)));
            return Err(error);
        }
    } else {
        let note = load(&open_db(&app)?, &id)?;
        let result = (|| -> Result<(), String> {
            if let (Some(x), Some(y)) = (note.x, note.y) {
                window.set_position(tauri::PhysicalPosition::new(x, y)).map_err(|e| e.to_string())?;
            }
            window.set_size(tauri::LogicalSize::new(note.width.unwrap_or(320).clamp(240, 900) as f64,
                note.height.unwrap_or(260).clamp(180, 900) as f64)).map_err(|e| e.to_string())?;
            window.set_min_size(Some(tauri::LogicalSize::new(240.0, 180.0))).map_err(|e| e.to_string())
        })();
        if result.is_ok() { app.state::<HoverState>().0.lock().unwrap().remove(&id); }
        result?;
    }
    let _ = app.emit("note-hover-state", serde_json::json!({"id": id, "collapsed": collapsed}));
    Ok(collapsed)
}

#[tauri::command]
pub async fn notes_save_geometry(app: tauri::AppHandle, id: String) -> Result<(), String> {
    if is_collapsed(&app, &id) { return Ok(()); }
    let Some(window) = app.get_webview_window(&format!("note-{id}")) else { return Ok(()); };
    let p = window.outer_position().map_err(|e| e.to_string())?;
    let s = window.inner_size().map_err(|e| e.to_string())?
        .to_logical::<f64>(window.scale_factor().map_err(|e| e.to_string())?);
    let conn = open_db(&app)?;
    conn.execute("UPDATE sticky_notes SET x=?1,y=?2,width=?3,height=?4 WHERE id=?5",
        params![p.x,p.y,s.width.round() as u32,s.height.round() as u32,id]).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn notes_close_window(app: tauri::AppHandle, id: String) -> Result<(), String> {
    notes_save_geometry(app.clone(), id.clone()).await?;
    let conn = open_db(&app)?;
    conn.execute("UPDATE sticky_notes SET detached=0 WHERE id=?1", [&id]).map_err(|e| e.to_string())?;
    conn.execute(&format!("DELETE FROM sticky_notes WHERE id=?1 AND NOT ({HAS_CONTENT}) AND updated_at=created_at"), [&id])
        .map_err(|e| e.to_string())?;
    if let Some(window) = app.get_webview_window(&format!("note-{id}")) {
        window.destroy().map_err(|e| e.to_string())?;
    }
    app.state::<HoverState>().0.lock().unwrap().remove(&id);
    changed(&app, &id);
    Ok(())
}

pub async fn restore_detached(app: &tauri::AppHandle) {
    let ids = (|| -> Result<Vec<String>, String> {
        let conn = open_db(app)?;
        let mut stmt = conn.prepare(&format!("SELECT id FROM sticky_notes WHERE detached=1 AND privacy_local=0 AND ({LISTED_NOTE})"))
            .map_err(|e| e.to_string())?;
        let ids = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?;
        Ok(ids)
    })().unwrap_or_default();
    for id in ids {
        if let Err(error) = open_window(app, &id, None).await { log::warn!("恢复便签 {id} 失败：{error}"); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_snippets_migrate_once_and_deleted_note_stays_deleted() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE snippets (id TEXT PRIMARY KEY,title TEXT NOT NULL,content TEXT NOT NULL,category TEXT,created_at INTEGER NOT NULL);
            INSERT INTO snippets VALUES ('old-1','旧标题','原始金额 123.45','财务',42);").unwrap();
        ensure_schema(&mut conn).unwrap();
        let note = load(&conn, "old-1").unwrap();
        assert_eq!(note.content, "原始金额 123.45");
        assert_eq!(note.category.as_deref(), Some("财务"));
        assert_eq!(note.opacity, 1.0);
        conn.execute("DELETE FROM sticky_notes WHERE id='old-1'", []).unwrap();
        ensure_schema(&mut conn).unwrap();
        assert!(load(&conn, "old-1").is_err());
        assert_eq!(conn.query_row("SELECT count(*) FROM snippets", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn old_notes_schema_imports_without_overwriting_original() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE notes (
            id TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '', content TEXT NOT NULL DEFAULT '',
            tags TEXT NOT NULL DEFAULT '[]', color TEXT NOT NULL DEFAULT 'yellow',
            pinned INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL DEFAULT '',
            updated_at TEXT NOT NULL DEFAULT '');
            INSERT INTO notes (id,title,content,pinned,color,created_at,updated_at)
              VALUES ('legacy-1','旧便签','请保留',1,'blue','2026-05-20T03:28:50.548Z','2026-05-20T03:29:07.631Z');
            CREATE TABLE snippets (id TEXT PRIMARY KEY,title TEXT NOT NULL,content TEXT NOT NULL,
              category TEXT,created_at INTEGER NOT NULL);
            INSERT INTO snippets VALUES ('phrase-1','短语','原文','财务',42);")
            .unwrap();
        ensure_schema(&mut conn).unwrap();
        let old = load(&conn, "legacy-1").unwrap();
        assert_eq!(old.content, "请保留");
        assert!(old.pinned);
        assert_eq!(old.color, "blue");
        assert!(old.created_at > 1_700_000_000_000);
        assert_eq!(load(&conn, "phrase-1").unwrap().category.as_deref(), Some("财务"));
        assert_eq!(conn.query_row("SELECT typeof(created_at) FROM notes WHERE id='legacy-1'", [], |r| r.get::<_, String>(0)).unwrap(), "text");
        conn.execute("DELETE FROM sticky_notes WHERE id='legacy-1'", []).unwrap();
        ensure_schema(&mut conn).unwrap();
        assert!(load(&conn, "legacy-1").is_err());
    }

    #[test]
    fn existing_sticky_notes_gain_color_without_losing_content() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE sticky_notes (
            id TEXT PRIMARY KEY, title TEXT NOT NULL, content TEXT NOT NULL,
            category TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
            pinned INTEGER NOT NULL DEFAULT 0, auto_hide INTEGER NOT NULL DEFAULT 0,
            detached INTEGER NOT NULL DEFAULT 0, x INTEGER, y INTEGER, width INTEGER, height INTEGER
        ); INSERT INTO sticky_notes (id,title,content,created_at,updated_at)
            VALUES ('existing','标题','原有正文',1,1);
        CREATE TABLE snippets (id TEXT PRIMARY KEY,title TEXT NOT NULL,content TEXT NOT NULL,
            category TEXT,created_at INTEGER NOT NULL);").unwrap();
        ensure_schema(&mut conn).unwrap();
        assert_eq!(load(&conn, "existing").unwrap().content, "原有正文");
        assert_eq!(load(&conn, "existing").unwrap().color, "yellow");
        assert_eq!(load(&conn, "existing").unwrap().opacity, 1.0);
        conn.execute("UPDATE sticky_notes SET opacity=0.65, pinned=1, auto_hide=1 WHERE id='existing'", []).unwrap();
        ensure_schema(&mut conn).unwrap();
        assert_eq!(load(&conn, "existing").unwrap().color, "yellow");
        assert_eq!(load(&conn, "existing").unwrap().opacity, 0.65);
        assert!(load(&conn, "existing").unwrap().pinned);
        assert!(load(&conn, "existing").unwrap().auto_hide);
        conn.execute("UPDATE sticky_notes SET auto_hide=0 WHERE id='existing'", []).unwrap();
        conn.execute("INSERT INTO note_meta (key,value) VALUES ('restore_hover_from_pin_fix','existing')", []).unwrap();
        ensure_schema(&mut conn).unwrap();
        assert!(load(&conn, "existing").unwrap().auto_hide);
        assert_eq!(conn.query_row("SELECT count(*) FROM note_meta WHERE key='restore_hover_from_pin_fix'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert!(valid_opacity(0.4) && valid_opacity(1.0));
        assert!(!valid_opacity(0.39) && !valid_opacity(f64::NAN));
    }

    #[test]
    fn blank_notes_do_not_enter_the_list() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE snippets (id TEXT PRIMARY KEY,title TEXT NOT NULL,content TEXT NOT NULL,
            category TEXT,created_at INTEGER NOT NULL);").unwrap();
        ensure_schema(&mut conn).unwrap();
        conn.execute("INSERT INTO sticky_notes (id,title,content,created_at,updated_at) VALUES ('blank','','   ',1,1)", []).unwrap();
        conn.execute("INSERT INTO sticky_notes (id,title,content,created_at,updated_at) VALUES ('written','','正文',1,1)", []).unwrap();
        conn.execute("INSERT INTO sticky_notes (id,title,content,created_at,updated_at) VALUES ('cleared','','',1,2)", []).unwrap();
        let count: i64 = conn.query_row(&format!("SELECT count(*) FROM sticky_notes WHERE {LISTED_NOTE}"), [], |r| r.get(0)).unwrap();
        assert_eq!(count, 2);
        let removed = conn.execute(&format!("DELETE FROM sticky_notes WHERE id='blank' AND NOT ({HAS_CONTENT}) AND updated_at=created_at"), []).unwrap();
        assert_eq!(removed, 1);
        assert!(load(&conn, "written").is_ok());
        assert!(load(&conn, "cleared").is_ok());
    }

    #[test]
    fn collapsed_tab_keeps_the_expanded_right_edge_at_each_scale() {
        assert_eq!(tab_x(500, 320, 1.0), 774);
        assert_eq!(tab_x(500, 480, 1.5), 911);
    }

    #[test]
    fn draft_is_persisted_only_after_it_has_content() {        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE snippets (id TEXT PRIMARY KEY,title TEXT NOT NULL,content TEXT NOT NULL,
            category TEXT,created_at INTEGER NOT NULL);").unwrap();
        ensure_schema(&mut conn).unwrap();
        let mut draft = NoteUpdate { id: "draft-1".into(), title: "".into(), content: "  ".into(),
            category: None, updated_at: 0 };
        assert!(persist_note_update(&conn, &draft, 100).is_err());
        assert!(load(&conn, "draft-1").is_err());
        draft.content = "要记下的内容".into();
        let saved = persist_note_update(&conn, &draft, 101).unwrap();
        assert_eq!(saved.content, "要记下的内容");
        assert_eq!(saved.created_at, 101);
        assert_eq!(saved.updated_at, 101);
        assert!(persist_note_update(&conn, &draft, 102).is_err());
    }

    #[test]
    fn display_fields_get_safe_defaults_without_touching_existing_notes() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE sticky_notes (
            id TEXT PRIMARY KEY, title TEXT NOT NULL, content TEXT NOT NULL,
            category TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
            pinned INTEGER NOT NULL DEFAULT 0, auto_hide INTEGER NOT NULL DEFAULT 0,
            detached INTEGER NOT NULL DEFAULT 0, x INTEGER, y INTEGER, width INTEGER, height INTEGER,
            color TEXT NOT NULL DEFAULT 'yellow', opacity REAL NOT NULL DEFAULT 1.0
        ); INSERT INTO sticky_notes (id,title,content,auto_hide,pinned,color,opacity,created_at,updated_at)
            VALUES ('old','旧便签','原有正文',1,1,'green',0.65,1,1);
        CREATE TABLE snippets (id TEXT PRIMARY KEY,title TEXT NOT NULL,content TEXT NOT NULL,
            category TEXT,created_at INTEGER NOT NULL);").unwrap();
        ensure_schema(&mut conn).unwrap();
        let note = load(&conn, "old").unwrap();
        // 既有内容、颜色、透明度、置顶、贴边设置全部保留
        assert_eq!(note.content, "原有正文");
        assert_eq!(note.color, "green");
        assert!((note.opacity - 0.65).abs() < 1e-9);
        assert!(note.pinned && note.auto_hide);
        // 新字段取安全默认值：普通显示、3%、不显示工具栏、未隐藏
        assert_eq!(note.display_mode, "normal");
        assert_eq!(note.hover_inactive_pct, 3);
        assert!(!note.full_editor && !note.privacy_local);
        // 迁移可重复执行
        ensure_schema(&mut conn).unwrap();
        assert_eq!(load(&conn, "old").unwrap().content, "原有正文");
    }

    #[test]
    fn new_note_avoids_existing_notes_with_paper_todo_offsets() {
        let area: WorkArea = (0, 0, 1920, 1080, 1.0);
        // 没有重叠时不动
        assert_eq!(nudge_point(400, 300, 320, 360, area, &[]), (400, 300));
        // 与已有窗口重合时按 22 像素逐次错开
        assert_eq!(nudge_point(400, 300, 320, 360, area, &[(400, 300)]), (422, 322));
        assert_eq!(nudge_point(400, 300, 320, 360, area, &[(400, 300), (422, 322)]), (444, 344));
        // 到边界回卷到 40 像素边距内一次
        let wrapped = nudge_point(1540, 660, 320, 360, area, &[(1540, 660)]);
        assert_eq!(wrapped, (40, 40));
    }

    #[test]
    fn task_links_live_in_note_tables_and_never_touch_tasks() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE snippets (id TEXT PRIMARY KEY,title TEXT NOT NULL,content TEXT NOT NULL,
            category TEXT,created_at INTEGER NOT NULL);
            CREATE TABLE tasks (id TEXT PRIMARY KEY, title TEXT NOT NULL, completed INTEGER DEFAULT 0);")
            .unwrap();
        ensure_schema(&mut conn).unwrap();
        conn.execute("INSERT INTO sticky_notes (id,title,content,created_at,updated_at)
            VALUES ('note-1','清单','- [ ] 买鸡蛋',1,1)", []).unwrap();
        conn.execute("INSERT INTO note_task_links (note_id,item_key,task_id,title,created_at)
            VALUES ('note-1','a1b2c3d4','task-9','买鸡蛋',5)", []).unwrap();
        let count: i64 = conn.query_row("SELECT count(*) FROM note_task_links WHERE note_id='note-1'", [], |r| r.get(0)).unwrap();
        assert_eq!(count, 1);
        // 关联只落在便签专属表，正式待办表结构与数据都不受影响。
        assert_eq!(conn.query_row("SELECT count(*) FROM tasks", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        // 迁移可重复执行，不会清空关联
        ensure_schema(&mut conn).unwrap();
        assert_eq!(conn.query_row("SELECT count(*) FROM note_task_links", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        conn.execute("DELETE FROM note_task_links WHERE note_id='note-1' AND item_key='a1b2c3d4'", []).unwrap();
        assert_eq!(conn.query_row("SELECT count(*) FROM note_task_links", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert!(load(&conn, "note-1").is_ok());
        assert!(valid_item_key("a1b2c3d4") && !valid_item_key("A1B2") && !valid_item_key(""));
    }
}

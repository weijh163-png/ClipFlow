use rusqlite::{Connection, Result};
use serde::Serialize;
use std::collections::HashMap;
use tauri::AppHandle;

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS clipboard_revisions (id TEXT PRIMARY KEY, revision TEXT NOT NULL) WITHOUT ROWID;
    CREATE TRIGGER IF NOT EXISTS clipboard_revision_insert AFTER INSERT ON clipboard_items BEGIN
        INSERT OR REPLACE INTO clipboard_revisions VALUES (NEW.id, hex(randomblob(16)));
    END;
    CREATE TRIGGER IF NOT EXISTS clipboard_revision_update AFTER UPDATE ON clipboard_items BEGIN
        DELETE FROM clipboard_revisions WHERE id=OLD.id;
        INSERT OR REPLACE INTO clipboard_revisions VALUES (NEW.id, hex(randomblob(16)));
    END;
    CREATE TRIGGER IF NOT EXISTS clipboard_revision_delete AFTER DELETE ON clipboard_items BEGIN
        DELETE FROM clipboard_revisions WHERE id=OLD.id;
    END;";

#[derive(Serialize)]
pub struct Record {
    id: String,
    content: String,
    r#type: String,
    timestamp: i64,
    pinned: bool,
    file_path: Option<String>,
    file_name: Option<String>,
    file_size: Option<i64>,
    smart_form: Option<String>,
}

#[derive(Serialize)]
pub struct Changes {
    order: Vec<(String, String)>,
    changed: Vec<Record>,
}

fn read(conn: &mut Connection, limit: u32, known: &HashMap<String, String>) -> Result<Changes> {
    conn.execute_batch(super::clipboard_image::SCHEMA)?;
    conn.execute_batch(SCHEMA)?;
    let snapshot = conn.transaction()?;
    let order = snapshot
        .prepare(
            "SELECT c.id, COALESCE(r.revision, '') FROM clipboard_items c
         LEFT JOIN clipboard_revisions r ON r.id=c.id ORDER BY c.timestamp DESC, c.rowid LIMIT ?1",
        )?
        .query_map([limit], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>>>()?;
    let mut changed = Vec::new();
    let mut item = snapshot.prepare(
        "SELECT id,COALESCE((SELECT preview FROM clipboard_previews WHERE id=?1),content),type,timestamp,pinned,file_path,file_name,file_size,smart_form
         FROM clipboard_items WHERE id=?1",
    )?;
    for (id, revision) in &order {
        if known.get(id) == Some(revision) {
            continue;
        }
        changed.push(item.query_row([id], |row| {
            Ok(Record {
                id: row.get(0)?,
                content: row.get(1)?,
                r#type: row.get(2)?,
                timestamp: row.get(3)?,
                pinned: row.get::<_, Option<i64>>(4)? == Some(1),
                file_path: row.get(5)?,
                file_name: row.get(6)?,
                file_size: row.get(7)?,
                smart_form: row.get(8)?,
            })
        })?);
    }
    Ok(Changes { order, changed })
}

#[tauri::command]
pub async fn get_clipboard_changes(
    app: AppHandle,
    limit: u32,
    known: HashMap<String, String>,
) -> std::result::Result<Changes, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut conn = super::open_efficiency_db(&app)?;
        read(&mut conn, limit.clamp(1, 1000), &known).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn includes_replaced_and_updated_items_and_removes_deleted_items() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE clipboard_items(id TEXT PRIMARY KEY, content TEXT, type TEXT, timestamp INTEGER,
            pinned INTEGER, file_path TEXT, file_name TEXT, file_size INTEGER, smart_form TEXT);
            INSERT INTO clipboard_items(id,content,type,timestamp,pinned) VALUES ('old','aa','text',1,0),('remove','x','text',2,0);").unwrap();
        let first = read(&mut db, 100, &HashMap::new()).unwrap();
        assert_eq!(first.changed.len(), 2);
        let known = first.order.into_iter().collect();
        assert!(read(&mut db, 100, &known).unwrap().changed.is_empty());
        db.execute_batch("INSERT OR REPLACE INTO clipboard_items(id,content,type,timestamp,pinned) VALUES ('old','bb','text',1,0);
            INSERT INTO clipboard_items(id,content,type,timestamp,pinned) VALUES ('new','cc','text',3,0);
            UPDATE clipboard_items SET pinned=1 WHERE id='old'; DELETE FROM clipboard_items WHERE id='remove';").unwrap();
        let second = read(&mut db, 100, &known).unwrap();
        assert_eq!(
            second
                .order
                .iter()
                .map(|item| item.0.as_str())
                .collect::<Vec<_>>(),
            ["new", "old"]
        );
        assert_eq!(second.changed[1].content, "bb");
        assert!(second.changed[1].pinned);
    }
}

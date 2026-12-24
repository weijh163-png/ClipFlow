use rusqlite::{params_from_iter, types::Value as SqlValue, Connection, TransactionBehavior};
use serde::Deserialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter};

type Rows = Vec<Vec<Value>>;

#[derive(Deserialize)]
pub struct Backup {
    tasks: Option<Rows>,
    clipboard: Option<Rows>,
    snippets: Option<Rows>,
    notes: Option<Rows>,
    replace_notes: bool,
}

fn parameters(row: Vec<Value>) -> Result<Vec<SqlValue>, String> {
    row.into_iter()
        .map(|value| match value {
            Value::Null => Ok(SqlValue::Null),
            Value::String(value) => Ok(SqlValue::Text(value)),
            Value::Bool(value) => Ok(SqlValue::Integer(i64::from(value))),
            Value::Number(value) => Ok(value
                .as_i64()
                .map(SqlValue::Integer)
                .unwrap_or_else(|| SqlValue::Real(value.as_f64().unwrap()))),
            _ => Err("备份含有无法写入的字段。".into()),
        })
        .collect()
}

fn insert(conn: &Connection, sql: &str, rows: Rows) -> Result<(), String> {
    let mut statement = conn.prepare_cached(sql).map_err(|e| e.to_string())?;
    for row in rows {
        statement
            .execute(params_from_iter(parameters(row)?))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn restore(conn: &mut Connection, backup: Backup) -> Result<(), String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    if backup.notes.is_some() && backup.replace_notes {
        super::notes::ensure_schema_in_transaction(&tx)?;
    }
    if let Some(rows) = backup.tasks {
        tx.execute("DELETE FROM tasks", [])
            .map_err(|e| e.to_string())?;
        insert(&tx, "INSERT INTO tasks (id,title,description,deadline,completed,category,priority,created_at,links,images,
            repeat_cfg,reminder_cfg,is_important,is_urgent,is_tax_task,tax_id,source_key,deadline_date_only)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)", rows)?;
    }
    if let Some(rows) = backup.clipboard {
        tx.execute("DELETE FROM clipboard_items", [])
            .map_err(|e| e.to_string())?;
        insert(&tx, "INSERT INTO clipboard_items (id,content,type,timestamp,pinned,file_path,file_name,file_size,smart_form)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)", rows)?;
    }
    if let Some(rows) = backup.snippets {
        tx.execute("DELETE FROM snippets", [])
            .map_err(|e| e.to_string())?;
        insert(&tx, "INSERT OR REPLACE INTO snippets (id,title,content,category,created_at) VALUES (?1,?2,?3,?4,?5)", rows)?;
    }
    if let Some(rows) = backup.notes {
        if !backup.replace_notes {
            super::notes::ensure_schema_in_transaction(&tx)?;
        }
        let conflict = if backup.replace_notes {
            "REPLACE"
        } else {
            "IGNORE"
        };
        insert(&tx, &format!("INSERT OR {conflict} INTO sticky_notes
            (id,title,content,category,created_at,updated_at,pinned,auto_hide,detached,x,y,width,height,color,opacity)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,0,?9,?10,?11,?12,?13,?14)"), rows)?;
    }
    tx.commit().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn restore_efficiency_backup(app: AppHandle, backup: Backup) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let notes_changed = backup.notes.is_some();
        let mut conn = super::open_efficiency_db(&app)?;
        restore(&mut conn, backup)?;
        if notes_changed {
            let _ = app.emit("notes-changed", "*");
        }
        let _ = app.emit("tasks-changed", ());
        let _ = app.emit("clipboard-recorded", ());
        Ok(())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn error_in_a_later_table_rolls_back_earlier_replacement() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE clipboard_items(id TEXT PRIMARY KEY, content TEXT, type TEXT, timestamp INTEGER,
            pinned INTEGER, file_path TEXT, file_name TEXT, file_size INTEGER, smart_form TEXT);
            CREATE TABLE snippets(id TEXT PRIMARY KEY, title TEXT NOT NULL, content TEXT, category TEXT, created_at INTEGER);
            INSERT INTO clipboard_items(id,content) VALUES ('old','keep me');").unwrap();
        let clipboard = Some(vec![vec![
            json!("new"),
            json!("replacement"),
            json!("text"),
            json!(7),
            json!(0),
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
        ]]);
        let snippets = Some(vec![vec![
            json!("bad"),
            Value::Null,
            json!("invalid title"),
            Value::Null,
            json!(0),
        ]]);
        assert!(restore(
            &mut db,
            Backup {
                tasks: None,
                clipboard: clipboard.clone(),
                snippets,
                notes: None,
                replace_notes: false
            }
        )
        .is_err());
        assert_eq!(
            db.query_row("SELECT content FROM clipboard_items", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "keep me"
        );
        restore(
            &mut db,
            Backup {
                tasks: None,
                clipboard,
                snippets: None,
                notes: None,
                replace_notes: false,
            },
        )
        .unwrap();
        assert_eq!(
            db.query_row("SELECT content FROM clipboard_items", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "replacement"
        );
    }
}

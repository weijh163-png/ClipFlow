//! Local business index. Source documents are read-only, human decisions live in kg.db.
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use tauri::Emitter;
type Result<T> = std::result::Result<T, String>;
const LOCAL: &str = "本机项目库";
const KINDS: &[&str] = &[
    "项目简称",
    "客商简称",
    "开票客商",
    "付款单位",
    "收款单位",
    "供应商",
    "服务商",
    "代付单位",
    "关联客商",
    "打印模板",
];
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Link {
    pub scope: String,
    pub kind: String,
    pub name: String,
    pub other: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub count: usize,
    #[serde(default)]
    pub latest: String,
    #[serde(default)]
    pub examples: Vec<String>,
}
fn compact(s: &str) -> String {
    s.split_whitespace().collect::<String>().to_lowercase()
}
impl Link {
    fn key(&self) -> String {
        serde_json::to_string(&[
            compact(&self.scope),
            self.kind.clone(),
            compact(&self.name),
            compact(&self.other),
        ])
        .unwrap()
    }
    fn checked(mut self) -> Result<Self> {
        self.name = self.name.trim().into();
        self.other = self.other.trim().into();
        self.scope = self.scope.trim().into();
        if !KINDS.contains(&self.kind.as_str())
            || self.scope.is_empty()
            || self.scope.len() > 500
            || [&self.name, &self.other]
                .iter()
                .any(|s| s.is_empty() || s.chars().count() > 200 || s.contains(['\n', '\r', '\t']))
        {
            return Err("请填写有效的账套、名称和关系类型".into());
        }
        if self.kind.ends_with("简称")
            && (compact(&self.name) == compact(&self.other)
                || compact(&self.other).chars().count() < 2
                || ["公司", "大学", "项目", "报表", "收款", "付款", "发票"]
                    .contains(&compact(&self.other).as_str()))
        {
            return Err("简称过于宽泛或与全称相同".into());
        }
        Ok(self)
    }
}
#[derive(Default)]
struct Index {
    rows: BTreeMap<String, Link>,
    seen: BTreeSet<String>,
    warnings: Vec<String>,
}
impl Index {
    fn add(
        &mut self,
        scope: &str,
        kind: &str,
        name: &str,
        other: &str,
        source: &str,
        confirmed: bool,
        date: &str,
        evidence: &str,
    ) {
        let Ok(r) = (Link {
            scope: scope.into(),
            kind: kind.into(),
            name: name.into(),
            other: other.into(),
            source: source.into(),
            ..Default::default()
        })
        .checked() else {
            return;
        };
        let key = r.key();
        let unique = !evidence.is_empty()
            && self
                .seen
                .insert(format!("{key}|{source}|{date}|{evidence}"));
        let row = self.rows.entry(key).or_insert(r);
        row.confirmed |= confirmed;
        if !row.source.split(" · ").any(|s| s == source) {
            row.source.push_str(" · ");
            row.source.push_str(source)
        }
        if unique {
            row.count += 1;
            if date > row.latest.as_str() {
                row.latest = date.into()
            }
            let item = format!(
                "{date}  {source}  {}",
                evidence.chars().take(160).collect::<String>()
            );
            if row.examples.len() < 12 || row.examples.last().is_some_and(|x| x < &item) {
                row.examples.push(item);
                row.examples.sort_by(|a, b| b.cmp(a));
                row.examples.truncate(12);
            }
        }
    }
    fn read(&mut self, path: &Path, f: fn(&mut Index, &Connection) -> Result<()>) {
        if !path.is_file() {
            return;
        }
        let result = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(err)
            .and_then(|c| f(self, &c));
        if let Err(error) = result {
            self.warnings.push(format!(
                "{} 读取不完整，{error}",
                path.file_stem().unwrap_or_default().to_string_lossy()
            ));
        }
    }
    fn invoices(&mut self, db: &Connection) -> Result<()> {
        for row in rows(
            db,
            "SELECT name,aliases FROM projects WHERE status!='inactive'",
        )? {
            for a in crate::invoice_db::split_aliases(&row[1]) {
                self.add(LOCAL, "项目简称", &row[0], &a, "项目档案", true, "", "")
            }
        }
        for r in rows(
            db,
            "SELECT project_name,customer_name,customer_alias,remark_keyword FROM project_mappings",
        )? {
            self.add(
                LOCAL,
                "关联客商",
                &r[0],
                &r[1],
                "项目映射",
                r[3].is_empty(),
                "",
                &r[3],
            );
            for alias in crate::invoice_db::split_aliases(&r[2]) {
                self.add(
                    LOCAL,
                    "客商简称",
                    &r[1],
                    &alias,
                    "项目映射",
                    r[3].is_empty(),
                    "",
                    "",
                )
            }
        }
        for r in rows(db,"SELECT project_name,counterparty,date,invoice_no,summary,CAST(project_confirmed AS TEXT),source_batch FROM invoices WHERE project_name<>'' AND counterparty<>''")?{
            self.add(LOCAL,"开票客商",&r[0],&r[1],"发票",r[5]=="1",&r[2],&format!("发票号 {} · {} · {}",r[3],r[4],r[6]));
        }
        for r in rows(db,"SELECT p.name,b.counterparty,b.date,b.summary,b.direction,CAST(b.project_locked AS TEXT),b.source_batch,CAST(b.id AS TEXT) FROM bank_transactions b JOIN projects p ON p.id=b.project_id WHERE b.counterparty<>''")?{
            self.add(LOCAL,if r[4]=="in"{"付款单位"}else{"收款单位"},&r[0],&r[1],"银行流水",r[5]=="1",&r[2],&format!("{} · {} · 流水行 {}",r[3],r[6],r[7]));
        }
        for r in rows(db,"SELECT i.project_name,b.counterparty,b.date,b.summary,b.direction,i.invoice_no FROM match_results m JOIN bank_transactions b ON b.id=m.bank_txn_id JOIN invoices i ON i.id=m.invoice_id WHERE i.project_name<>'' AND b.counterparty<>'' AND b.project_id IS NULL")?{
            self.add(LOCAL,if r[4]=="in"{"付款单位"}else{"收款单位"},&r[0],&r[1],"核销关联",false,&r[2],&format!("{} · 关联发票 {}",r[3],r[5]));
        }
        Ok(())
    }
    fn joint(&mut self, db: &Connection) -> Result<()> {
        for row in rows(db, "SELECT body FROM learned_rules")? {
            let v: Value = serde_json::from_str(&row[0]).map_err(err)?;
            if v["enabled"] != true {
                continue;
            }
            let field = |key: &str| v[key].as_str().unwrap_or("");
            let party = field("kind") == "party_alias";
            self.add(
                field("scope"),
                if party {
                    "客商简称"
                } else {
                    "项目简称"
                },
                field("full_name"),
                field("alias"),
                "发票对账学习",
                false,
                "",
                field("context_party"),
            )
        }
        // Do not load the binary workbook snapshots stored in the same sessions.
        let mut q=db.prepare("SELECT json_extract(body,'$.files'),json_extract(body,'$.entries'),json_extract(body,'$.groups') FROM sessions ORDER BY created DESC").map_err(err)?;
        let mut cursor = q.query([]).map_err(err)?;
        while let Some(r) = cursor.next().map_err(err)? {
            let get = |i: usize| -> Result<String> { r.get(i).map_err(err) };
            let files: Vec<Value> = serde_json::from_str(&get(0)?).map_err(err)?;
            let scope = files
                .iter()
                .filter_map(|f| f["company"].as_str())
                .find(|x| !x.trim().is_empty())
                .unwrap_or("未标账套");
            let entries: Vec<crate::joint_reconciliation::Entry> =
                serde_json::from_str(&get(1)?).map_err(err)?;
            let groups: Vec<crate::joint_reconciliation::Group> =
                serde_json::from_str(&get(2)?).map_err(err)?;
            let by_id: BTreeMap<_, _> = entries.iter().map(|e| (e.id.as_str(), e)).collect();
            for e in entries
                .iter()
                .filter(|e| e.excluded.is_empty() && !e.project.is_empty() && !e.party.is_empty())
            {
                self.add(
                    scope,
                    if e.side == "invoice" {
                        "开票客商"
                    } else {
                        "关联客商"
                    },
                    &e.project,
                    &e.party,
                    if e.side == "invoice" {
                        "开票记录"
                    } else {
                        "记账凭证"
                    },
                    false,
                    &e.date,
                    &format!(
                        "{} · {} · {} / {} 第{}行",
                        e.voucher, e.summary, e.file, e.sheet, e.row
                    ),
                );
            }
            for g in groups.iter().filter(|g| g.status == "confirmed") {
                let projects: BTreeSet<_> = g
                    .ledger_ids
                    .iter()
                    .filter_map(|id| by_id.get(id.as_str()))
                    .map(|e| e.project.trim())
                    .filter(|p| !p.is_empty())
                    .collect();
                if projects.len() != 1 {
                    continue;
                }
                for e in g.invoice_ids.iter().filter_map(|id| by_id.get(id.as_str())) {
                    self.add(
                        scope,
                        "开票客商",
                        projects.first().unwrap(),
                        &e.party,
                        "已确认对账",
                        false,
                        &e.date,
                        &format!("{} · {} / {} 第{}行", e.voucher, e.file, e.sheet, e.row),
                    );
                }
            }
        }
        Ok(())
    }
    fn cloud(&mut self, db: &Connection) -> Result<()> {
        for r in rows(db, "SELECT data FROM cloud_rules")? {
            let rule: crate::cloud_reconciliation::LearnedRule =
                serde_json::from_str(&r[0]).map_err(err)?;
            if rule.user_disabled
                || (!rule.enabled && !rule.narrow_enabled)
                || rule.replay_conflicts > 0
            {
                continue;
            }
            if rule.kind == "party_alias" {
                self.add(
                    &rule.scope,
                    "客商简称",
                    &rule.full_name,
                    &rule.alias,
                    "银行对账学习",
                    false,
                    "",
                    &rule.book_summary,
                )
            }
            if rule.kind == "project" {
                self.add(
                    &rule.scope,
                    "关联客商",
                    &rule.alias,
                    &rule.full_name,
                    "银行对账学习",
                    false,
                    "",
                    &rule.book_summary,
                )
            }
        }
        Ok(())
    }
    fn aliases(&mut self, db: &Connection) -> Result<()> {
        for r in rows(db, "SELECT customer,alias,alias_type FROM customer_aliases")? {
            self.add(
                LOCAL,
                "客商简称",
                &r[0],
                &r[1],
                "对账别名",
                r[2] == "manual",
                "",
                "",
            )
        }
        Ok(())
    }
    fn overlay(&mut self, conn: &Connection) -> Result<()> {
        for r in rows(conn, "SELECT key,body FROM business_links")? {
            if r[1].is_empty() {
                self.rows.remove(&r[0]);
                continue;
            }
            let mut link: Link = serde_json::from_str(&r[1]).map_err(err)?;
            if let Some(original) = self.rows.get(&r[0]) {
                link.examples = original.examples.clone();
                link.latest = original.latest.clone();
                link.count = original.count;
                link.source = format!("{} · {}", link.source, original.source)
            }
            self.rows.insert(r[0].clone(), link);
        }
        Ok(())
    }
}
fn rows(conn: &Connection, sql: &str) -> Result<Vec<Vec<String>>> {
    let mut q = conn.prepare(sql).map_err(err)?;
    let cols = q.column_count();
    let result = q
        .query_map([], |r| {
            (0..cols)
                .map(|i| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default))
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err);
    result
}
fn init(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS business_links(key TEXT PRIMARY KEY, body TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS business_events(id INTEGER PRIMARY KEY,stamp TEXT DEFAULT(datetime('now','localtime')),action TEXT,undo TEXT);").map_err(err)
}
fn collect() -> Result<Value> {
    let kg = crate::knowledge_graph::get_conn()?;
    init(&kg)?;
    let dir = crate::ai_db::app_data_dir();
    let mut index = Index::default();
    index.read(&crate::invoice_db::db_path(), Index::invoices);
    index.read(&dir.join("ai_match.db"), Index::aliases);
    index.read(&dir.join("cloud_reconciliation.db"), Index::cloud);
    index.read(&dir.join("invoice_joint_review.db"), Index::joint);
    for r in rows(&kg,"SELECT source,target,rtype FROM edges WHERE rtype IN ('项目简称','客商简称','开票客商','付款单位','收款单位','供应商','服务商','关联客商')")?{
        index.add(LOCAL,&r[2],&r[0],&r[1],"原有图谱",false,"","");
    }
    index.overlay(&kg)?;
    let events = rows(
        &kg,
        "SELECT CAST(id AS TEXT),stamp,action FROM business_events ORDER BY id DESC LIMIT 60",
    )?;
    Ok(
        json!({"rows":index.rows.into_values().collect::<Vec<_>>(),"events":events,"warnings":index.warnings}),
    )
}
#[tauri::command]
pub async fn business_index() -> Result<Value> {
    tauri::async_runtime::spawn_blocking(collect)
        .await
        .map_err(err)?
}
fn change(
    db: &mut Connection,
    items: Vec<Link>,
    remove: Option<Link>,
    undo: Option<i64>,
) -> Result<()> {
    use rusqlite::OptionalExtension;
    init(db)?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    if let Some(id) = undo {
        let body:String=tx.query_row("SELECT undo FROM business_events WHERE id=?1 AND id=(SELECT MAX(id) FROM business_events)",[id],|r|r.get(0)).map_err(|_|"记录已更新，请刷新后撤销")?;
        let before: BTreeMap<String, Option<String>> = serde_json::from_str(&body).map_err(err)?;
        for (key, row) in before {
            if let Some(body) = row {
                tx.execute(
                    "INSERT OR REPLACE INTO business_links VALUES(?1,?2)",
                    params![key, body],
                )
                .map_err(err)?;
            } else {
                tx.execute("DELETE FROM business_links WHERE key=?1", [key])
                    .map_err(err)?;
            }
        }
        tx.execute("DELETE FROM business_events WHERE id=?1", [id])
            .map_err(err)?;
    } else {
        let mut updates = BTreeMap::new();
        let mut title = String::new();
        if let Some(row) = remove {
            title = format!("移除 {} · {}", row.name, row.other);
            updates.insert(row.key(), String::new());
        }
        for raw in items {
            let mut row = raw.checked()?;
            row.count = 0;
            row.latest.clear();
            row.examples.clear();
            if !["批量打印", "Excel 导入"].contains(&row.source.as_str()) {
                row.source = "人工确认".into();
            }
            title = format!(
                "{} · {} · {} / {}",
                row.source, row.scope, row.name, row.other
            );
            updates.insert(row.key(), serde_json::to_string(&row).map_err(err)?);
        }
        if updates.is_empty() {
            return Err("没有有效记录".into());
        }
        let mut before = BTreeMap::new();
        for (key, body) in &updates {
            before.insert(
                key,
                tx.query_row("SELECT body FROM business_links WHERE key=?1", [key], |r| {
                    r.get::<_, String>(0)
                })
                .optional()
                .map_err(err)?,
            );
            tx.execute(
                "INSERT OR REPLACE INTO business_links VALUES(?1,?2)",
                params![key, body],
            )
            .map_err(err)?;
        }
        if updates.len() > 1 {
            title.push_str(&format!(" 等 {} 项变动", updates.len()))
        }
        tx.execute(
            "INSERT INTO business_events(action,undo) VALUES(?1,?2)",
            params![title, serde_json::to_string(&before).map_err(err)?],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)
}
#[tauri::command]
pub async fn business_change(
    app: tauri::AppHandle,
    items: Vec<Link>,
    remove: Option<Link>,
    undo: Option<i64>,
) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || {
        change(
            &mut crate::knowledge_graph::get_conn()?,
            items,
            remove,
            undo,
        )
    })
    .await
    .map_err(err)??;
    let _ = app.emit("business-changed", ());
    Ok(())
}

fn workbook(items: Vec<Link>) -> Result<Vec<u8>> {
    use crate::xlsx_export::{write_text, zip_workbook};
    let mut sheet = String::from(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cols><col min="1" max="7" width="28" customWidth="1"/></cols><sheetData>"#,
    );
    let header = [
        "账套",
        "关系类型",
        "标准名称",
        "简称或客商",
        "状态",
        "来源",
        "最近日期",
    ]
    .map(String::from);
    for (i, row) in std::iter::once(header)
        .chain(items.into_iter().map(|l| {
            [
                l.scope,
                l.kind,
                l.name,
                l.other,
                if l.confirmed {
                    "已确认"
                } else {
                    "待确认"
                }
                .into(),
                l.source,
                l.latest,
            ]
        }))
        .enumerate()
    {
        sheet.push_str(&format!(r#"<row r="{}">"#, i + 1));
        for (j, cell) in row.iter().enumerate() {
            write_text(&mut sheet, j + 1, i + 1, 0, cell)
        }
        sheet.push_str("</row>");
    }
    sheet.push_str("</sheetData></worksheet>");
    let bytes = zip_workbook([
        ("[Content_Types].xml",r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#.into()),
        ("_rels/.rels",r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.into()),
        ("xl/workbook.xml",r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="项目与客商" sheetId="1" r:id="rId1"/></sheets></workbook>"#.into()),
        ("xl/_rels/workbook.xml.rels",r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#.into()),
        ("xl/worksheets/sheet1.xml",sheet)
    ])?;

    Ok(bytes)
}
#[tauri::command]
pub async fn business_export(items: Vec<Link>) -> Result<tauri::ipc::Response> {
    tauri::async_runtime::spawn_blocking(move || workbook(items).map(tauri::ipc::Response::new))
        .await
        .map_err(err)?
}
fn import(path: &str, scope: &str) -> Result<Vec<Link>> {
    use calamine::{open_workbook_auto, Reader};
    if !matches!(
        Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase()
            .as_str(),
        "xlsx" | "xls"
    ) {
        return Err("请选择 Excel 工作簿".into());
    }
    let mut book = open_workbook_auto(path).map_err(err)?;
    let range = book
        .worksheet_range_at(0)
        .ok_or("工作簿没有工作表")?
        .map_err(err)?;
    let mut rows = range.rows();
    let head: Vec<_> = rows
        .next()
        .ok_or("空表")?
        .iter()
        .map(|v| v.to_string().trim().to_owned())
        .collect();
    let mut out = Vec::new();
    for (n, r) in rows.enumerate() {
        let get = |cols: &[&str]| {
            head.iter()
                .position(|h| cols.contains(&h.as_str()))
                .and_then(|i| r.get(i))
                .map(|v| v.to_string().trim().to_owned())
                .unwrap_or_default()
        };
        let name = get(&["标准名称", "项目", "项目名称"]);
        let kind = get(&["关系类型"]);
        let area = get(&["账套", "公司"]);
        let mut push = |kind: &str, other: String| -> Result<()> {
            let l = Link {
                scope: if area.is_empty() {
                    scope.into()
                } else {
                    area.clone()
                },
                name: name.clone(),
                kind: kind.into(),
                other,
                source: "Excel 导入".into(),
                confirmed: get(&["状态"]) != "待确认",
                ..Default::default()
            };
            out.push(l.checked().map_err(|e| format!("第 {} 行，{e}", n + 2))?);
            Ok(())
        };
        if r.iter().all(|x| x.to_string().trim().is_empty()) {
            continue;
        }
        let customer_columns = [
            (
                "关联客商",
                &["简称或客商", "客商", "客商名称", "单位名称", "关联客商"][..],
            ),
            (
                "付款单位",
                &["付款人名称", "付款人", "付款单位", "付款单位名称"][..],
            ),
            ("收款单位", &["收款人名称", "收款人", "收款单位"][..]),
            ("代付单位", &["代付单位"][..]),
            ("开票客商", &["开票客商", "购方名称", "购买方名称"][..]),
            ("供应商", &["供应商", "供应商名称"][..]),
            ("服务商", &["服务商"][..]),
        ];
        let mut parties = customer_columns
            .iter()
            .map(|(k, h)| (*k, get(h)))
            .filter(|(_, v)| !v.is_empty())
            .peekable();
        if !kind.is_empty() {
            let other = parties
                .next()
                .map(|(_, s)| s)
                .unwrap_or_else(|| get(&["项目简称", "客商简称", "简称", "别名"]));
            if parties.peek().is_some() {
                return Err(format!(
                    "第 {} 行指定了关系类型，请只填一个对应名称，或留空关系类型按列识别",
                    n + 2
                ));
            }
            push(&kind, other)?
        } else {
            let aliases =
                crate::invoice_db::split_aliases(&get(&["项目别名", "项目简称", "别名", "简称"]));
            if aliases.is_empty() && parties.peek().is_none() {
                return Err(format!("第 {} 行缺少客商或项目简称，请检查首行表头", n + 2));
            }
            for (k, other) in parties {
                push(k, other)?
            }
            for a in aliases {
                push("项目简称", a)?
            }
        }
    }
    if out.is_empty() {
        return Err("未读到有效关系".into());
    }
    Ok(out)
}
#[tauri::command]
pub async fn business_import(path: String, scope: String) -> Result<Vec<Link>> {
    tauri::async_runtime::spawn_blocking(move || import(&path, &scope))
        .await
        .map_err(err)?
}

static LOOKUP: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
#[tauri::command]
pub async fn lookup_business(app: tauri::AppHandle, query: String) -> Result<()> {
    use tauri::Manager;
    *LOOKUP.lock().unwrap() = Some(query.trim().chars().take(160).collect());
    super::open_knowledge_graph(app.clone()).await?;
    if let Some(w) = app.get_webview_window("knowledge") {
        let _ = w.emit("business-search", ());
    }
    Ok(())
}
#[tauri::command]
pub fn take_business_search() -> Option<String> {
    LOOKUP.lock().unwrap().take()
}

#[cfg(windows)]
fn selection() -> Option<String> {
    use windows::Win32::{System::Com::*, UI::Accessibility::*};
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let result = (|| {
            let ui: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            let element = ui.GetFocusedElement().ok()?;
            if element.CurrentIsPassword().ok()?.as_bool() {
                return None;
            }
            if let Ok(pattern) =
                element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            {
                let ranges = pattern.GetSelection().ok()?;
                if ranges.Length().ok()? == 1 {
                    let text = ranges.GetElement(0).ok()?.GetText(161).ok()?.to_string();
                    if !text.trim().is_empty() {
                        return Some(text);
                    }
                }
            }
            let t = element.CurrentControlType().ok()?;
            if t == UIA_DataItemControlTypeId || t == UIA_ListItemControlTypeId {
                if let Ok(v) =
                    element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                {
                    return v.CurrentValue().ok().map(|s| s.to_string());
                }
                return element.CurrentName().ok().map(|s| s.to_string());
            }
            None
        })();
        CoUninitialize();
        result
    }
}
pub fn shortcut(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        #[cfg(windows)]
        let text = tokio::time::timeout(
            std::time::Duration::from_millis(1000),
            tauri::async_runtime::spawn_blocking(selection),
        )
        .await
        .ok()
        .and_then(|r| r.ok())
        .flatten()
        .unwrap_or_default();
        #[cfg(not(windows))]
        let text = String::new();
        if let Err(e) = lookup_business(app, text).await {
            log::warn!("反查失败 {e}")
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    fn demo(name: &str) -> Link {
        Link {
            scope: "测试".into(),
            kind: "项目简称".into(),
            name: name.into(),
            other: "安工大".into(),
            confirmed: true,
            ..Default::default()
        }
    }
    #[test]
    fn manual_override_undo_and_scope() {
        let mut db = Connection::open_in_memory().unwrap();
        let a = demo("安徽工业大学");
        let mut b = a.clone();
        b.scope = "其他账套".into();
        change(&mut db, vec![a.clone(), b], None, None).unwrap();
        change(&mut db, vec![], Some(a), None).unwrap();
        let mut i = Index::default();
        i.overlay(&db).unwrap();
        assert_eq!(i.rows.len(), 1);
        change(&mut db, vec![], None, Some(2)).unwrap();
        i.overlay(&db).unwrap();
        assert_eq!(i.rows.len(), 2);
    }
    #[test]
    fn invoice_and_bank_sources() {
        crate::invoice_db::init_invoice_db().unwrap();
        let path = crate::invoice_db::db_path();
        let db = Connection::open(&path).unwrap();
        db.execute_batch("INSERT INTO projects (id,name,normalized_name,aliases) VALUES (1,'安徽工业大学','安徽工业大学','安工大'),(2,'第二项目','第二项目','');
        INSERT INTO invoices (id,date,invoice_no,project_name,counterparty,project_confirmed) VALUES(1,'2026-09-10','A009','安徽工业大学','示例单位',1),(2,'2026-10-02','A010','安徽工业大学','示例单位',0);
        INSERT INTO bank_transactions (id,date,direction,counterparty,project_id,project_locked) VALUES(1,'2026-09-16','in','示例单位',1,1),(2,'2026-10-08','in','示例单位',2,0),(3,'2026-11-01','out','建材公司',1,1),(4,'2026-11-02','in','代付公司',NULL,0);
        INSERT INTO match_results(invoice_id,bank_txn_id) VALUES (1,4);").unwrap();
        let mut i = Index::default();
        i.read(&path, Index::invoices);
        assert!(i.warnings.is_empty(), "{:?}", i.warnings);
        let find = |k: &str, c: &str| {
            i.rows
                .values()
                .find(|r| r.kind == k && r.other == c && r.name == "安徽工业大学")
                .unwrap()
        };
        assert!(find("项目简称", "安工大").confirmed);
        assert!(find("付款单位", "示例单位").confirmed);
        assert!(find("收款单位", "建材公司").confirmed);
        assert!(!find("付款单位", "代付公司").confirmed);
        let invoice = find("开票客商", "示例单位");
        assert_eq!(invoice.count, 2);
        assert_eq!(invoice.latest, "2026-10-02");
        assert!(invoice.examples[0].contains("A010"));
        assert!(i
            .rows
            .values()
            .any(|r| r.name == "第二项目" && r.other == "示例单位" && !r.confirmed));
    }
    #[test]
    fn excel_roundtrip() {
        let path = std::env::temp_dir().join(format!("{}.xlsx", uuid::Uuid::new_v4()));
        let link = demo("安徽工业大学");
        std::fs::write(&path, workbook(vec![link.clone()]).unwrap()).unwrap();
        let rows = import(path.to_str().unwrap(), "").unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(rows[0].key(), link.key());
    }
}

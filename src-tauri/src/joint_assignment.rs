//! Pin invoice numbers to one voucher before the amount engine can allocate them.
use super::{conn, learning, load, local_rules, prepare_input, save, Entry, Group, Review, STORE};
use calamine::{open_workbook_auto, Data, Reader};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

static DRAFT: Mutex<Option<Review>> = Mutex::new(None);

#[derive(Serialize)]
pub struct NumberColumn {
    label: String,
    numbers: Vec<String>,
    invalid_rows: Vec<usize>,
}

fn invoice_number(raw: &str) -> Option<String> {
    let number: String = raw
        .trim()
        .trim_start_matches('\'')
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| {
            if ('０'..='９').contains(&c) {
                char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c)
            } else {
                c
            }
        })
        .collect();
    ((8..=30).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit()))
        .then_some(number)
}

fn cell_number(cell: &Data) -> Option<String> {
    let number = invoice_number(&cell.to_string())?;
    // Excel only preserves 15 significant digits in numeric cells.
    (matches!(cell, Data::String(_)) || number.len() <= 15).then_some(number)
}

fn is_header(cell: &Data) -> bool {
    matches!(
        cell.to_string()
            .split_whitespace()
            .collect::<String>()
            .as_str(),
        "发票号" | "发票号码" | "数电票号码" | "数电发票号码" | "电子发票号码" | "全电发票号码"
    )
}

fn read_columns(path: &str) -> Result<Vec<NumberColumn>, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > 100_000_000 {
        return Err("明细文件超过 100MB，请分批导入".into());
    }
    let mut book = open_workbook_auto(path).map_err(|e| format!("无法打开 Excel：{e}"))?;
    let mut all = Vec::new();
    for name in book.sheet_names().to_vec() {
        let range = book
            .worksheet_range(&name)
            .map_err(|e| format!("{name}：{e}"))?;
        if range.height() > 100_000 || range.height().saturating_mul(range.width()) > 2_000_000 {
            return Err("明细表过大，请分批导入".into());
        }
        let (row_start, col_start) = range.start().unwrap_or((0, 0));
        let header = range.rows().take(80).enumerate().find_map(|(i, row)| {
            let cols: Vec<_> = row
                .iter()
                .enumerate()
                .filter_map(|(j, c)| is_header(c).then_some(j))
                .collect();
            (!cols.is_empty()).then_some((i + 1, cols))
        });
        let (start, columns) = header.unwrap_or_else(|| {
            let mut inferred = vec![false; range.width()];
            for row in range.rows() {
                for (i, cell) in row.iter().enumerate() {
                    inferred[i] |= cell_number(cell).is_some();
                }
            }
            (
                0,
                inferred
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, found)| found.then_some(i))
                    .collect(),
            )
        });
        for col in columns {
            let mut numbers = Vec::new();
            let mut invalid_rows = Vec::new();
            for (i, row) in range.rows().enumerate().skip(start) {
                let Some(cell) = row.get(col) else { continue };
                if cell.to_string().trim().is_empty() || is_header(cell) {
                    continue;
                }
                if let Some(number) = cell_number(cell) {
                    numbers.push(number);
                } else {
                    invalid_rows.push(row_start as usize + i + 1);
                }
            }
            all.push(NumberColumn {
                label: format!("{name} · 第{}列", col_start as usize + col + 1),
                numbers,
                invalid_rows,
            });
        }
    }
    if all.is_empty() {
        return Err("找不到发票号码列，请检查原表，或直接粘贴发票号码。".into());
    }
    Ok(all)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    dimension: String,
    numbers: Vec<String>,
    ledger_ids: Vec<String>,
}

#[derive(Serialize)]
pub struct Preview {
    invoice_ids: Vec<String>,
    ledger_ids: Vec<String>,
    invoice_total: i64,
    ledger_total: i64,
    issues: Vec<String>,
    zero_tax: usize,
    releases: Vec<Group>,
    replaces_confirmed: bool,
    already_assigned: bool,
}

#[derive(Serialize)]
struct AssignmentPreview {
    #[serde(flatten)]
    primary: Preview,
    tax: Option<Preview>,
    tax_note: Option<&'static str>,
}

fn voucher_scope(entry: &Entry) -> (&str, &str, &str, &str, Option<&str>) {
    (
        &entry.file,
        &entry.sheet,
        entry.date.get(..7).unwrap_or(&entry.date),
        &entry.voucher,
        entry.id.split(':').nth(1),
    )
}

fn is_auto(group: &Group) -> bool {
    matches!(
        group.origin.as_str(),
        "local_auto" | "local" | "invoice_offset" | "invoice_netting" | "ledger_offset"
    )
}

fn preview(s: &Review, selection: &Selection) -> Result<Preview, String> {
    let d = selection.dimension.as_str();
    if !matches!(d, "income" | "tax") {
        return Err("核对维度无效".into());
    }
    let index: HashMap<_, _> = s.entries.iter().map(|e| (e.id.as_str(), e)).collect();
    let mut rows = Vec::new();
    let mut ledger_total = 0i64;
    let mut seen = HashSet::new();
    let mut voucher = None;
    for id in &selection.ledger_ids {
        let entry = index
            .get(id.as_str())
            .filter(|e| e.side == d && e.excluded.is_empty())
            .ok_or("目标凭证分录无效，请重新选择")?;
        let key = voucher_scope(entry);
        if entry.voucher.is_empty() || voucher.is_some_and(|first| first != key) || !seen.insert(id)
        {
            return Err("目标分录必须属于同一张凭证".into());
        }
        voucher = Some(key);
        rows.push(entry.id.clone());
        ledger_total = ledger_total
            .checked_add(entry.cents)
            .ok_or("账套合计溢出")?;
    }
    let mut by_number: HashMap<String, Vec<_>> = HashMap::new();
    for entry in s.entries.iter().filter(|e| e.side == "invoice") {
        if let Some(number) = invoice_number(&entry.voucher) {
            by_number.entry(number).or_default().push(entry);
        }
    }
    let mut invoice_ids = Vec::new();
    let mut invoice_total = 0i64;
    let mut issues = Vec::new();
    let mut zero_tax = 0;
    let mut numbers_seen = HashSet::new();
    for raw in &selection.numbers {
        let Some(number) = invoice_number(raw) else {
            issues.push(format!("{raw}：号码格式无效"));
            continue;
        };
        if !numbers_seen.insert(number.clone()) {
            continue;
        }
        match by_number.get(&number).map(Vec::as_slice) {
            Some([entry]) if entry.excluded.is_empty() => {
                if d == "tax" && entry.tax == 0 {
                    zero_tax += 1;
                    continue;
                }
                invoice_ids.push(entry.id.clone());
                invoice_total = invoice_total
                    .checked_add(if d == "tax" { entry.tax } else { entry.cents })
                    .ok_or("发票合计溢出")?;
            }
            Some([_]) => issues.push(format!("{number}：主表记录已被排除")),
            Some(_) => issues.push(format!("{number}：主表有多条同号记录，请核对重复来源")),
            None => issues.push(format!("{number}：当前核对任务的发票主表未找到")),
        }
    }
    let invoice_set: HashSet<_> = invoice_ids.iter().collect();
    let ledger_set: HashSet<_> = rows.iter().collect();
    let same = |group: &Group| {
        !is_auto(group)
            && group.status == "confirmed"
            && group.invoice_ids.iter().collect::<HashSet<_>>() == invoice_set
            && group.ledger_ids.iter().collect::<HashSet<_>>() == ledger_set
    };
    let relevant = s.groups.iter().filter(|g| {
        g.dimension == d
            && matches!(g.status.as_str(), "confirmed" | "suggested")
            && (g.invoice_ids.iter().any(|id| invoice_set.contains(id))
                || g.ledger_ids.iter().any(|id| ledger_set.contains(id)))
    });
    let mut already_assigned = false;
    let mut releases = Vec::new();
    for group in relevant {
        if same(group) {
            already_assigned = true;
        } else {
            releases.push(group.clone());
        }
    }
    let replaces_confirmed = releases
        .iter()
        .any(|g| g.status == "confirmed" && !is_auto(g));
    Ok(Preview {
        invoice_ids,
        ledger_ids: rows,
        invoice_total,
        ledger_total,
        issues,
        zero_tax,
        releases,
        replaces_confirmed,
        already_assigned,
    })
}

fn preview_assignment(s: &Review, selection: &Selection) -> Result<AssignmentPreview, String> {
    let primary = preview(s, selection)?;
    let (tax, tax_note) = if selection.dimension == "income"
        && primary.issues.is_empty()
        && !primary.invoice_ids.is_empty()
        && !primary.ledger_ids.is_empty()
    {
        match linked_tax_selection(s, selection, &primary) {
            Ok(tax_selection) => (Some(preview(s, &tax_selection)?), None),
            Err(note) => (None, Some(note)),
        }
    } else {
        (None, None)
    };
    Ok(AssignmentPreview {
        primary,
        tax,
        tax_note,
    })
}

fn linked_tax_selection(
    s: &Review,
    selection: &Selection,
    primary: &Preview,
) -> Result<Selection, &'static str> {
    let target = s
        .entries
        .iter()
        .find(|e| e.id == primary.ledger_ids[0])
        .ok_or("未找到收入凭证。")?;
    let scope = voucher_scope(target);
    let month = target
        .date
        .get(..7)
        .ok_or("收入凭证缺少有效月份，请单独指定销项税凭证。")?;
    let income_count = s
        .entries
        .iter()
        .filter(|e| e.side == "income" && e.excluded.is_empty() && voucher_scope(e) == scope)
        .count();
    if income_count != primary.ledger_ids.len() {
        return Err("本次只选了部分收入分录，请在销项税核对页指定对应的税额分录。");
    }
    let invoices: HashSet<_> = primary.invoice_ids.iter().collect();
    if !s
        .entries
        .iter()
        .any(|e| invoices.contains(&e.id) && e.tax != 0)
    {
        return Err("这批发票没有需要核销的非零税额。");
    }
    let candidates: Vec<_> = s
        .entries
        .iter()
        .filter(|e| {
            e.side == "tax"
                && e.excluded.is_empty()
                && e.voucher == target.voucher
                && e.date.get(..7) == Some(month)
        })
        .collect();
    let first = candidates
        .first()
        .ok_or("未找到同号、同月的销项税凭证，请核对本次导入的税额明细。")?;
    if candidates
        .iter()
        .any(|e| voucher_scope(e) != voucher_scope(first))
    {
        return Err("找到多张同号、同月的销项税凭证，请在销项税核对页选定来源。");
    }
    Ok(Selection {
        dimension: "tax".into(),
        numbers: selection.numbers.clone(),
        ledger_ids: candidates.iter().map(|e| e.id.clone()).collect(),
    })
}

fn token(p: &AssignmentPreview) -> Result<String, String> {
    let bytes = serde_json::to_vec(p).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn apply_preview<'a>(
    s: &mut Review,
    dimension: &'a str,
    plan: AssignmentPreview,
    sync_tax: bool,
    allow_replace: bool,
    accept_difference: bool,
) -> Result<Vec<&'a str>, String> {
    let mut changed = Vec::new();
    let mut apply = |dimension: &'a str, p: Preview| -> Result<(), String> {
        if !p.already_assigned || !p.releases.is_empty() {
            changed.push(dimension);
        }
        apply_assignment(s, dimension, p, allow_replace, accept_difference)
    };
    apply(dimension, plan.primary)?;
    if sync_tax {
        apply("tax", plan.tax.ok_or("没有可同步的销项税凭证，请重新预览")?)?;
    }
    Ok(changed)
}

fn apply_assignment(
    s: &mut Review,
    dimension: &str,
    p: Preview,
    allow_replace: bool,
    accept_difference: bool,
) -> Result<(), String> {
    if !p.issues.is_empty() || p.invoice_ids.is_empty() || p.ledger_ids.is_empty() {
        return Err("请先处理号码异常，并选定发票及目标凭证分录".into());
    }
    if p.replaces_confirmed && !allow_replace {
        return Err("有旧的已确认匹配，需明确同意替换".into());
    }
    if !p.already_assigned && p.invoice_total != p.ledger_total && !accept_difference {
        return Err("请先确认带差额的指定关系".into());
    }

    let release_ids: HashSet<_> = p.releases.iter().map(|g| &g.id).collect();
    // Work on the transaction's local snapshot. Nothing is saved until all checks pass.
    for group in &mut s.groups {
        if release_ids.contains(&group.id) {
            group.status = "rejected".into();
        }
    }
    if p.already_assigned {
        return Ok(());
    }
    let difference = i128::from(p.ledger_total) - i128::from(p.invoice_total);
    let group = Group {
        id: uuid::Uuid::new_v4().to_string(),
        dimension: dimension.into(),
        invoice_ids: p.invoice_ids,
        ledger_ids: p.ledger_ids,
        reason: format!("人工按发票号码批量指定凭证。发票 {} 分，账套 {} 分，账套减发票 {difference:+} 分。释放冲突组 {} 个。",
            p.invoice_total, p.ledger_total, p.releases.len()),
        status: "confirmed".into(),
        origin: "manual_assignment".into(),
    };
    super::check(s, &group)?;
    s.groups.push(group);
    Ok(())
}

fn draft_copy(id: &str) -> Result<Review, String> {
    DRAFT
        .lock()
        .map_err(|e| e.to_string())?
        .as_ref()
        .filter(|s| s.id == id)
        .cloned()
        .ok_or_else(|| "预备核对已失效，请重新读取导入文件".into())
}

#[tauri::command]
pub async fn joint_assignment_read(path: String) -> Result<Vec<NumberColumn>, String> {
    tauri::async_runtime::spawn_blocking(move || read_columns(&path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn joint_assignment_prepare(
    invoice: String,
    income: Vec<String>,
    tax: Vec<String>,
) -> Result<Review, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let s = prepare_input(invoice, income, tax)?;
        *DRAFT.lock().map_err(|e| e.to_string())? = Some(s.clone());
        Ok(s)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::super::tests::{e, session};
    use super::*;

    fn invoice(id: &str, number: &str, cents: i64) -> super::super::Entry {
        let mut invoice = e(id, "invoice", cents, 6);
        invoice.voucher = number.into();
        invoice
    }

    #[test]
    fn income_assignment_locks_nonzero_tax_and_releases_its_wrong_group() {
        let mut zero = invoice("zero", "26322000000000000002", 200);
        zero.tax = 0;
        let mut tax = e("tax-target", "tax", 6, 0);
        tax.voucher = "target".into();
        let mut s = session(vec![
            invoice("i1", "26322000000000000001", 100),
            zero,
            invoice("remaining", "26322000000000000003", 150),
            e("target", "income", 300, 0),
            tax,
            e("wrong-tax", "tax", 6, 0),
        ]);
        s.groups.push(Group {
            id: "wrong".into(),
            dimension: "tax".into(),
            origin: "local_auto".into(),
            reason: "同额错配".into(),
            status: "confirmed".into(),
            invoice_ids: vec!["i1".into()],
            ledger_ids: vec!["wrong-tax".into()],
        });
        let selection = Selection {
            dimension: "income".into(),
            numbers: vec!["26322000000000000001".into(), "26322000000000000002".into()],
            ledger_ids: vec!["target".into()],
        };
        let p = preview_assignment(&s, &selection).unwrap();
        let tax = p.tax.as_ref().unwrap();
        assert_eq!(tax.ledger_ids, ["tax-target"]);
        assert_eq!(tax.invoice_ids, ["i1"]);
        assert_eq!(tax.zero_tax, 1);
        assert_eq!(tax.releases.len(), 1);
        assert_eq!(
            apply_preview(&mut s, "income", p, true, false, false).unwrap(),
            ["income", "tax"]
        );
        super::super::rerun_local(&mut s);
        assert!(s.groups.iter().any(|g| g.dimension == "tax"
            && g.origin == "manual_assignment"
            && g.ledger_ids == ["tax-target"]));
        assert!(s.groups.iter().any(|g| g.dimension == "income"
            && g.origin == "manual_assignment"
            && g.invoice_ids.len() == 2));
        let p = preview_assignment(&s, &selection).unwrap();
        assert!(p.primary.already_assigned && p.tax.unwrap().already_assigned);
    }

    #[test]
    fn tax_link_requires_unique_target_and_explicit_consent_for_difference() {
        let mut tax = e("tax-target", "tax", 7, 0);
        tax.voucher = "target".into();
        let mut s = session(vec![
            invoice("i1", "26322000000000000001", 100),
            e("target", "income", 100, 0),
            tax.clone(),
        ]);
        let selection = Selection {
            dimension: "income".into(),
            numbers: vec!["26322000000000000001".into()],
            ledger_ids: vec!["target".into()],
        };
        let p = preview_assignment(&s, &selection).unwrap();
        assert!(apply_preview(&mut s.clone(), "income", p, true, false, false).is_err());
        let p = preview_assignment(&s, &selection).unwrap();
        assert!(apply_preview(&mut s.clone(), "income", p, true, false, true).is_ok());
        tax.id = "other-tax".into();
        tax.file = "other-worksheet.xlsx".into();
        s.entries.push(tax);
        let p = preview_assignment(&s, &selection).unwrap();
        assert!(p.tax.is_none());
        assert!(p.tax_note.unwrap().contains("多张同号"));
        assert_eq!(
            apply_preview(&mut s, "income", p, false, false, false).unwrap(),
            ["income"]
        );
    }

    #[test]
    fn releases_complete_groups_and_rematches_the_rest_without_stealing_the_assignment() {
        let mut s = session(vec![
            invoice("i1", "26322000000000000001", 100),
            invoice("i2", "26322000000000000002", 200),
            invoice("i3", "26322000000000000003", 150),
            invoice("i4", "26322000000000000004", 25),
            invoice("i5", "26322000000000000005", 25),
            e("target", "income", 300, 0),
            e("other", "income", 150, 0),
            e("intact", "income", 25, 0),
            e("tax", "tax", 6, 0),
        ]);
        let old = |id: &str, dim: &str, origin: &str, invoices: &[&str], ledger: &str| Group {
            id: id.into(),
            dimension: dim.into(),
            origin: origin.into(),
            reason: "existing".into(),
            status: "confirmed".into(),
            invoice_ids: invoices.iter().map(|s| s.to_string()).collect(),
            ledger_ids: vec![ledger.into()],
        };
        s.groups = vec![
            old("wrong", "income", "local_auto", &["i1", "i4"], "other"),
            old("tax-group", "tax", "local_auto", &["i1"], "tax"),
            old("untouched", "income", "manual", &["i5"], "intact"),
        ];
        // Only records from the selected voucher and selected invoices are checked for conflicts.
        let selection = Selection {
            dimension: "income".into(),
            numbers: vec![
                "26322000000000000001".into(),
                "26322000000000000002".into(),
                "26322000000000000001".into(),
            ],
            ledger_ids: vec!["target".into()],
        };
        let p = preview(&s, &selection).unwrap();
        assert_eq!(p.invoice_ids.len(), 2);
        assert_eq!(
            p.releases.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(),
            ["wrong"]
        );
        apply_assignment(&mut s, "income", p, false, false).unwrap();
        local_rules::apply_dimensions(&mut s, &["income"], false);
        assert!(s
            .groups
            .iter()
            .any(|g| g.id == "wrong" && g.status == "rejected"));
        assert!(s
            .groups
            .iter()
            .any(|g| g.id == "tax-group" && g.status == "confirmed"));
        assert!(s.groups.iter().any(|g| g.ledger_ids == ["other"]
            && g.invoice_ids == ["i3"]
            && g.status == "confirmed"));
        let p = preview(&s, &selection).unwrap();
        assert!(p.already_assigned && p.releases.is_empty());
        super::super::rerun_local(&mut s);
        assert!(s
            .groups
            .iter()
            .any(|g| g.origin == "manual_assignment" && g.invoice_ids == ["i1", "i2"]));
    }

    #[test]
    fn requires_explicit_replacement_and_acceptance_of_difference() {
        let mut s = session(vec![
            invoice("i1", "26322000000000000001", 100),
            e("target", "income", 101, 0),
            e("old", "income", 100, 0),
        ]);
        s.groups.push(Group {
            id: "locked".into(),
            dimension: "income".into(),
            origin: "manual".into(),
            reason: "approved".into(),
            status: "confirmed".into(),
            invoice_ids: vec!["i1".into()],
            ledger_ids: vec!["old".into()],
        });
        let selection = Selection {
            dimension: "income".into(),
            numbers: vec!["26322000000000000001".into()],
            ledger_ids: vec!["target".into()],
        };
        let p = preview(&s, &selection).unwrap();
        assert!(p.replaces_confirmed);
        assert!(apply_assignment(&mut s, "income", p, false, true).is_err());
        let p = preview(&s, &selection).unwrap();
        assert!(apply_assignment(&mut s, "income", p, true, false).is_err());
        assert_eq!(s.groups[0].status, "confirmed");
        let p = preview(&s, &selection).unwrap();
        apply_assignment(&mut s, "income", p, true, true).unwrap();
        assert!(s.groups[1].reason.contains("+1 分"));
        assert!(super::super::check(&s, &s.groups[1]).is_ok());
    }

    #[test]
    #[ignore = "opt-in local Excel input, without network or database"]
    fn reads_user_excel_number_column() {
        let path =
            std::env::var("INVOICE_ASSIGNMENT_FIXTURE").expect("set INVOICE_ASSIGNMENT_FIXTURE");
        let columns = read_columns(&path).unwrap();
        assert_eq!(columns.len(), 1);
        assert!(columns[0].invalid_rows.is_empty());
        assert!(!columns[0].numbers.is_empty());
        println!("Recognized invoice numbers: {}", columns[0].numbers.len());
    }
}

#[tauri::command]
pub fn joint_assignment_preview(
    id: String,
    draft: bool,
    selection: Selection,
) -> Result<serde_json::Value, String> {
    let _guard = STORE.lock().map_err(|e| e.to_string())?;
    let s = if draft {
        draft_copy(&id)?
    } else {
        load(&conn()?, &id)?
    };
    let result = preview_assignment(&s, &selection)?;
    Ok(serde_json::json!({ "token": token(&result)?, "result": result }))
}

#[tauri::command]
pub async fn joint_assignment_commit(
    id: String,
    draft: bool,
    selection: Selection,
    preview_token: String,
    allow_replace: bool,
    accept_difference: bool,
    sync_tax: Option<bool>,
) -> Result<Review, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = STORE.lock().map_err(|e| e.to_string())?;
        let mut c = conn()?;
        let tx = c.transaction().map_err(|e| e.to_string())?;
        let mut s = if draft {
            draft_copy(&id)?
        } else {
            load(&tx, &id)?
        };
        let result = preview_assignment(&s, &selection)?;
        if token(&result)? != preview_token {
            return Err("核对结果已变动，请重新预览后确认".into());
        }
        let changed = apply_preview(
            &mut s,
            &selection.dimension,
            result,
            sync_tax.unwrap_or(false),
            allow_replace,
            accept_difference,
        )?;
        if !changed.is_empty() {
            // Rebuild learned rules after revoking any previously accepted source groups.
            save(&tx, &s)?;
            learning::replay(&tx)?;
            s.learned_rules = learning::active_rules(&tx, &s)?;
            if draft {
                local_rules::apply(&mut s);
            } else {
                local_rules::apply_dimensions(&mut s, &changed, false);
            }
            save(&tx, &s)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        if draft {
            let mut slot = DRAFT.lock().map_err(|e| e.to_string())?;
            if slot.as_ref().is_some_and(|s| s.id == id) {
                *slot = None;
            }
        }
        Ok(s)
    })
    .await
    .map_err(|e| e.to_string())?
}

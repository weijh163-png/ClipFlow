//! Read-only evidence snapshots. Coordinates are Excel coordinates, not filtered indices.
use calamine::{open_workbook_auto, Reader};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RowEvidence {
    pub sheet: String,
    pub row: usize,
    pub column_start: usize,
    pub headers: Vec<String>,
    pub cells: Vec<String>,
    pub direction_basis: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SheetSnapshot {
    pub name: String,
    pub row_start: usize,
    pub column_start: usize,
    pub rows: Vec<Vec<String>>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkbookSnapshot {
    pub filename: String,
    pub sha256: String,
    pub sheets: Vec<SheetSnapshot>,
}
pub fn read(path: &str) -> Result<WorkbookSnapshot, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() > 100_000_000 {
        return Err("原表超过100MB，请分批导入".into());
    }
    let mut sheets = vec![];
    if let Ok(mut wb) = open_workbook_auto(path) {
        for name in wb.sheet_names().to_vec() {
            let range = wb
                .worksheet_range(&name)
                .map_err(|e| format!("原表[{name}]读取失败：{e}"))?;
            let (r, c) = range.start().unwrap_or((0, 0));
            if range.height() > 100_000
                || range.get_size().0.saturating_mul(range.get_size().1) > 2_000_000
            {
                return Err("原表过大，请分批导入；不会截断记录".into());
            }
            sheets.push(SheetSnapshot {
                name,
                row_start: r as usize + 1,
                column_start: c as usize + 1,
                rows: range
                    .rows()
                    .map(|r| r.iter().map(ToString::to_string).collect())
                    .collect(),
            });
        }
    } else {
        let rows = super::load_text(path)?;
        if rows.len() > 100_000 {
            return Err("文本流水超过100000行".into());
        }
        sheets.push(SheetSnapshot {
            name: "文本流水".into(),
            row_start: 1,
            column_start: 1,
            rows,
        });
    }
    Ok(WorkbookSnapshot {
        filename: std::path::Path::new(path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        sha256: format!("{:x}", Sha256::digest(&bytes)),
        sheets,
    })
}

use crate::xlsx_export::{write_amount, write_number, write_text, zip_workbook};
use serde::Deserialize;
use std::fmt::Write as _;

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const STYLES: &str = include_str!("bank_balance_styles.xml");

// Style indices refer to the approved double-column workbook's styles.
const TITLE: u8 = 7;
const DATE: u8 = 9;
const UNIT: u8 = 10;
const PANEL: u8 = 13;
const BOOK_SECTION: u8 = 17;
const BANK_SECTION: u8 = 34;
const COLUMN_HEADERS: [u8; 3] = [22, 23, 24];
const DETAIL: [u8; 3] = [5, 25, 4];
const SHADED_DETAIL: [u8; 3] = [26, 27, 28];
const LAST_DETAIL: [u8; 3] = [29, 30, 31];
const FOOTER_RULE: u8 = 42;
const PREPARED_BY: u8 = 45;
const REVIEWED_BY: u8 = 46;
const PREPARED_DATE: u8 = 47;

#[derive(Deserialize)]
pub struct BalanceEntry {
    direction: String,
    summary: String,
    amount: f64,
}

fn split_entries(entries: &[BalanceEntry]) -> Result<[Vec<&BalanceEntry>; 2], String> {
    let mut sections = [Vec::new(), Vec::new()];
    for entry in entries {
        if !entry.amount.is_finite() || (entry.amount * 100.0).abs() >= i64::MAX as f64 {
            return Err("未达账项存在超出 Excel 导出范围的金额".into());
        }
        let index = match entry.direction.as_str() {
            "in" => 0,
            "out" => 1,
            _ => return Err("未达账项存在无法识别的收付方向".into()),
        };
        sections[index].push(entry);
    }
    Ok(sections)
}

fn row(xml: &mut String, index: usize, height: u16) {
    let _ = write!(xml, r#"<row r="{index}" ht="{height}" customHeight="1">"#);
}

fn band(xml: &mut String, row: usize, start: usize, end: usize, style: u8, text: &str) {
    write_text(xml, start, row, style, text);
    for col in start + 1..=end {
        write_text(xml, col, row, style, "");
    }
}

fn section(
    xml: &mut String,
    merges: &mut Vec<String>,
    heading: usize,
    bank: &[&BalanceEntry],
    book: &[&BalanceEntry],
    receipt: bool,
) {
    let (left, right) = if receipt {
        ("银行已收、企业未收", "企业已收、银行未收")
    } else {
        ("银行已付、企业未付", "企业已付、银行未付")
    };
    row(xml, heading, 21);
    band(xml, heading, 1, 3, BOOK_SECTION, left);
    band(xml, heading, 5, 7, BANK_SECTION, right);
    merges.extend([
        format!("A{heading}:C{heading}"),
        format!("E{heading}:G{heading}"),
    ]);
    xml.push_str("</row>");

    row(xml, heading + 1, 19);
    for start in [1, 5] {
        for (offset, (text, style)) in ["序号", "摘要", "金额（元）"]
            .into_iter()
            .zip(COLUMN_HEADERS)
            .enumerate()
        {
            write_text(xml, start + offset, heading + 1, style, text);
        }
    }
    xml.push_str("</row>");

    for index in 0..bank.len().max(book.len()) {
        let left = bank.get(index).copied();
        let right = book.get(index).copied();
        let width = left
            .into_iter()
            .chain(right)
            .map(|entry| {
                entry
                    .summary
                    .chars()
                    .map(|ch| if ch.is_ascii() { 1 } else { 2 })
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(0);
        let height = (width.div_ceil(54).max(1) * 12 + 6).min(408) as u16;
        let index_in_sheet = heading + 2 + index;
        row(xml, index_in_sheet, height);
        for (start, entry, count) in [(1, left, bank.len()), (5, right, book.len())] {
            if let Some(entry) = entry {
                let [seq, summary, amount] = if index + 1 == count {
                    LAST_DETAIL
                } else if index % 2 == 1 {
                    SHADED_DETAIL
                } else {
                    DETAIL
                };
                write_number(xml, start, index_in_sheet, seq, index + 1);
                write_text(xml, start + 1, index_in_sheet, summary, &entry.summary);
                write_amount(
                    xml,
                    start + 2,
                    index_in_sheet,
                    amount,
                    (entry.amount * 100.0).round() as i128,
                );
            }
        }
        xml.push_str("</row>");
    }
}

fn worksheet(date: &str, bank: &[BalanceEntry], book: &[BalanceEntry]) -> Result<String, String> {
    let [bank_received, bank_paid] = split_entries(bank)?;
    let [book_received, book_paid] = split_entries(book)?;
    let paid_heading = 9 + bank_received.len().max(book_received.len()).max(5);
    let footer = paid_heading + 4 + bank_paid.len().max(book_paid.len());
    if footer > 1_048_576 {
        return Err("未达账项超出单个 Excel 工作表的行数上限".into());
    }
    let mut xml = format!(
        r#"<worksheet xmlns="{NS}"><sheetPr><pageSetUpPr fitToPage="1"/></sheetPr>
<sheetViews><sheetView showGridLines="0" workbookViewId="0"/></sheetViews>
<sheetFormatPr defaultRowHeight="18"/><cols>"#
    );
    for (index, width) in [6.75, 52.63, 14.75, 2.75, 6.75, 52.63, 14.75]
        .into_iter()
        .enumerate()
    {
        let col = index + 1;
        let _ = write!(
            xml,
            r#"<col min="{col}" max="{col}" width="{width}" customWidth="1"/>"#
        );
    }
    xml.push_str("</cols><sheetData>");
    row(&mut xml, 1, 9);
    xml.push_str("</row>");
    row(&mut xml, 2, 31);
    band(&mut xml, 2, 1, 7, TITLE, "银行余额调节表");
    xml.push_str("</row>");
    row(&mut xml, 3, 22);
    band(&mut xml, 3, 1, 3, DATE, &format!("日期  {date}"));
    band(&mut xml, 3, 5, 7, UNIT, "单位名称  ____________________");
    xml.push_str("</row>");
    row(&mut xml, 4, 6);
    xml.push_str("</row>");
    row(&mut xml, 5, 25);
    band(&mut xml, 5, 1, 3, PANEL, "企业日记账未达账项");
    band(&mut xml, 5, 5, 7, PANEL, "银行对账单未达账项");
    xml.push_str("</row>");
    let mut merges = ["A2:G2", "A3:C3", "E3:G3", "A5:C5", "E5:G5"]
        .map(String::from)
        .to_vec();
    section(
        &mut xml,
        &mut merges,
        6,
        &bank_received,
        &book_received,
        true,
    );
    row(&mut xml, paid_heading - 1, 7);
    xml.push_str("</row>");
    section(
        &mut xml,
        &mut merges,
        paid_heading,
        &bank_paid,
        &book_paid,
        false,
    );

    row(&mut xml, footer - 1, 8);
    band(&mut xml, footer - 1, 1, 7, FOOTER_RULE, "");
    xml.push_str("</row>");
    row(&mut xml, footer, 21);
    band(
        &mut xml,
        footer,
        1,
        2,
        PREPARED_BY,
        "制表人  ______________",
    );
    band(
        &mut xml,
        footer,
        3,
        5,
        REVIEWED_BY,
        "复核人  ______________",
    );
    band(
        &mut xml,
        footer,
        6,
        7,
        PREPARED_DATE,
        &format!("制表日期  {date}"),
    );
    merges.extend([
        format!("A{footer}:B{footer}"),
        format!("C{footer}:E{footer}"),
        format!("F{footer}:G{footer}"),
    ]);
    let _ = write!(
        xml,
        r#"</row></sheetData><mergeCells count="{}">"#,
        merges.len()
    );
    for range in merges {
        let _ = write!(xml, r#"<mergeCell ref="{range}"/>"#);
    }
    xml.push_str(r#"</mergeCells><pageMargins left="0.31" right="0.31" top="0.31" bottom="0.31" header="0" footer="0"/><pageSetup paperSize="9" orientation="landscape" fitToWidth="1" fitToHeight="0"/></worksheet>"#);
    Ok(xml)
}

fn workbook(date: &str, bank: &[BalanceEntry], book: &[BalanceEntry]) -> Result<Vec<u8>, String> {
    zip_workbook([
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
</Types>"#.into()),
        ("_rels/.rels", format!(r#"<Relationships xmlns="{PACKAGE_REL}"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#)),
        ("xl/workbook.xml", format!(r#"<workbook xmlns="{NS}" xmlns:r="{REL}"><bookViews><workbookView/></bookViews><sheets><sheet name="银行余额调节表" sheetId="1" r:id="rId1"/></sheets></workbook>"#)),
        ("xl/_rels/workbook.xml.rels", format!(r#"<Relationships xmlns="{PACKAGE_REL}"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{REL}/styles" Target="styles.xml"/></Relationships>"#)),
        ("xl/styles.xml", STYLES.into()),
        ("xl/worksheets/sheet1.xml", worksheet(date, bank, book)?),
    ])
}

#[tauri::command]
pub async fn bank_balance_workbook(
    date: String,
    bank: Vec<BalanceEntry>,
    book: Vec<BalanceEntry>,
) -> Result<tauri::ipc::Response, String> {
    tauri::async_runtime::spawn_blocking(move || {
        workbook(&date, &bank, &book).map(tauri::ipc::Response::new)
    })
    .await
    .map_err(|error| format!("生成 Excel 工作簿失败：{error}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use calamine::{Data, Reader, Xlsx};
    use std::io::Cursor;

    #[test]
    fn exports_both_sides_with_aligned_sections_and_numeric_amounts() {
        let entry = |direction: &str, summary: &str, amount| BalanceEntry {
            direction: direction.into(),
            summary: summary.into(),
            amount,
        };
        let mut bank: Vec<_> = (0..6)
            .map(|_| entry("in", "甲 & 乙 · 7月水电费", 400.25))
            .collect();
        bank.push(entry("out", "货款", -999.01));
        let book = [entry("out", "=2026", 12.34)];
        let mut xlsx: Xlsx<_> =
            Xlsx::new(Cursor::new(workbook("2026-12-01", &bank, &book).unwrap())).unwrap();
        let sheet = xlsx.worksheet_range("银行余额调节表").unwrap();
        assert_eq!(
            sheet.get_value((4, 0)),
            Some(&Data::String("企业日记账未达账项".into()))
        );
        assert_eq!(
            sheet.get_value((4, 4)),
            Some(&Data::String("银行对账单未达账项".into()))
        );
        assert_eq!(
            sheet.get_value((12, 1)),
            Some(&Data::String("甲 & 乙 · 7月水电费".into()))
        );
        assert_eq!(sheet.get_value((12, 2)), Some(&Data::Float(400.25)));
        assert_eq!(sheet.get_value((16, 2)), Some(&Data::Float(-999.01)));
        assert_eq!(
            sheet.get_value((16, 5)),
            Some(&Data::String("=2026".into()))
        );
        assert_eq!(sheet.get_value((16, 6)), Some(&Data::Float(12.34)));
    }
}

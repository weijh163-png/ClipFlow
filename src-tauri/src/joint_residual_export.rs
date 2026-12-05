//! Excel export for the two residual lists already ordered by the review screen.
use crate::joint_reconciliation::Entry;
use crate::xlsx_export::{cell_ref, write_amount, write_number, write_text, zip_workbook};
use std::fmt::Write as _;

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const MAX_ROWS: usize = 1_048_576;
const MAX_COLS: usize = 16_384;
const DETAIL_WIDTHS: [u16; 8] = [23, 13, 34, 20, 15, 21, 13, 9];

const HEADER: u8 = 1;
const TEXT: u8 = 2;
const AMOUNT: u8 = 3;
const GROUP: u8 = 4;
const SUBTOTAL: u8 = 5;

const STYLES: &str = r##"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<numFmts count="1"><numFmt numFmtId="164" formatCode="#,##0.00;-#,##0.00;0.00"/></numFmts>
<fonts count="3">
<font><sz val="11"/><name val="Microsoft YaHei"/></font>
<font><b/><sz val="11"/><color rgb="FFFFFFFF"/><name val="Microsoft YaHei"/></font>
<font><b/><sz val="11"/><color rgb="FF17314F"/><name val="Microsoft YaHei"/></font>
</fonts>
<fills count="4"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>
<fill><patternFill patternType="solid"><fgColor rgb="FF304F68"/><bgColor indexed="64"/></patternFill></fill>
<fill><patternFill patternType="solid"><fgColor rgb="FFE7EFF3"/><bgColor indexed="64"/></patternFill></fill></fills>
<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="6">
<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
<xf numFmtId="0" fontId="1" fillId="2" borderId="0" xfId="0" applyFont="1" applyFill="1" applyAlignment="1"><alignment vertical="center"/></xf>
<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0" applyAlignment="1"><alignment vertical="top" wrapText="1"/></xf>
<xf numFmtId="164" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1" applyAlignment="1"><alignment vertical="top"/></xf>
<xf numFmtId="0" fontId="2" fillId="3" borderId="0" xfId="0" applyFont="1" applyFill="1" applyAlignment="1"><alignment vertical="center"/></xf>
<xf numFmtId="164" fontId="2" fillId="3" borderId="0" xfId="0" applyFont="1" applyFill="1" applyNumberFormat="1" applyAlignment="1"><alignment vertical="center"/></xf>
</cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>
</styleSheet>"##;

fn start_sheet(widths: impl IntoIterator<Item = u16>, frozen_rows: usize) -> String {
    let first = frozen_rows + 1;
    let mut xml = format!(
        r#"<worksheet xmlns="{NS}"><sheetViews><sheetView workbookViewId="0" zoomScale="85"><pane ySplit="{frozen_rows}" topLeftCell="A{first}" activePane="bottomLeft" state="frozen"/><selection pane="bottomLeft" activeCell="A{first}" sqref="A{first}"/></sheetView></sheetViews><sheetFormatPr defaultRowHeight="18"/><cols>"#
    );
    for (index, width) in widths.into_iter().enumerate() {
        let col = index + 1;
        let _ = write!(
            xml,
            r#"<col min="{col}" max="{col}" width="{width}" customWidth="1"/>"#
        );
    }
    xml.push_str("</cols><sheetData>");
    xml
}

fn start_row(xml: &mut String, row: usize) {
    let _ = write!(xml, r#"<row r="{row}">"#);
}

fn write_headers(xml: &mut String, row: usize, first_col: usize, headers: &[&str]) {
    for (i, text) in headers.iter().enumerate() {
        write_text(xml, first_col + i, row, HEADER, text);
    }
}

fn write_detail(xml: &mut String, row: usize, col: usize, entry: &Entry, cents: i64) {
    for (offset, text) in [&entry.voucher, &entry.date, &entry.summary, &entry.party]
        .into_iter()
        .enumerate()
    {
        write_text(xml, col + offset, row, TEXT, text);
    }
    write_amount(xml, col + 4, row, AMOUNT, cents.into());
    write_text(xml, col + 5, row, TEXT, &entry.file);
    write_text(xml, col + 6, row, TEXT, &entry.sheet);
    write_number(xml, col + 7, row, 0, entry.row);
}

enum LedgerRow<'a> {
    Group(&'a [Entry]),
    Detail(&'a Entry),
}

fn residual_sheet(dimension: &str, groups: &[Vec<Entry>], invoices: &[Entry]) -> String {
    let is_tax = dimension == "tax";
    let (title, amount, invoice_amount) = if is_tax {
        ("销项税核对剩余明细", "销项税额", "发票税额")
    } else {
        ("收入核对剩余明细", "收入金额", "不含税金额")
    };
    let ledger: Vec<_> = groups
        .iter()
        .filter(|g| !g.is_empty())
        .flat_map(|group| {
            std::iter::once(LedgerRow::Group(group.as_slice()))
                .chain(group.iter().map(LedgerRow::Detail))
        })
        .collect();
    let mut xml = start_sheet(DETAIL_WIDTHS.into_iter().chain([4]).chain(DETAIL_WIDTHS), 3);
    start_row(&mut xml, 1);
    write_text(&mut xml, 1, 1, HEADER, title);
    xml.push_str("</row>");
    start_row(&mut xml, 2);
    write_text(
        &mut xml,
        1,
        2,
        HEADER,
        &format!(
            "账有票未对应 · {}笔",
            groups.iter().map(Vec::len).sum::<usize>()
        ),
    );
    write_text(
        &mut xml,
        10,
        2,
        HEADER,
        &format!("票有账未对应 · {}张", invoices.len()),
    );
    xml.push_str("</row>");
    start_row(&mut xml, 3);
    write_headers(
        &mut xml,
        3,
        1,
        &[
            "凭证号",
            "日期",
            "摘要",
            "客商",
            amount,
            "来源文件",
            "工作表",
            "原行号",
        ],
    );
    write_headers(
        &mut xml,
        3,
        10,
        &[
            "发票号",
            "开票日期",
            "发票摘要",
            "发票抬头",
            invoice_amount,
            "来源文件",
            "工作表",
            "原行号",
        ],
    );
    xml.push_str("</row>");

    for index in 0..ledger.len().max(invoices.len()) {
        let row = index + 4;
        start_row(&mut xml, row);
        match ledger.get(index) {
            Some(LedgerRow::Group(group)) => {
                let first = &group[0];
                let voucher = if first.voucher.is_empty() {
                    "无凭证号"
                } else {
                    &first.voucher
                };
                let month = first.date.get(..7).unwrap_or(&first.date);
                write_text(&mut xml, 1, row, GROUP, voucher);
                write_text(&mut xml, 2, row, GROUP, month);
                write_text(
                    &mut xml,
                    3,
                    row,
                    GROUP,
                    &format!("凭证小计 · {}笔", group.len()),
                );
                write_text(&mut xml, 4, row, GROUP, "");
                write_amount(
                    &mut xml,
                    5,
                    row,
                    SUBTOTAL,
                    group.iter().map(|e| i128::from(e.cents)).sum(),
                );
                write_text(&mut xml, 6, row, GROUP, &first.file);
                write_text(&mut xml, 7, row, GROUP, &first.sheet);
                write_text(&mut xml, 8, row, GROUP, "");
            }
            Some(LedgerRow::Detail(e)) => write_detail(&mut xml, row, 1, e, e.cents),
            None => {}
        }
        if let Some(invoice) = invoices.get(index) {
            write_detail(
                &mut xml,
                row,
                10,
                invoice,
                if is_tax { invoice.tax } else { invoice.cents },
            );
        }
        xml.push_str("</row>");
    }
    xml.push_str(r#"</sheetData><mergeCells count="3"><mergeCell ref="A1:Q1"/><mergeCell ref="A2:H2"/><mergeCell ref="J2:Q2"/></mergeCells></worksheet>"#);
    xml
}

fn source_sheet(groups: &[Vec<Entry>], invoices: &[Entry], raw_columns: usize) -> String {
    let headers = [
        "方向",
        "凭证号 / 发票号",
        "来源文件",
        "工作表",
        "原行号",
        "原始借方",
        "原始贷方",
    ];
    let mut xml = start_sheet(
        [10, 23, 30, 18, 10, 15, 15]
            .into_iter()
            .chain(std::iter::repeat(19).take(raw_columns)),
        1,
    );
    start_row(&mut xml, 1);
    write_headers(&mut xml, 1, 1, &headers);
    for column in 0..raw_columns {
        write_text(
            &mut xml,
            headers.len() + column + 1,
            1,
            HEADER,
            &format!("原表第{}列", column + 1),
        );
    }
    xml.push_str("</row>");
    let ordered = groups
        .iter()
        .flatten()
        .map(|entry| ("账套", entry))
        .chain(invoices.iter().map(|entry| ("发票", entry)));
    let mut last_row = 1;
    for (index, (side, e)) in ordered.enumerate() {
        let row = index + 2;
        last_row = row;
        start_row(&mut xml, row);
        for (offset, text) in [side, &e.voucher, &e.file, &e.sheet]
            .into_iter()
            .enumerate()
        {
            write_text(&mut xml, offset + 1, row, TEXT, text);
        }
        write_number(&mut xml, 5, row, 0, e.row);
        write_amount(&mut xml, 6, row, AMOUNT, e.debit.into());
        write_amount(&mut xml, 7, row, AMOUNT, e.credit.into());
        for (offset, cell) in e.cells.iter().enumerate() {
            write_text(&mut xml, headers.len() + offset + 1, row, TEXT, cell);
        }
        xml.push_str("</row>");
    }
    let end = cell_ref(headers.len() + raw_columns, last_row);
    let _ = write!(
        xml,
        r#"</sheetData><autoFilter ref="A1:{end}"/></worksheet>"#
    );
    xml
}

fn build_workbook(
    dimension: &str,
    groups: &[Vec<Entry>],
    invoices: &[Entry],
) -> Result<Vec<u8>, String> {
    if !matches!(dimension, "income" | "tax") {
        return Err("未知的核对维度".into());
    }
    let ledger_count = groups.iter().map(Vec::len).sum::<usize>();
    let raw_columns = groups
        .iter()
        .flatten()
        .chain(invoices)
        .map(|e| e.cells.len())
        .max()
        .unwrap_or(0);
    if (ledger_count + groups.len()).max(invoices.len()) + 3 > MAX_ROWS
        || ledger_count + invoices.len() + 1 > MAX_ROWS
        || raw_columns + 7 > MAX_COLS
    {
        return Err("剩余记录超出单个 Excel 工作表的行数或列数上限".into());
    }

    let parts = [
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
<Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
</Types>"#.into()),
        ("_rels/.rels", format!(r#"<Relationships xmlns="{PACKAGE_REL}"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#)),
        ("xl/workbook.xml", format!(r#"<workbook xmlns="{NS}" xmlns:r="{REL}"><bookViews><workbookView/></bookViews><sheets><sheet name="剩余明细" sheetId="1" r:id="rId1"/><sheet name="原行" sheetId="2" r:id="rId2"/></sheets></workbook>"#)),
        ("xl/_rels/workbook.xml.rels", format!(r#"<Relationships xmlns="{PACKAGE_REL}"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{REL}/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="{REL}/styles" Target="styles.xml"/></Relationships>"#)),
        ("xl/styles.xml", STYLES.into()),
        ("xl/worksheets/sheet1.xml", residual_sheet(dimension, groups, invoices)),
        ("xl/worksheets/sheet2.xml", source_sheet(groups, invoices, raw_columns)),
    ];
    zip_workbook(parts)
}

#[tauri::command]
pub async fn joint_residual_workbook(
    dimension: String,
    ledger_groups: Vec<Vec<Entry>>,
    invoices: Vec<Entry>,
) -> Result<tauri::ipc::Response, String> {
    tauri::async_runtime::spawn_blocking(move || {
        build_workbook(&dimension, &ledger_groups, &invoices).map(tauri::ipc::Response::new)
    })
    .await
    .map_err(|error| format!("生成 Excel 工作簿失败：{error}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use calamine::{Data, Reader, Xlsx};
    use std::io::Cursor;

    fn entry(voucher: &str, row: usize, cents: i64) -> Entry {
        Entry {
            id: row.to_string(),
            side: String::new(),
            file: "账&票.xlsx".into(),
            sheet: "明细".into(),
            row,
            cells: vec!["00123".into(), "=7+7".into(), "原<值>".into()],
            date: "2026-11-17".into(),
            voucher: voucher.into(),
            party: "购方甲".into(),
            project: String::new(),
            period: String::new(),
            summary: "摘要：甲 & 乙\n补充内容".into(),
            cents,
            tax: -113_21,
            gross: cents - 113_21,
            debit: 0,
            credit: cents,
            account: String::new(),
            red_ref: String::new(),
            excluded: String::new(),
        }
    }

    #[test]
    fn exports_grouped_order_amount_dimension_and_original_text() {
        let invoice_number = "026322000009520609831";
        let groups = vec![
            vec![
                entry("记-0226", 319, 102_000),
                entry("记-0226", 320, -9_233),
            ],
            vec![entry("记-0099", 25, 100)],
        ];
        let invoices = [
            entry(invoice_number, 331, 996_000_00),
            entry("002", 90, 300),
        ];
        for (dimension, amount) in [("income", 996_000.0), ("tax", -113.21)] {
            let bytes = build_workbook(dimension, &groups, &invoices).unwrap();
            let mut workbook = Xlsx::new(Cursor::new(bytes)).unwrap();
            assert_eq!(workbook.sheet_names(), ["剩余明细", "原行"]);
            let detail = workbook.worksheet_range("剩余明细").unwrap();
            assert_eq!(detail[(3, 2)], Data::String("凭证小计 · 2笔".into()));
            assert_eq!(detail[(3, 4)], Data::Float(927.67));
            assert_eq!(detail[(4, 7)], Data::Float(319.0));
            assert_eq!(detail[(5, 4)], Data::Float(-92.33));
            assert_eq!(detail[(6, 0)], Data::String("记-0099".into()));
            assert_eq!(detail[(3, 9)], Data::String(invoice_number.into()));
            assert_eq!(detail[(3, 13)], Data::Float(amount));
            assert_eq!(detail[(4, 9)], Data::String("002".into()));
            let source = workbook.worksheet_range("原行").unwrap();
            assert_eq!(source.height(), 6);
            assert_eq!(source[(1, 7)], Data::String("00123".into()));
            assert_eq!(source[(1, 8)], Data::String("=7+7".into()));
            assert_eq!(source[(1, 9)], Data::String("原<值>".into()));
            assert_eq!(source[(4, 1)], Data::String(invoice_number.into()));
            assert_eq!(source[(4, 4)], Data::Float(331.0));
        }
    }
}

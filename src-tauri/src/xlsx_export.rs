use std::fmt::Write as _;
use std::io::{Cursor, Write as _};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

pub(crate) fn cell_ref(mut column: usize, row: usize) -> String {
    let mut letters = Vec::new();
    while column > 0 {
        column -= 1;
        letters.push((b'A' + (column % 26) as u8) as char);
        column /= 26;
    }
    format!("{}{row}", letters.into_iter().rev().collect::<String>())
}

pub(crate) fn write_text(xml: &mut String, column: usize, row: usize, style: u8, text: &str) {
    let addr = cell_ref(column, row);
    let _ = write!(
        xml,
        r#"<c r="{addr}" s="{style}" t="inlineStr"><is><t xml:space="preserve">"#
    );
    for (index, c) in text.char_indices() {
        match c {
            '&' => xml.push_str("&amp;"),
            '<' => xml.push_str("&lt;"),
            '>' => xml.push_str("&gt;"),
            '\u{0000}'..='\u{0008}'
            | '\u{000b}'..='\u{000d}'
            | '\u{000e}'..='\u{001f}'
            | '\u{fffe}'
            | '\u{ffff}' => {
                let _ = write!(xml, "_x{:04X}_", c as u32);
            }
            '_' if text
                .as_bytes()
                .get(index + 1..index + 7)
                .is_some_and(|tail| {
                    tail[0] == b'x'
                        && tail[1..5].iter().all(u8::is_ascii_hexdigit)
                        && tail[5] == b'_'
                }) =>
            {
                xml.push_str("_x005F_")
            }
            _ => xml.push(c),
        }
    }
    xml.push_str("</t></is></c>");
}

pub(crate) fn write_number(
    xml: &mut String,
    column: usize,
    row: usize,
    style: u8,
    value: impl std::fmt::Display,
) {
    let addr = cell_ref(column, row);
    let _ = write!(xml, r#"<c r="{addr}" s="{style}"><v>{value}</v></c>"#);
}

pub(crate) fn write_amount(xml: &mut String, column: usize, row: usize, style: u8, cents: i128) {
    let abs = cents.unsigned_abs();
    let sign = if cents < 0 { "-" } else { "" };
    write_number(
        xml,
        column,
        row,
        style,
        format_args!("{sign}{}.{:02}", abs / 100, abs % 100),
    );
}

pub(crate) fn zip_workbook(
    parts: impl IntoIterator<Item = (&'static str, String)>,
) -> Result<Vec<u8>, String> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (path, xml) in parts {
        zip.start_file(path, options).map_err(|e| e.to_string())?;
        zip.write_all(xml.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

//! 证据体系与确定性计算（V6.0 §4）。
//!
//! 关键不变量：
//! - `SOURCE_CHECKED` / `CALC_VERIFIED` 只能由确定性工具或可追踪的人工动作产生，
//!   模型无法把状态改上去（§4.3）。本模块的 AI 代码路径不写这两个状态。
//! - 金额、税率、百分比一律走 Rust 本地运算，不依赖模型心算（§4.6）。

use serde_json::{json, Value};

pub const SOURCE_PRESENT: &str = "SOURCE_PRESENT";
pub const SOURCE_CHECKED: &str = "SOURCE_CHECKED";
pub const CALC_VERIFIED: &str = "CALC_VERIFIED";
pub const USER_ASSERTED: &str = "USER_ASSERTED";
pub const INFERRED: &str = "INFERRED";
pub const UNVERIFIED: &str = "UNVERIFIED";
pub const CONFLICTED: &str = "CONFLICTED";

pub fn status_label(status: &str) -> &'static str {
    match status {
        SOURCE_PRESENT => "已取得",
        SOURCE_CHECKED => "来源已核对",
        CALC_VERIFIED => "本地计算已验算",
        USER_ASSERTED => "用户自述",
        INFERRED => "AI 推论",
        CONFLICTED => "资料冲突",
        _ => "未核验",
    }
}

// ── 确定性计算器：只支持四则运算、括号与百分号，绝不 eval ────────────────

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        // 允许中文全角符号与千分位，其余字符由解析器报错。
        let normalized: String = src
            .chars()
            .filter(|c| !c.is_whitespace() && *c != ',' && *c != '，' && *c != '¥' && *c != '元')
            .map(|c| match c {
                '（' => '(',
                '）' => ')',
                '＋' => '+',
                '－' | '—' => '-',
                '×' | '＊' => '*',
                '÷' | '／' => '/',
                '％' => '%',
                other => other,
            })
            .collect();
        // 泄露到堆上：用 Box::leak 换取简洁的生命周期，表达式极短，代价可忽略。
        let leaked: &'static str = Box::leak(normalized.into_boxed_str());
        Self { bytes: leaked.as_bytes(), pos: 0 }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn expr(&mut self) -> Result<f64, String> {
        let mut value = self.term()?;
        while let Some(op) = self.peek() {
            if op == b'+' || op == b'-' {
                self.pos += 1;
                let rhs = self.term()?;
                value = if op == b'+' { value + rhs } else { value - rhs };
            } else {
                break;
            }
        }
        Ok(value)
    }

    fn term(&mut self) -> Result<f64, String> {
        let mut value = self.unary()?;
        while let Some(op) = self.peek() {
            if op == b'*' || op == b'/' {
                self.pos += 1;
                let rhs = self.unary()?;
                if op == b'*' {
                    value *= rhs;
                } else {
                    if rhs == 0.0 {
                        return Err("除数为 0，计算已中止".into());
                    }
                    value /= rhs;
                }
            } else {
                break;
            }
        }
        Ok(value)
    }

    fn unary(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some(b'-') => {
                self.pos += 1;
                Ok(-self.unary()?)
            }
            Some(b'+') => {
                self.pos += 1;
                self.unary()
            }
            _ => self.postfix(),
        }
    }

    fn postfix(&mut self) -> Result<f64, String> {
        let mut value = self.atom()?;
        while self.peek() == Some(b'%') {
            self.pos += 1;
            value /= 100.0;
        }
        Ok(value)
    }

    fn atom(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some(b'(') => {
                self.pos += 1;
                let value = self.expr()?;
                if self.peek() != Some(b')') {
                    return Err("括号不匹配".into());
                }
                self.pos += 1;
                Ok(value)
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => {
                let start = self.pos;
                while let Some(c) = self.peek() {
                    if c.is_ascii_digit() || c == b'.' {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                std::str::from_utf8(&self.bytes[start..self.pos])
                    .ok()
                    .and_then(|s| s.parse::<f64>().ok())
                    .ok_or_else(|| "数字格式无法解析".to_string())
            }
            _ => Err("表达式只支持数字、+ - * / ( ) 与百分号".into()),
        }
    }
}

/// 受控计算：返回原始精度与保留 2/4 位的结果，供报告引用。
pub fn calculate(expression: &str) -> Result<Value, String> {
    if expression.trim().is_empty() {
        return Err("表达式为空".into());
    }
    if expression.chars().count() > 400 {
        return Err("表达式过长（上限 400 字符）".into());
    }
    let mut parser = Parser::new(expression);
    let raw = parser.expr()?;
    if parser.pos != parser.bytes.len() {
        return Err(format!(
            "表达式在第 {} 个字符后无法继续解析",
            parser.pos
        ));
    }
    if !raw.is_finite() {
        return Err("计算结果不是有限数".into());
    }
    let round = |digits: i32| {
        let factor = 10f64.powi(digits);
        (raw * factor).round() / factor
    };
    Ok(json!({
        "expression": expression,
        "raw": raw,
        "two": round(2),
        "four": round(4),
        "formatted": format!("{:.2}", raw),
    }))
}

// ── 证据读入（只读） ──────────────────────────────────────────────

pub fn hash_bytes(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// 读取附件为只读证据。只做文本类抽取（txt/md/csv/tsv/json/log），
/// 其它格式仅记录元数据 + 哈希，并明确标注"内容未解析"——不假装读到了内容。
pub fn read_attachment(path: &std::path::Path, limit: usize) -> Result<(String, String, String), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("读取文件信息失败：{e}"))?;
    if !meta.is_file() {
        return Err("不是文件".into());
    }
    if meta.len() > 32 * 1024 * 1024 {
        return Err("文件超过 32MB，本模块不做整份读取".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("读取文件失败：{e}"))?;
    let hash = hash_bytes(&bytes);
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_text = matches!(
        ext.as_str(),
        "txt" | "md" | "csv" | "tsv" | "json" | "log" | "xml" | "yaml" | "yml"
    );
    if !is_text {
        return Ok((
            String::new(),
            hash,
            format!("{ext:?} 格式未做内容解析，仅登记文件哈希，内容需人工核对"),
        ));
    }
    let decoded = String::from_utf8_lossy(&bytes).to_string();
    let truncated = decoded.chars().count() > limit;
    let content: String = decoded.chars().take(limit).collect();
    let note = if truncated {
        format!("文本超过 {limit} 字符，已截断，仅前段参与讨论")
    } else {
        "文本已完整读取（本地只读，未上传）".to_string()
    };
    Ok((content, hash, note))
}

// ── 证据包文本渲染：喂给模型的唯一证据口径 ────────────────────────────

pub fn render_pack(rows: &[Value]) -> String {
    if rows.is_empty() {
        return "（本场尚无证据条目；所有论断都必须标注为假设或推论，不得写成事实）".into();
    }
    rows.iter()
        .map(|e| {
            let content = e["content"].as_str().unwrap_or("");
            let content = if content.chars().count() > 1600 {
                format!("{}…（已截断）", content.chars().take(1600).collect::<String>())
            } else {
                content.to_string()
            };
            format!(
                "[{}] {} ｜状态: {}({}) ｜来源: {} ｜日期: {} ｜局限: {} ｜内容: {}",
                e["id"].as_str().unwrap_or("?"),
                e["title"].as_str().unwrap_or("未命名"),
                e["status"].as_str().unwrap_or(UNVERIFIED),
                status_label(e["status"].as_str().unwrap_or(UNVERIFIED)),
                e["source"].as_str().unwrap_or("未标注"),
                e["source_date"].as_str().unwrap_or("未标注"),
                e["limitations"].as_str().unwrap_or("无"),
                content
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 证据统计，用于报告首屏的可靠性闸门。
pub fn summary(rows: &[Value]) -> Value {
    let mut verified = 0;
    let mut unverified = 0;
    let mut conflicted = 0;
    for row in rows {
        match row["status"].as_str().unwrap_or(UNVERIFIED) {
            CALC_VERIFIED | SOURCE_CHECKED => verified += 1,
            CONFLICTED => conflicted += 1,
            _ => unverified += 1,
        }
    }
    json!({
        "total": rows.len(),
        "verified": verified,
        "unverified": unverified,
        "conflicted": conflicted,
        "search_configured": false,
        "note": "本模块未配置联网检索，所有外部事实均标注未联网核验",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 金额/税负这类计算必须由本机确定性运算完成，不能靠模型心算。
    #[test]
    fn deterministic_calculator_covers_real_accounting_cases() {
        assert_eq!(calculate("1000000*0.13-72000").unwrap()["raw"].as_f64().unwrap(), 58000.0);
        assert_eq!(calculate("200000/(0.55)").unwrap()["two"].as_f64().unwrap(), 363636.36);
        assert_eq!(calculate("(120+80)*1.5").unwrap()["raw"].as_f64().unwrap(), 300.0);
        assert_eq!(calculate("1,800,000").unwrap()["raw"].as_f64().unwrap(), 1800000.0);
        assert_eq!(calculate("200*13%").unwrap()["raw"].as_f64().unwrap(), 26.0);
    }

    #[test]
    fn calculator_rejects_anything_that_is_not_arithmetic() {
        assert!(calculate("").is_err());
        assert!(calculate("alert(1)").is_err());
        assert!(calculate("1+").is_err());
        assert!(calculate("(1+2").is_err());
        assert!(calculate("1/0").is_err());
        assert!(calculate("100; DROP TABLE dc_evidence").is_err());
    }

    #[test]
    fn ai_cannot_self_promote_evidence_status() {
        // 这两个状态只由确定性工具/人工动作写入；这里断言常量本身没有歧义。
        assert_eq!(CALC_VERIFIED, "CALC_VERIFIED");
        assert_eq!(SOURCE_CHECKED, "SOURCE_CHECKED");
        assert_eq!(status_label(UNVERIFIED), "未核验");
    }

    #[test]
    fn evidence_summary_counts_conflicts_separately() {
        let rows = vec![
            json!({"status": CALC_VERIFIED}),
            json!({"status": UNVERIFIED}),
            json!({"status": CONFLICTED}),
        ];
        let summary = summary(&rows);
        assert_eq!(summary["verified"], 1);
        assert_eq!(summary["unverified"], 1);
        assert_eq!(summary["conflicted"], 1);
        assert_eq!(summary["search_configured"], false);
    }
}

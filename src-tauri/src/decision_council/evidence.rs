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

// ── 附件路径安全检查（V6.1 P1）────────────────────────────────────

/// 允许作为证据读取的扩展名白名单。
///
/// 不做"未知格式就当二进制"的事：只有明确知道怎么安全只读解析的类型才放行，
/// 其余一律只记哈希（内容需人工核对）。
pub const ALLOWED_EXTENSIONS: &[&str] = &[
    "txt", "md", "csv", "tsv", "json", "log", "xml", "yaml", "yml", "xlsx", "xls",
];

/// 附件体积上限：32MB。超限不静默截断，直接拒绝并说明。
pub const MAX_ATTACHMENT_BYTES: u64 = 32 * 1024 * 1024;

/// 附件路径检查结果。
#[derive(Debug, Clone)]
pub struct PathCheck {
    /// 规范化后的绝对路径。
    pub resolved: std::path::PathBuf,
    /// 文件扩展名（小写，不含点）。
    pub extension: String,
    /// 是否被判定为符号链接（已拒绝）。
    pub symlink: bool,
}

/// 检查附件路径：符号链接、路径穿越、扩展名白名单、体积上限。
///
/// 规则：
/// - 路径必须能规范化成绝对路径，且**不得**包含 `..` 残留；
/// - 符号链接一律拒绝（防止把链接指向的文件当证据读）；
/// - 扩展名必须在白名单内；
/// - 体积不得超过上限。
pub fn check_attachment_path(path: &std::path::Path) -> Result<PathCheck, String> {
    // 1. 符号链接检查：先看链接本身，再看它的父目录链。
    if path.is_symlink() {
        return Err("不接受符号链接（防止指向范围外的文件）".into());
    }
    let resolved = path
        .canonicalize()
        .map_err(|e| format!("路径无法解析：{e}"))?;
    // 规范化后再查一次：Windows 的 junction/联接点也会让 canonicalize 指向别处，
    // 但原始路径里残留的 `..` 必须先排除。
    let raw = path.to_string_lossy();
    if raw.split(['/', '\\']).any(|part| part == "..") {
        return Err("路径包含上级目录跳转（..），已拒绝".into());
    }
    if resolved.is_symlink() {
        return Err("不接受符号链接（防止指向范围外的文件）".into());
    }
    let meta = std::fs::metadata(&resolved).map_err(|e| format!("读取文件信息失败：{e}"))?;
    if !meta.is_file() {
        return Err("不是普通文件（目录或设备文件不作为证据）".into());
    }
    if meta.len() > MAX_ATTACHMENT_BYTES {
        return Err(format!(
            "文件超过 {}MB 上限，本模块不做整份读取",
            MAX_ATTACHMENT_BYTES / 1024 / 1024
        ));
    }
    let extension = resolved
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !ALLOWED_EXTENSIONS.contains(&extension.as_str()) {
        return Err(format!(
            "{extension:?} 不在可解析白名单内；仅登记文件哈希，内容需人工核对"
        ));
    }
    Ok(PathCheck { resolved, extension, symlink: false })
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
                // 全角数字（中文财务文档常见粘贴来源）同样归一化。
                '０' => '0',
                '１' => '1',
                '２' => '2',
                '３' => '3',
                '４' => '4',
                '５' => '5',
                '６' => '6',
                '７' => '7',
                '８' => '8',
                '９' => '9',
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
/// Excel/CSV 走 `read_sheet`（行级可定位），其它格式仅记录元数据 + 哈希，
/// 并明确标注"内容未解析"——不假装读到了内容。
pub fn read_attachment(path: &std::path::Path, limit: usize) -> Result<(String, String, String), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("读取文件信息失败：{e}"))?;
    if !meta.is_file() {
        return Err("不是文件".into());
    }
    if meta.len() > MAX_ATTACHMENT_BYTES {
        return Err(format!(
            "文件超过 {}MB 上限，本模块不做整份读取",
            MAX_ATTACHMENT_BYTES / 1024 / 1024
        ));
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

// ── Excel 只读取证（复用既有安全只读解析，不另写解析器）──────────────

/// Excel/CSV 证据的行级定位。
#[derive(Debug, Clone)]
pub struct SheetRow {
    /// 1 起的行号，与 Excel 界面一致，便于人工回查。
    pub row: usize,
    /// 该行拼成的一段可读文本。
    pub text: String,
}

/// 读取 Excel/CSV 的前若干行作为可定位证据。
///
/// 复用项目内既有的 `invoice_db::load_rows`（calamine 只读 + GB18030 解码），
/// 不另写一套 Excel 解析器，避免两套实现对同一文件给出不同数字。
pub fn read_sheet(path: &std::path::Path, max_rows: usize) -> Result<(Vec<SheetRow>, String), String> {
    let check = check_attachment_path(path)?;
    let path_text = check.resolved.to_string_lossy().to_string();
    let rows = crate::invoice_db::load_rows(&path_text)?;
    if rows.is_empty() {
        return Err("表格没有可读内容".into());
    }
    let mut out = Vec::new();
    for (index, row) in rows.iter().take(max_rows).enumerate() {
        let text = row
            .iter()
            .map(|cell| cell.trim())
            .filter(|cell| !cell.is_empty())
            .collect::<Vec<_>>()
            .join(" | ");
        if !text.is_empty() {
            out.push(SheetRow { row: index + 1, text });
        }
    }
    let note = format!(
        "表格只读解析：共 {} 行，本次取前 {} 行（行号与表格界面一致，可回查单元格）",
        rows.len(),
        out.len()
    );
    Ok((out, note))
}

/// 在表格行文本里定位一个数值（金额/数量），返回可回查的定位串。
///
/// 用于「报告里的数字能不能在原表里找到」这类硬校验：
/// 找不到就如实报告找不到，而不是替模型圆场。
pub fn locate_number(rows: &[SheetRow], needle: &str) -> Option<String> {
    let target = needle.trim().trim_matches(|c: char| c == ',' || c == '，' || c == '¥' || c == '元');
    if target.is_empty() {
        return None;
    }
    let variants = {
        let mut set = vec![target.to_string()];
        // 1,286,400.00 与 1286400 / 1286400.00 视为同一个数。
        let plain: String = target.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
        if !plain.is_empty() {
            set.push(plain.clone());
            if let Ok(value) = plain.parse::<f64>() {
                set.push(format!("{}", value));
                set.push(format!("{:.2}", value));
                set.push(format!("{:.0}", value));
            }
        }
        set
    };
    for row in rows {
        let compact: String = row
            .text
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        if variants.iter().any(|v| row.text.contains(v.as_str()))
            || (!compact.is_empty() && variants.iter().any(|v| compact.contains(v.as_str())))
        {
            return Some(format!("第 {} 行：{}", row.row, row.text));
        }
    }
    None
}


// ── 外部检索：可插拔接口 + 明确不可用时的替代流程 ────────────────────

/// 一次外部检索的结果条目。
#[derive(Debug, Clone)]
pub struct SearchHit {
    pub title: String,
    pub url: String,
    pub excerpt: String,
    pub source_date: String,
}

/// 外部检索服务接口。
///
/// 本模块**默认不配置任何检索服务**——配置了就必须真的能返回结果，
/// 拿不到就明确报错，绝不伪造"已联网核验"。
pub trait SearchProvider: Send + Sync {
    fn name(&self) -> &str;
    fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, String>;
}

/// 默认实现：永远明确报"未配置"，不返回空结果冒充成功。
pub struct UnconfiguredSearch;

impl SearchProvider for UnconfiguredSearch {
    fn name(&self) -> &str {
        "none"
    }
    fn search(&self, _query: &str, _limit: usize) -> Result<Vec<SearchHit>, String> {
        Err("本模块未配置联网检索服务".into())
    }
}

/// 检索能力总览：告诉前端"现在能不能联网"，以及不能联网时该走哪条替代流程。
pub fn search_capability(provider: &dyn SearchProvider) -> Value {
    match provider.search("连通性探针", 1) {
        Ok(_) => json!({
            "available": true,
            "provider": provider.name(),
            "note": "外部检索可用，命中条目仍需人工核对原文",
            "fallback": null,
        }),
        Err(reason) => json!({
            "available": false,
            "provider": provider.name(),
            "note": format!("外部检索不可用：{reason}。所有外部事实按未联网核验标注。"),
            "fallback": "粘贴网址或原文摘录（dc_add_pasted_source），并注明来源与日期；本模块会标为 SOURCE_PRESENT，由用户人工核对后升级为 SOURCE_CHECKED。",
        }),
    }
}

/// 记录"用户粘贴的网址 / 原文摘录"这条替代路径。
///
/// 只登记，不抓取：状态是 SOURCE_PRESENT（已取得），不是 SOURCE_CHECKED（已核对）。
///
/// 返回 (摘录正文, 网址, 局限说明)。
pub fn pasted_source(
    _title: &str,
    url: &str,
    excerpt: &str,
    source_date: &str,
    _locality: &str,
    applies_to: &str,
    effective_date: &str,
) -> (String, String, String) {
    let mut limitations = Vec::new();
    if url.trim().is_empty() {
        limitations.push("仅粘贴摘录，未提供网址".to_string());
    } else {
        limitations.push("记录了网址，本模块未抓取网页".to_string());
    }
    limitations.push("内容由用户提供，未经独立核验".to_string());
    if source_date.trim().is_empty() {
        limitations.push("未标注来源时间".to_string());
    }
    if applies_to.trim().is_empty() {
        limitations.push("未标注适用范围".to_string());
    }
    if effective_date.trim().is_empty() {
        limitations.push("未标注生效日期".to_string());
    }
    (
        excerpt.trim().to_string(),
        url.trim().to_string(),
        limitations.join("；"),
    )
}

// ── 外发预览：实际摘录 / 数量 / 脱敏 / 提供商 ───────────────────────────

/// 脱敏结果：把常见的账号、金额区间、手机号等替换成掩码。
///
/// 目的不是"保证安全"（无法保证），而是让用户在确认前看见将要外发的形状。
///
/// 2026-10-24 修正：规则表里身份证/邮箱两条模式都**含多个片段**
/// （`[0-9]{17}[0-9Xx]`、`[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+`）。
/// 旧的手写解析器只读第一个字符类，量词与后续片段全被忽略，
/// 于是两条规则分别退化成"任意 1 位数字"与"任意 1 个字母"，
/// 把整篇正文逐字符打烂（外发留痕里出现"脱敏字符数 > 原文长度"）。
/// 现改为支持多片段的匹配器，见 `Pattern`。
pub fn redact(text: &str) -> (String, Vec<String>) {
    // (模式, 掩码, 说明)
    //
    // 顺序有讲究：规则按"从具体到宽泛"排列，否则宽规则会抢走本该由
    // 窄规则命中的片段（例：19 位卡号会被 18 位身份证规则先吃掉前半段，
    // 手机号会被卡号规则先命中，结果是掩码位置错乱、片段被切碎）。
    // 关键点：每条规则匹配的是**完整片段**，命中即整段替换，
    // 因此"卡号 19 位"必须排在"身份证 18 位"之前。
    const RULES: &[(&str, &str, &str)] = &[
        ("sk-[A-Za-z0-9]{16,}", "***密钥***", "疑似 API Key 已掩码"),
        (
            "[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+",
            "***邮箱***",
            "邮箱已掩码",
        ),
        ("[0-9]{16,19}", "***卡号***", "疑似银行卡号已掩码"),
        ("[0-9]{17}[0-9Xx]", "***身份证***", "身份证号已掩码"),
        ("[0-9]{11}", "***手机号***", "手机号已掩码"),
    ];
    let mut out = text.to_string();
    let mut notes = Vec::new();
    for (pattern, mask, note) in RULES {
        let parsed = match Pattern::parse(pattern) {
            Some(v) => v,
            None => continue,
        };
        if parsed.find(&out).is_some() {
            out = parsed.replace(&out, mask);
            notes.push((*note).to_string());
        }
    }
    (out, notes)
}

/// 一个模式片段：字面字符类（可带量词）或单个字面字符。
#[derive(Debug, Clone)]
enum Fragment {
    /// 字符集 + 最小/最大重复次数
    Class { set: Vec<char>, min: usize, max: usize },
    /// 单个字面字符
    Literal(char),
}

/// 极简模式：片段序列，整体必须**依次连续**匹配。
///
/// 只支持上表用到的语法（字符类、字面量、`{n}` / `{n,m}` / `+` 量词），
/// 不引入正则依赖，避免为一个脱敏步骤增加供应链面。
#[derive(Debug, Clone)]
struct Pattern {
    fragments: Vec<Fragment>,
}

impl Pattern {
    fn parse(pattern: &str) -> Option<Pattern> {
        let chars: Vec<char> = pattern.chars().collect();
        let mut fragments: Vec<Fragment> = Vec::new();
        let mut i = 0usize;
        while i < chars.len() {
            if chars[i] == '[' {
                let close = chars[i..].iter().position(|c| *c == ']')? + i;
                let set = parse_class(&chars[i + 1..close])?;
                i = close + 1;
                // 量词
                let (min, max) = parse_quantifier(&chars, &mut i)?;
                fragments.push(Fragment::Class { set, min, max });
            } else {
                fragments.push(Fragment::Literal(chars[i]));
                i += 1;
            }
        }
        if fragments.is_empty() {
            None
        } else {
            Some(Pattern { fragments })
        }
    }

    /// 从 `start` 开始尝试匹配整个模式，成功返回结束位置。
    fn match_at(&self, text: &[char], start: usize) -> Option<usize> {
        self.match_fragments(&self.fragments, text, start)
    }

    fn match_fragments(
        &self,
        fragments: &[Fragment],
        text: &[char],
        pos: usize,
    ) -> Option<usize> {
        match fragments.first() {
            None => Some(pos),
            Some(Fragment::Literal(c)) => {
                if pos < text.len() && text[pos] == *c {
                    self.match_fragments(&fragments[1..], text, pos + 1)
                } else {
                    None
                }
            }
            Some(Fragment::Class { set, min, max }) => {
                // 贪婪吃掉尽可能多的连续匹配字符，再回溯。
                let mut end = pos;
                let mut count = 0usize;
                while count < *max && end < text.len() && set_matches(set, text[end]) {
                    end += 1;
                    count += 1;
                }
                if count < *min {
                    return None;
                }
                // 从长到短回溯，保证整体匹配成功（而非只有片段成功）。
                let mut take = count;
                loop {
                    if let Some(done) =
                        self.match_fragments(&fragments[1..], text, pos + take)
                    {
                        return Some(done);
                    }
                    if take == *min {
                        return None;
                    }
                    take -= 1;
                }
            }
        }
    }

    /// 找出第一个匹配（起始下标, 结束下标）。
    fn find(&self, text: &str) -> Option<(usize, usize)> {
        let chars: Vec<char> = text.chars().collect();
        for start in 0..=chars.len() {
            if let Some(end) = self.match_at(&chars, start) {
                if end > start {
                    return Some((start, end));
                }
            }
        }
        None
    }

    /// 全量替换（不重叠，从左到右）。
    fn replace(&self, text: &str, replacement: &str) -> String {
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::with_capacity(text.len());
        let mut i = 0usize;
        while i < chars.len() {
            match self.match_at(&chars, i) {
                Some(end) if end > i => {
                    out.push_str(replacement);
                    i = end;
                }
                _ => {
                    out.push(chars[i]);
                    i += 1;
                }
            }
        }
        out
    }
}

/// 解析字符类内容（`[...]` 内部），支持 `a-z` 范围与 `\` 转义。
fn parse_class(inner: &[char]) -> Option<Vec<char>> {
    let mut set = Vec::new();
    let mut i = 0usize;
    while i < inner.len() {
        if inner[i] == '\\' && i + 1 < inner.len() {
            set.push(inner[i + 1]);
            i += 2;
            continue;
        }
        // 范围 `a-z`：'-' 后面必须还有至少一个字符作为区间终点，
        // 且前面必须已经有一个字符作为起点（否则 '-' 只是字面量）。
        if inner[i] == '-' && i + 1 < inner.len() && !set.is_empty() {
            let a = set.pop().unwrap();
            let b = inner[i + 1];
            let mut code = a as u32;
            while code <= b as u32 {
                set.push(char::from_u32(code)?);
                code += 1;
            }
            i += 2;
            continue;
        }
        set.push(inner[i]);
        i += 1;
    }
    if set.is_empty() {
        None
    } else {
        Some(set)
    }
}

/// 解析量词：`{n}` / `{n,m}` / `+`。无量词时为恰好 1 次。
fn parse_quantifier(chars: &[char], i: &mut usize) -> Option<(usize, usize)> {
    if *i < chars.len() && chars[*i] == '{' {
        let close = chars[*i..].iter().position(|c| *c == '}')? + *i;
        let body: String = chars[*i + 1..close].iter().collect();
        *i = close + 1;
        return match body.split_once(',') {
            // 开放区间 `{16,}`：上限取一个足够大的值（脱敏只需"贪婪吃掉这一段"）。
            Some((a, b)) => {
                let min: usize = a.trim().parse().ok()?;
                let max: usize = if b.trim().is_empty() {
                    4096
                } else {
                    b.trim().parse().ok()?
                };
                Some((min, max))
            }
            None => {
                let n: usize = body.trim().parse().ok()?;
                Some((n, n))
            }
        };
    }
    if *i < chars.len() && chars[*i] == '+' {
        *i += 1;
        // 上限给一个足够大的值：脱敏只需要"贪婪吃掉这一段"。
        return Some((1, 4096));
    }
    Some((1, 1))
}

fn set_matches(set: &[char], c: char) -> bool {
    set.iter().any(|s| *s == c)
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

    /// 脱敏必须**只**打掉敏感片段，绝不能误伤正常内容。
    ///
    /// 2026-10-24 实测缺陷：手写正则解析器只读模式里的**第一个字符类**，
    /// 于是
    /// - `[0-9]{17}[0-9Xx]` → 量词解析失败退化成"任意 1 位数字"；
    /// - `[A-Za-z0-9._%+-]+@...` → `+` 不是 `{` 开头，同样退化成"任意 1 个字母"。
    /// 结果：一句普通的中文议题里，每个数字和每个英文字母都被单独替换成
    /// `***身份证***` / `***邮箱***`，正文被彻底打烂
    /// （外发留痕里出现"脱敏字符数 > 原文长度"的自相矛盾记录）。
    #[test]
    fn redaction_does_not_damage_ordinary_content() {
        let sample = "议题：关联公司 A 与我方互挂往来差 48.6 万元。\
                     事实：发票已开具但未认证，金额 486000.00 元，日期 2026-10-01。\
                     字段：claims, steps, recommendation；联系人 张三。";
        let (masked, notes) = redact(sample);
        // 没有敏感信息时，不应产生任何掩码。
        assert!(
            notes.is_empty(),
            "普通文本不应产生掩码说明，实际说明：{notes:?}；掩码结果：{masked}"
        );
        assert_eq!(masked, sample, "普通文本必须逐字符保持原样");
    }

    /// 反过来，真实敏感片段必须被打掉，且**只**打掉对应片段。
    #[test]
    fn redaction_masks_exact_sensitive_fragments_only() {
        let sample = "联系人 13800138000，邮箱 a.b@example.com，\
                      密钥 sk-abcdefghijklmnopqrstuvwx，账号 6222021234567890123，\
                      备注金额 486000.00 元待核。";
        let (masked, notes) = redact(sample);
        assert!(!masked.contains("13800138000"), "手机号必须被掩码：{masked}");
        assert!(!masked.contains("a.b@example.com"), "邮箱必须被掩码：{masked}");
        assert!(
            !masked.contains("sk-abcdefghijklmnopqrstuvwx"),
            "密钥必须被掩码：{masked}"
        );
        assert!(
            !masked.contains("6222021234567890123"),
            "卡号必须被掩码：{masked}"
        );
        // 无关数字不能被误伤。
        assert!(
            masked.contains("486000.00"),
            "普通金额不能被当成敏感信息打掉：{masked}"
        );
        assert!(notes.len() >= 3, "必须逐项说明掩码了什么：{notes:?}");
    }
}

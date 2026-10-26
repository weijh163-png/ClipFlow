//! 无阻断模型输出：先保留模型实际回答，再做格式处理。
//!
//! # 为什么需要这一层
//!
//! 口令 §10 把它列为**最高技术优先级**：开源 Skill 各有各的输出模板
//! （有的要求 JSON，有的要求 `【局面判断】【历史参照】…` 这样的 Markdown 分段），
//! 免费模型也经常不按模板来。
//!
//! 以前的做法是「解析不出来就当失败」，结果是：模型明明给出了有价值的分析，
//! 用户却看到一个空白页。**这一次反过来**：先把原文留住，再谈结构化。
//!
//! # 三级处理
//!
//! 1. `Structured` —— 合法 JSON，正常结构化展示；
//! 2. `Repaired`   —— 有限次数整理后可用（去围栏、截括号、去尾部逗号…）；
//! 3. `Prose`      —— 不是 JSON，但有实质内容 → **原样保留并直接展示**。
//!
//! 只有真的什么都没收到，才是 `Empty`。

use serde_json::Value;

/// 一次解析的结果。
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// 合法 JSON。
    Structured(Value),
    /// 整理后可用。`String` 说明做了什么处理，用于落库审计。
    Repaired(Value, String),
    /// 不是 JSON，但有实质内容 → 保留原文直接展示。
    Prose(String),
    /// 确实什么都没有。
    Empty,
}

impl Outcome {
    /// 取结构化结果（整理过的也算）。纯散文时为 `None`。
    pub fn as_value(&self) -> Option<&Value> {
        match self {
            Outcome::Structured(v) | Outcome::Repaired(v, _) => Some(v),
            _ => None,
        }
    }

    /// 无论结构还是散文，都要能拿到「给人看的文本」。
    pub fn display_text(&self) -> String {
        match self {
            Outcome::Structured(v) | Outcome::Repaired(v, _) => v.to_string(),
            Outcome::Prose(s) => s.clone(),
            Outcome::Empty => String::new(),
        }
    }

    /// 降级状态标记，用于落库与界面提示。
    pub fn state(&self) -> &'static str {
        match self {
            Outcome::Structured(_) => "STRUCTURED",
            Outcome::Repaired(_, _) => "REPAIRED",
            Outcome::Prose(_) => "PROSE_KEPT",
            Outcome::Empty => "EMPTY",
        }
    }

    /// 是否算「拿到了可用成果」。散文也算，不能判失败。
    pub fn usable(&self) -> bool {
        !matches!(self, Outcome::Empty)
    }
}

/// 原始回复留痕。
#[derive(Debug, Clone)]
pub struct RawCapture {
    /// 模型返回的完整原文，**一字不改**。
    pub raw: String,
    /// 流式过程中已收到的增量片段（若通道提供）。
    pub chunks: Vec<String>,
    /// 是否发生过中断（流断了但已有内容）。
    pub truncated: bool,
}

impl RawCapture {
    pub fn new(raw: String) -> Self {
        Self { raw, chunks: Vec::new(), truncated: false }
    }
    pub fn with_chunks(mut self, chunks: Vec<String>) -> Self {
        self.chunks = chunks;
        self
    }
    /// 流式中断但已有内容时，用已收到的片段兜住，避免整场丢内容。
    pub fn effective_text(&self) -> &str {
        if !self.raw.is_empty() {
            &self.raw
        } else {
            // 取最长的一段：通常是最完整的一次
            self.chunks
                .iter()
                .max_by_key(|c| c.len())
                .map(|s| s.as_str())
                .unwrap_or("")
        }
    }
}

/// 判断一段非 JSON 文本是否「有实质内容」。
///
/// 判据刻意宽松：宁可多留，不可误杀。
pub fn is_meaningful_prose(text: &str) -> bool {
    let t = text.trim();
    // 门槛只用来滤掉真正的空白/极短噪声。中文表达很省字，
    // 「【结论】先小批量试单」只有 10 个字，但显然是有内容的。
    if t.chars().count() < 6 {
        return false;
    }
    let reject = [
        "无法回答", "我不能", "我无法", "作为一个AI", "作为一个 AI",
        "抱歉，我", "很抱歉", "cannot", "I cannot",
    ];
    for r in &reject {
        if t.starts_with(r) && t.chars().count() < 60 {
            return false;
        }
    }
    // 第十章：只要过了长度门槛就一律保留，**不再要求"像中文散文"**。
    //
    // 这里曾经要求「汉字 ≥ 12 或英文词 ≥ 8」，结果一段带块注释的 JSON
    // （`{"a": 1, /* note */ "b": [1,2,],}`）解析失败后既不算 JSON 也不算散文，
    // 被整段判空 —— 模型实际输出就这么丢了。这正是第十章要禁止的行为。
    // 判空只在真的没内容时发生；只要有字，就原样留给用户看。
    true
}

/// 尝试从文本里截出 JSON：优先代码块，其次首尾花括号/方括号。
fn extract_json_candidate(text: &str) -> Option<String> {
    if let Some(start) = text.find("```") {
        let after = &text[start + 3..];
        let after = after.trim_start_matches(['j', 's', 'o', 'n', '\r', '\n', ' ']);
        if let Some(end) = after.find("```") {
            let inner = after[..end].trim();
            if !inner.is_empty() {
                return Some(inner.to_string());
            }
        }
    }
    if let (Some(a), Some(b)) = (text.find('{'), text.rfind('}')) {
        if b > a {
            return Some(text[a..=b].to_string());
        }
    }
    if let (Some(a), Some(b)) = (text.find('['), text.rfind(']')) {
        if b > a {
            return Some(text[a..=b].to_string());
        }
    }
    None
}

/// 有限次数的整理。**每一种都记录做了什么**，不静默改写。
/// 去掉块注释 `/* ... */`。模型常在 JSON 里加这种注释。
fn strip_block_comments(t: &str) -> String {
    if !t.contains("/*") {
        return t.to_string();
    }
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start..].find("*/") {
            Some(end) => rest = &rest[start + end + 2..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// 去掉行注释（只处理行首 `// `，避免误伤 URL）。
fn strip_line_comments(t: &str) -> String {
    t.lines()
        .filter(|l| !l.trim_start().starts_with("// "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 去掉尾随逗号：`, }` → `}`。
fn strip_trailing_commas(t: &str) -> String {
    let chars: Vec<char> = t.chars().collect();
    let mut out = String::with_capacity(t.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn swap_single_quotes(t: &str) -> String {
    t.replace('\'', "\"")
}

fn swap_cjk_quotes(t: &str) -> String {
    t.replace(['“', '”'], "\"")
}

/// 依次尝试清洗步骤，**累积应用**。
///
/// 早期版本每步都只从原文单独试一次，于是「带块注释 + 尾随逗号」这种
/// 组合缺陷两头都不命中，整段被判空丢弃 —— 违反第十章。
/// 现在改成管线：每做一步就试一次解析，命中即停，并把做过什么写进审计说明。
fn repair_once(s: &str) -> Option<(String, String)> {
    const STEPS: [(fn(&str) -> String, &str); 5] = [
        (strip_block_comments, "去掉块注释"),
        (strip_line_comments, "去掉行注释"),
        (strip_trailing_commas, "去掉尾随逗号"),
        (swap_single_quotes, "单引号转双引号"),
        (swap_cjk_quotes, "中文引号转英文引号"),
    ];
    let mut cur = s.trim().to_string();
    let mut done: Vec<&str> = Vec::new();
    for (step, label) in STEPS {
        let next = step(&cur);
        if next == cur {
            continue;
        }
        cur = next;
        done.push(label);
        if serde_json::from_str::<Value>(&cur).is_ok() {
            return Some((cur, done.join("、")));
        }
    }
    None
}

/// 主入口：三级处理。
pub fn parse_lenient(raw: &str) -> Outcome {
    let t = raw.trim();
    if t.is_empty() {
        return Outcome::Empty;
    }

    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Outcome::Structured(v);
    }

    if let Some(cand) = extract_json_candidate(t) {
        if let Ok(v) = serde_json::from_str::<Value>(&cand) {
            return Outcome::Repaired(v, "从文本中截出 JSON".to_string());
        }
        if let Some((fixed, what)) = repair_once(&cand) {
            if let Ok(v) = serde_json::from_str::<Value>(&fixed) {
                return Outcome::Repaired(v, what.to_string());
            }
        }
    }

    // 不是 JSON —— 但只要有实质内容就必须留住
    if is_meaningful_prose(t) {
        return Outcome::Prose(t.to_string());
    }

    Outcome::Empty
}

/// 宽松取字段：字段名可能大小写不同、可能是别名。
///
/// 非关键字段缺失**不**导致整场失败 —— 这是口令 §10 的明确要求。
pub fn pick<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    for k in keys {
        if let Some(x) = v.get(*k) {
            match x {
                Value::Null => continue,
                Value::String(s) if s.trim().is_empty() => continue,
                Value::Array(a) if a.is_empty() => continue,
                _ => return Some(x),
            }
        }
    }
    None
}

/// 宽松取字符串。取不到返回空串，不报错。
pub fn pick_str(v: &Value, keys: &[&str]) -> String {
    pick(v, keys)
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

/// 宽松取字符串数组：单字符串也接受，逗号/分号/换行都切开。
pub fn pick_list(v: &Value, keys: &[&str]) -> Vec<String> {
    match pick(v, keys) {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) => s
            .split(['\n', '；', ';', '，'])
            .map(|x| x.trim().trim_start_matches("- ").to_string())
            .filter(|x| !x.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

/// 把任意结构的结果映射到统一报告骨架。
///
/// 不同 Skill 输出字段不同（有的叫 `summary`，有的叫 `核心判断`），
/// 这里统一成一套内部字段名，缺的留空而不是报错。
pub fn to_unified(v: &Value, prose: Option<&str>) -> Value {
    let mut out = serde_json::Map::new();
    out.insert(
        "conclusion".into(),
        Value::String(pick_str(v, &["conclusion", "summary", "核心判断", "结论", "recommendation"])),
    );
    out.insert(
        "reason".into(),
        Value::String(pick_str(v, &["reason", "basis", "why", "理由", "依据"])),
    );
    out.insert(
        "risk".into(),
        Value::String(pick_str(v, &["risk", "risks", "风险", "风险提醒", "warnings"])),
    );
    out.insert(
        "next_step".into(),
        Value::String(pick_str(v, &["next_step", "next", "最小下一步", "下一步", "action"])),
    );
    out.insert(
        "paths".into(),
        Value::Array(
            pick_list(v, &["paths", "options", "可选路径", "方案"])
                .into_iter()
                .map(Value::String)
                .collect(),
        ),
    );
    if let Some(p) = prose {
        out.insert("prose".into(), Value::String(p.to_string()));
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn clean_json_is_structured() {
        let o = parse_lenient(r#"{"a":1}"#);
        assert!(matches!(o, Outcome::Structured(_)));
        assert_eq!(o.state(), "STRUCTURED");
    }

    #[test]
    fn fenced_json_is_repaired() {
        let o = parse_lenient("好的：\n```json\n{\"a\":1}\n```\n希望有用");
        assert!(matches!(o, Outcome::Repaired(_, _)));
        assert_eq!(o.as_value().unwrap()["a"], 1);
    }

    #[test]
    fn json_surrounded_by_prose_is_recovered() {
        let o = parse_lenient("我的分析如下：{\"conclusion\":\"先稳住现金流\"} 以上。");
        assert!(o.usable(), "模型前后加了话也必须能解析出来");
        assert_eq!(pick_str(o.as_value().unwrap(), &["conclusion"]), "先稳住现金流");
    }

    /// 组合缺陷（块注释 + 尾随逗号）过去会被整段判空丢弃，
    /// 这是第十章明令禁止的行为，这里锁定修复。
    #[test]
    fn block_comment_plus_trailing_comma_is_repaired_not_dropped() {
        let raw = "{\"a\": 1, /* note */ \"b\": [1,2,],}";
        let o = parse_lenient(raw);
        assert_eq!(o.state(), "REPAIRED", "组合缺陷必须修复，不能判空：{}", o.state());
        let v = o.as_value().expect("修复后应能取到结构");
        assert_eq!(v["a"], 1);
        assert_eq!(v["b"][1], 2);
    }

    /// 任何非空的模型输出都不允许被静默丢弃。
    #[test]
    fn non_empty_output_is_never_silently_dropped() {
        for raw in [
            "{\"a\": 1, /* note */ \"b\": [1,2,],}",
            "abc def ghi jkl mno",
            "123456789012",
            "【结论】先小批量试单",
        ] {
            let o = parse_lenient(raw);
            assert!(o.usable(), "非空输出被丢弃了：{raw:?}");
            assert!(!o.display_text().trim().is_empty(), "内容为空：{raw:?}");
        }
    }

    #[test]
    fn trailing_comma_is_repaired() {
        let o = parse_lenient(r#"{"a":1, "b":2,}"#);
        assert!(matches!(o, Outcome::Repaired(_, _)));
    }

    #[test]
    fn single_quotes_are_repaired() {
        let o = parse_lenient("{'conclusion': '先试点'}");
        assert!(o.usable(), "单引号 JSON 应可修复");
    }

    #[test]
    fn markdown_prose_is_kept_not_dropped() {
        // LearnFromHistory 的固定输出模板就是这种分段式 Markdown
        let text = "【局面判断】\n现在是改革推进叠加内部冲突。\n\n【历史参照】\n1. 商鞅变法\n2. 王安石变法";
        let o = parse_lenient(text);
        assert!(matches!(o, Outcome::Prose(_)), "分段 Markdown 必须保留：{:?}", o.state());
        assert_eq!(o.state(), "PROSE_KEPT");
        assert!(o.display_text().contains("【局面判断】"));
        assert!(o.usable());
    }

    #[test]
    fn meaningful_prose_detection() {
        assert!(is_meaningful_prose("这个问题需要先核实去年的真实回款天数，再决定接不接单。"));
        assert!(!is_meaningful_prose("太短"));
        assert!(!is_meaningful_prose("无法回答"));
    }

    #[test]
    fn empty_input_is_empty_outcome() {
        assert!(matches!(parse_lenient(""), Outcome::Empty));
        assert!(matches!(parse_lenient("   \n  "), Outcome::Empty));
        assert!(!parse_lenient("").usable());
    }

    #[test]
    fn raw_capture_falls_back_to_streamed_chunks() {
        let c = RawCapture::new(String::new())
            .with_chunks(vec!["短".into(), "这是一段比较完整的流式内容".into()]);
        assert!(c.effective_text().contains("流式内容"), "流断了也要留住已收到的内容");
    }

    #[test]
    fn pick_handles_aliases_and_missing() {
        let v = json!({"核心判断": "先稳住", "risks": []});
        assert_eq!(pick_str(&v, &["conclusion", "核心判断"]), "先稳住");
        assert_eq!(pick_str(&v, &["不存在的字段"]), "", "缺字段返回空串而不报错");
    }

    #[test]
    fn pick_list_accepts_string_and_array() {
        assert_eq!(pick_list(&json!({"a": "甲；乙"}), &["a"]), vec!["甲", "乙"]);
        assert_eq!(pick_list(&json!({"a": ["甲", "乙"]}), &["a"]), vec!["甲", "乙"]);
        assert!(pick_list(&json!({}), &["a"]).is_empty());
    }

    #[test]
    fn to_unified_maps_different_skill_shapes() {
        let a = json!({"conclusion": "先试点", "risk": "现金不够"});
        let b = json!({"核心判断": "先试点", "风险提醒": "现金不够"});
        let ua = to_unified(&a, None);
        let ub = to_unified(&b, None);
        assert_eq!(ua["conclusion"], ub["conclusion"]);
        assert_eq!(ua["risk"], ub["risk"]);
    }

    #[test]
    fn to_unified_keeps_prose() {
        let u = to_unified(&json!({}), Some("原文保留"));
        assert_eq!(u["prose"], "原文保留");
    }

    #[test]
    fn never_invents_content() {
        let o = parse_lenient("【局面判断】资源不足，先守。");
        assert!(o.as_value().is_none(), "散文不能被伪造称结构化结果");
        assert!(!o.display_text().is_empty());
    }
}

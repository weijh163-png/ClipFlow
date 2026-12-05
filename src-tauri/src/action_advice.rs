//! Shared, bounded presentation data for note advice and communication replies.
use regex::Regex;
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Serialize)]
pub struct ActionAdvice {
    pub key_judgment: String,
    pub now: String,
    pub next: Vec<String>,
    pub script: String,
    pub risk: String,
    pub todo: String,
    pub facts: String,
    pub possible_focus: String,
}

pub const RULES: &str = "只依据用户原文，区分事实、待核实和推测，不编造金额、日期、付款进度、责任或权限。优先一条具体可执行的现在先做，必要时补充最多三步；若没有需要处理的事项，明确说目前无需行动，不凑步骤或待办。不需要沟通、风险提醒或待办时相应字段留空。禁止空泛的加强沟通和持续关注。";
pub const SCHEMA: &str = r#"{"key_judgment":"一句关键判断","now":"现在先做的一步","next":["必要的后续步骤"],"script":"仅必要时的简短话术","risk":"仅重要风险或待核实事项","todo":"仅适合创建待办时的标题，不写未给出的日期","facts":"对方明确表达的要求","possible_focus":"对方可能关注的点，明确标为推测"}"#;

pub fn json_value(raw: &str) -> Option<Value> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end <= start { return None; }
    serde_json::from_str(&raw[start..=end]).ok()
}

fn field(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or("").trim().to_string()
}

pub fn parse(value: &Value) -> Option<ActionAdvice> {
    let now = field(value, "now");
    if now.is_empty() { return None; }
    Some(ActionAdvice {
        key_judgment: field(value, "key_judgment"), now,
        next: value["next"].as_array().into_iter().flatten()
            .filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
            .take(3).map(str::to_string).collect(),
        script: field(value, "script"), risk: field(value, "risk"), todo: field(value, "todo"),
        facts: field(value, "facts"), possible_focus: field(value, "possible_focus"),
    })
}

impl ActionAdvice {
    pub fn text(&self) -> String {
        let mut out = Vec::new();
        if !self.key_judgment.is_empty() { out.push(format!("关键判断：{}", self.key_judgment)); }
        out.push(format!("现在先做：{}", self.now));
        if !self.next.is_empty() { out.push(format!("接下来：{}", self.next.join("；"))); }
        if !self.script.is_empty() { out.push(format!("可直接说：{}", self.script)); }
        if !self.risk.is_empty() { out.push(format!("待核实/风险：{}", self.risk)); }
        out.join("\n")
    }
}

/// Reject newly introduced numeric amounts or dates; plain language still needs user review.
pub fn unsupported_numbers(source: &str, output: &str) -> bool {
    let re = Regex::new(r"\d{4}[-/]\d{1,2}(?:[-/]\d{1,2})?|\d+(?:\.\d+)?\s*(?:万元|亿元|元|万|亿|年|月|日|号|%)").expect("number regex");
    let compact = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let original = compact(source);
    let unsupported = re.find_iter(output).any(|m| !original.contains(&compact(m.as_str())));
    unsupported
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn advice_requires_one_action_and_bounds_followups() {
        assert!(parse(&json!({"now":""})).is_none());
        let advice = parse(&json!({"now":"核对流水", "next":["联系客户","反馈领导","确认台账","多余一步"]})).unwrap();
        assert_eq!(advice.next.len(), 3);
        assert!(advice.text().contains("现在先做：核对流水"));
    }
    #[test]
    fn added_amount_or_date_is_not_silently_accepted() {
        let source = "客户9月18万元未核对，原说25日付款";
        assert!(!unsupported_numbers(source, "核对18万元和25日付款记录"));
        assert!(unsupported_numbers(source, "确认20万元已到账"));
        assert!(unsupported_numbers(source, "承诺30日到账"));
    }
    #[test]
    fn fixed_note_and_communication_outputs_share_the_same_shape() {
        let source = "客户9月18万元还没到账，原说25日付，流水没核对";
        let raw = r#"```json
{"key_judgment":"实际到账情况尚未核实","now":"查银行流水及应收台账，确认18万元实际未收余额","next":["向客户确认付款安排"],"script":"我先核对到账情况，再确认付款安排。","risk":"口头预计付款日不等于已到账","todo":"核对银行流水","facts":"客户说明付款计划有变化","possible_focus":"客户可能关注付款时间"}
```"#;
        let value = json_value(raw).unwrap();
        let note = parse(&value).unwrap();
        let communication = parse(&json!({"advice":value})["advice"]).unwrap();
        assert_eq!(note.now, communication.now);
        assert_eq!(note.next.len(), 1);
        assert!(!unsupported_numbers(source, &note.text()));
        assert!(json_value("不是 JSON").is_none());
    }
}

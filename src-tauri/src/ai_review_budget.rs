//! Shared, session-local progress accounting. A successful new query is evidence
//! of activity, not proof that the financial conclusion is correct.
use serde_json::{json, Value};
use std::collections::HashSet;

pub const MAX_ROUNDS: usize = 24;
#[derive(Default)]
pub struct Budget {
    seen: HashSet<String>,
    useful: usize,
    idle_rounds: usize,
}

fn canonical(v: &Value, key: &str) -> Value {
    match v {
        Value::Object(o) => {
            let sorted: std::collections::BTreeMap<_, _> = o.iter()
                .filter(|(k, _)| k.as_str() != "reason")
                .map(|(k, v)| (k.clone(), canonical(v, k))).collect();
            serde_json::to_value(sorted).unwrap()
        }
        Value::Array(a) => {
            let mut a: Vec<_> = a.iter().map(|v| canonical(v, "")).collect();
            if key == "ids" || key.ends_with("_ids") {
                a.sort_by_key(Value::to_string);
            }
            Value::Array(a)
        }
        _ => v.clone(),
    }
}

impl Budget {
    /// Mutating staging tools must supply whether they added coverage/results.
    pub fn observe(&mut self, name: &str, args: &Value, success: bool, added: Option<bool>) -> Value {
        let first = self.seen.insert(format!("{name}:{}", canonical(args, "")));
        let useful = success && added.unwrap_or(first);
        self.useful += usize::from(useful);
        json!({"new_progress":useful,"repeated_arguments":!first,"successful":success})
    }
    pub fn finish_round(&mut self, round: usize) -> Value {
        if self.useful == 0 { self.idle_rounds += 1; } else { self.idle_rounds = 0; }
        let value = json!({"round":round+1,"max_rounds":MAX_ROUNDS,"new_progress_count":self.useful,
            "idle_rounds":self.idle_rounds,"status":if self.idle_rounds>=3 {"stalled"} else if self.useful>0 {"progress"} else {"no_progress"}});
        self.useful = 0;
        value
    }
    pub fn finalize(&self, round: usize) -> bool { round >= MAX_ROUNDS-2 || self.idle_rounds >= 3 }
    pub fn hint(&self) -> String {
        if self.idle_rounds >= 3 {
            "连续3轮没有新增有效证据或复核结果，停止工具调用并返回最终JSON；未完成必须如实说明，不能将部分结果宣称完整。".into()
        } else {
            format!("连续{}轮无新增进展。不要重复已执行的查询或提交；错误调用须根据错误信息修正参数。仍有新证据可继续核对，最后2轮保留给结果汇总。",self.idle_rounds)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progressing_work_gets_twenty_two_tool_rounds() {
        let mut b=Budget::default();
        for r in 0..22 {
            assert!(!b.finalize(r));
            b.observe("read", &json!({"row":r}), true, None);
            assert_eq!(b.finish_round(r)["status"],"progress");
        }
        assert!(b.finalize(22));assert_eq!(MAX_ROUNDS,24);
    }
    #[test]
    fn reordered_ids_and_changed_reason_do_not_hide_a_loop() {
        let mut b=Budget::default();
        b.observe("check",&json!({"ids":["a","b"],"reason":"first"}),true,None);b.finish_round(0);
        for r in 1..4 {
            assert_eq!(b.observe("check",&json!({"reason":format!("{r}"),"ids":["b","a"]}),true,None)["new_progress"],false);
            b.finish_round(r);
        }
        assert!(b.finalize(4));
    }
    #[test]
    fn errors_and_duplicate_submissions_do_not_count_but_correction_resets_stall() {
        let mut b=Budget::default();
        for r in 0..2 {b.observe("read",&json!({"row":r}),false,None);b.finish_round(r);}
        b.observe("read",&json!({"row":3}),true,None);
        assert_eq!(b.finish_round(2)["idle_rounds"],0);
        for r in 3..6 {b.observe("submit",&json!({"reason":r}),true,Some(false));b.finish_round(r);}
        assert!(b.finalize(6));
    }
}

//! 收盘横截面的共同条件。任何缺失资料都不得作为验证合格或零收益。
use chrono::{NaiveDate, NaiveDateTime};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path};

pub const WEIGHTS: [f64; 3] = [0.30, 0.30, 0.40];
pub const MIN_ODDS: f64 = 1.2;
const NOTICE_TTL_SECONDS: f64 = 1800.0;
const MAX_ANNUAL_AGE: i64 = 485;

#[derive(Default)]
pub struct Funnel {
    pub remaining: [usize; 7],
    pub rejected: BTreeMap<&'static str, usize>,
    pub refresh: Vec<String>,
    pub technical: usize,
}

impl Funnel {
    pub fn reject(&mut self, reason: &'static str) {
        *self.rejected.entry(reason).or_default() += 1;
    }
    pub fn refresh(&mut self, code: &str) {
        if self.refresh.len() < 240 {
            self.refresh.push(code.into());
        }
    }
}

fn cached(root: &Path, group: &str, code: &str) -> Option<Value> {
    let path = root
        .join("cache/screen-v2")
        .join(group)
        .join(format!("{code}.json"));
    if fs::metadata(&path).ok()?.len() > 4 * 1024 * 1024 {
        return None;
    }
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

pub fn summary(root: &Path, code: &str) -> Option<Value> {
    let mut row = cached(root, "summaries", code).filter(|row| row["code"] == code);
    if let Some(close) = cached(root, "buy-close", code).filter(|v|v["code"]==code) {
        if row.as_ref().is_none_or(|v|v["observed"].as_str() <= close["observed"].as_str()) {
            return Some(close);
        }
        if let Some(item) = row.as_mut() {
            if item["fundamental"]["asOf"].as_str() < close["fundamental"]["asOf"].as_str() {
                item["fundamental"]=close["fundamental"].clone();
            }
        }
    }
    row
}

pub fn valuation(row: &Value, session: &str, both: bool) -> Result<Value, &'static str> {
    let val = &row["closeValuation"];
    if val["date"] != session || val["stale"] != false {
        return Err("缺同日收盘估值或估值已过期");
    }
    let metric = |key: &str| -> Option<f64> {
        let sample = &val["windows"][format!("{key}5")];
        if val[key].as_f64()? <= 0.0
            || (key == "pe" && val["earning"] != true)
            || sample["complete"] != true
            || sample["count"].as_u64()? < 750
        {
            return None;
        }
        sample["percentile"]
            .as_f64()
            .filter(|p| (0.0..=1.0).contains(p))
    };
    let (pe, pb) = (metric("pe"), metric("pb"));
    if pe.is_none() && pb.is_none() {
        return Err("PE、PB 均无效或五年历史不足");
    }
    let pe_low = pe.is_some_and(|p| p <= 0.30);
    let pb_low = pb.is_some_and(|p| p <= 0.30);
    if both && (pe.is_none() || pb.is_none()) {
        return Err("要求两项同时达标，缺有效估值");
    }
    if !(if both {
        pe_low && pb_low
    } else {
        pe_low || pb_low
    }) {
        return Err("五年估值分位未达标");
    }
    Ok(json!({"pe":pe,"pb":pb,"peHit":pe_low,"pbHit":pb_low}))
}

pub fn risk(
    root: &Path,
    code: &str,
    name: &str,
    now: NaiveDateTime,
) -> Result<Value, &'static str> {
    // Re-read the current summary and notice file even if the B record predates them.
    let row = summary(root, code).ok_or("缺最新风险资料")?;
    let name = if name.is_empty() {
        row["name"].as_str().unwrap_or_default()
    } else {
        name
    }
    .to_ascii_uppercase();
    if name.starts_with("ST")
        || name.starts_with("*ST")
        || name.starts_with("SST")
        || name.starts_with("S*ST")
        || name.contains("退市")
        || row["risk"] == "major"
    {
        return Err("重大风险或风险警示");
    }
    if row["risk"] != "clear" || row["stale"] != false {
        return Err("风险未核清或资料过期");
    }
    let notice = cached(root, "notices", code).ok_or("公告未核实")?;
    let age = now.and_utc().timestamp() as f64
        - 28800.0
        - notice["fetched"].as_f64().ok_or("缺公告核查时间")?;
    if notice["complete"] != true
        || notice["stale"] == true
        || notice["to"] != now.date().to_string()
        || !(0.0..=NOTICE_TTL_SECONDS).contains(&age)
        || notice["findings"]
            .as_array()
            .is_none_or(|entries| !entries.is_empty())
        || row["notices"]["fetched"] != notice["fetched"]
    {
        return Err("公告过期、存在疑点或最新核查尚未完成");
    }
    let facts = &row["fundamental"];
    let as_of = facts["asOf"]
        .as_str()
        .and_then(|s| s.get(..10))
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
    if as_of.is_none_or(|day| !(0..=7).contains(&(now.date() - day).num_days())) {
        return Err("财报核查超过七天或缺少核查日期");
    }
    let end = facts["period"]
        .as_str()
        .and_then(|stamp| NaiveDate::parse_from_str(stamp, "%Y-%m-%d").ok());
    if end.is_none_or(|end| !(1..=MAX_ANNUAL_AGE).contains(&(now.date() - end).num_days()))
        || facts["netProfit"].as_f64().is_none()
        || facts["operatingCash"].as_f64().is_none()
        || facts["source"].as_str().is_none_or(str::is_empty)
    {
        return Err("缺有效年报利润、经营现金流或财报来源");
    }
    Ok(json!({"notices":notice["to"],"fetched":notice["fetched"],"period":facts["period"]}))
}

fn relative(values: &[f64]) -> Vec<f64> {
    let n = values.len();
    if n < 2 {
        return vec![50.0; n];
    }
    let mut order: Vec<_> = (0..n).collect();
    order.sort_by(|&a, &b| values[a].total_cmp(&values[b]));
    let mut scores = vec![0.0; n];
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n && values[order[j]] == values[order[i]] {
            j += 1;
        }
        let points = 100.0 * (i as f64 + 0.5 * (j - i - 1) as f64) / (n - 1) as f64;
        for &index in &order[i..j] {
            scores[index] = points;
        }
        i = j;
    }
    scores
}

pub fn score(rows: &mut [Value]) {
    // The caller has already rejected every row with a missing component.
    let points = [
        "/signal/outOfSampleLower",
        "/signal/outOfSampleMean",
        "/odds",
    ]
    .map(|key| {
        let values: Vec<_> = rows
            .iter()
            .filter_map(|row| row.pointer(key)?.as_f64())
            .collect();
        relative(&values)
    });
    if points.iter().any(|col| col.len() != rows.len()) {
        return;
    }
    for (i, row) in rows.iter_mut().enumerate() {
        let parts = points.each_ref().map(|column| column[i]);
        let total = parts.iter().zip(WEIGHTS).map(|(p, w)| p * w).sum::<f64>();
        row["score"] = json!(total);
        row["parts"] = json!(parts);
    }
}

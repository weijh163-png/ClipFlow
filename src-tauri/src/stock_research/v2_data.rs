//! V2 运行时数据维护（Rust 负责，不依赖用户安装 Python）：
//! - 行业归属刷新（新浪行业板块）；
//! - 历史估值分位刷新（东方财富逐日估值日报，增量、断点续传）；
//! - 候选个股公告核查（东方财富个股公告目录，近 180 天，标题规则分级）；
//! - 个股公告正文获取与云端 AI 深度研判（使用现有 AI 配置，不改写正式买卖点）。
//!
//! 这些能力替代了开发期一次性 Python 脚本；Python 脚本仅保留为离线批量构建工具。

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

use chrono::{Datelike, Duration as ChronoDuration, NaiveDate, Utc};
use serde_json::{json, Value};
use tokio::task::JoinSet;

const INDUSTRY_FILE: &str = "v2-industry.json";
const VALUATION_FILE: &str = "v2-valuation.json";
const NOTICES_FILE: &str = "v2-notices.json";
const RESEARCH_FILE: &str = "v2-deep-research.json";
const NOTICE_INDEX_FILE: &str = "v2-notices-index.json";
const EM_VALUATION_URL: &str = "https://datacenter-web.eastmoney.com/api/data/v1/get";
const EM_NOTICE_URL: &str = "https://np-anotice-stock.eastmoney.com/api/security/ann";
const EM_CONTENT_URL: &str = "https://np-cnotice-stock.eastmoney.com/api/content/ann";
const SINA_INDUSTRY_LIST: &str = "https://money.finance.sina.com.cn/q/view/newFLJK.php?param=industry";
const SINA_NODE_URL: &str = "https://vip.stock.finance.sina.com.cn/quotes_service/api/json_v2.php/Market_Center.getHQNodeData";
const RISK_TERMS: &[&str] = &["立案调查", "立案告知书", "财务造假", "终止上市", "强制退市", "债务违约", "无法表示意见", "否定意见", "破产重整", "重大违法"];
const WATCH_TERMS: &[&str] = &["诉讼", "仲裁", "监管问询", "重大风险", "重大亏损", "业绩预亏", "业绩下修", "股权质押", "商誉减值", "资产减值", "持续经营", "审计意见", "冻结"];
const MITIGATION_TERMS: &[&str] = &["不涉及", "不存在", "风险解除", "撤销退市风险", "撤回", "已结案"];

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("Mozilla/5.0")
        .build()
        .map_err(|err| format!("创建网络客户端失败: {err}"))
}

fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    let text = serde_json::to_string(value).map_err(|err| err.to_string())?;
    let staged = path.with_extension("json.tmp");
    fs::write(&staged, text).map_err(|err| format!("写入缓存失败: {err}"))?;
    fs::rename(&staged, path).map_err(|err| format!("替换缓存失败: {err}"))
}

fn today_east8() -> NaiveDate {
    (Utc::now() + ChronoDuration::hours(8)).date_naive()
}

fn latest_session(root: &Path) -> String {
    let path = root.join("market-library/daily.sqlite3");
    rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .ok()
        .and_then(|db| {
            db.query_row("SELECT value FROM meta WHERE key='latest_session'", [], |row| row.get::<_, String>(0)).ok()
        })
        .and_then(|raw| serde_json::from_str::<String>(&raw).ok().or(Some(raw)))
        .unwrap_or_default()
}

fn universe_codes(root: &Path) -> Result<Vec<String>, String> {
    let path = root.join("market-library/daily.sqlite3");
    let db = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|err| format!("读取行情库失败: {err}"))?;
    let mut statement = db.prepare("SELECT DISTINCT code FROM bars ORDER BY code").map_err(|err| err.to_string())?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0)).map_err(|err| err.to_string())?;
    Ok(rows.filter_map(Result::ok).collect())
}

#[derive(Clone)]
struct IndustryRow {
    code: String,
    name: String,
    industry: String,
    board: String,
    price: Option<f64>,
    pe: Option<f64>,
    pb: Option<f64>,
    mktcap: Option<f64>,
    nmc: Option<f64>,
}

fn opt_num(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    }
}

async fn fetch_sina_board(client: &reqwest::Client, board: &str, page: u32, delay: Duration) -> Result<Vec<IndustryRow>, String> {
    if !delay.is_zero() {
        tokio::time::sleep(delay).await;
    }
    let url = format!("{SINA_NODE_URL}?node={board}&page={page}&num=100&sort=symbol&asc=1");
    let response = client.get(&url).header("Referer", "https://vip.stock.finance.sina.com.cn/").send().await.map_err(|err| err.to_string())?;
    if !response.status().is_success() {
        return Err(format!("板块 {board} 第 {page} 页 HTTP {}", response.status()));
    }
    let text = response.text().await.map_err(|err| err.to_string())?;
    let items: Vec<Value> = serde_json::from_str(&text).unwrap_or_default();
    Ok(items
        .into_iter()
        .filter_map(|item| {
            let code = item["code"].as_str().unwrap_or("").to_string();
            if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let code_clone = code.clone();
            let _ = code_clone;
            Some(IndustryRow {
                code,
                name: item["name"].as_str().unwrap_or("").to_string(),
                industry: String::new(),
                board: board.to_string(),
                price: opt_num(&item["trade"]),
                pe: opt_num(&item["per"]),
                pb: opt_num(&item["pb"]),
                mktcap: opt_num(&item["mktcap"]),
                nmc: opt_num(&item["nmc"]),
            })
        })
        .collect())
}

/// 拉取行业归属并写入用户数据目录的 v2-industry.json（运行时可直接刷新，不依赖 Python）。
pub async fn refresh_industry(root: &Path) -> Result<Value, String> {
    let client = client()?;
    let raw = client
        .get(SINA_INDUSTRY_LIST)
        .header("Referer", "https://vip.stock.finance.sina.com.cn/")
        .send()
        .await
        .map_err(|err| format!("获取行业板块失败: {err}"))?
        .bytes()
        .await
        .map_err(|err| err.to_string())?;
    let (decoded, _, _) = encoding_rs::GB18030.decode(&raw);
    let text = decoded.to_string();
    let start = text.find('{').ok_or("行业板块返回格式异常")?;
    let end = text.rfind('}').ok_or("行业板块返回格式异常")?;
    let boards_json: Value = serde_json::from_str(&text[start..=end]).map_err(|err| format!("行业板块解析失败: {err}"))?;
    let mut boards: Vec<(String, String)> = Vec::new();
    if let Some(map) = boards_json.as_object() {
        for (key, value) in map {
            if !key.starts_with("hangye_") {
                continue;
            }
            let record = value.as_str().unwrap_or("");
            let fields: Vec<&str> = record.split(',').collect();
            if fields.len() >= 2 && !fields[1].is_empty() {
                boards.push((key.clone(), fields[1].to_string()));
            }
        }
    }
    boards.sort();
    let delay = Duration::from_millis(120);
    let mut stocks: BTreeMap<String, Value> = BTreeMap::new();
    for (index, (board, name)) in boards.iter().enumerate() {
        let mut page = 1u32;
        loop {
            let items = match fetch_sina_board(&client, board, page, delay).await {
                Ok(items) => items,
                Err(error) => return Err(format!("行业刷新在第 {} 个板块中断: {error}（已完成 {} 只，可重试）", index + 1, stocks.len())),
            };
            if items.is_empty() {
                break;
            }
            let count = items.len();
            for item in items {
                stocks.insert(
                    item.code,
                    json!({
                        "name": item.name,
                        "industry": name,
                        "board": board,
                        "price": item.price,
                        "pe": item.pe,
                        "pb": item.pb,
                        "mktcapWan": item.mktcap,
                        "nmcWan": item.nmc,
                    }),
                );
            }
            if count < 100 || page >= 30 {
                break;
            }
            page += 1;
        }
        if (index + 1) % 15 == 0 {
            eprintln!("industry boards {}/{} stocks={}", index + 1, boards.len(), stocks.len());
        }
    }
    let payload = json!({
        "builtAt": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        "source": "新浪财经行业板块（84 个行业）成分快照（Rust 运行时刷新）",
        "count": stocks.len(),
        "codes": stocks,
    });
    write_json(&root.join(INDUSTRY_FILE), &payload)?;
    Ok(json!({"builtAt": payload["builtAt"], "count": stocks.len(), "boards": boards.len()}))
}

/// 读取/更新个股公告缓存（个股级别判断，不再用全市场覆盖率门槛）。
pub fn load_notices_doc(root: &Path) -> Value {
    fs::read_to_string(root.join(NOTICES_FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_else(|| json!({"count": 0, "codes": {}}))
}

fn classify(title: &str) -> Option<&'static str> {
    let mut level = if RISK_TERMS.iter().any(|word| title.contains(word)) {
        Some("major")
    } else if WATCH_TERMS.iter().any(|word| title.contains(word)) {
        Some("watch")
    } else {
        None
    };
    if level == Some("major") && MITIGATION_TERMS.iter().any(|word| title.contains(word)) {
        level = Some("watch");
    }
    level
}

fn valid_date_prefix(value: Option<&str>) -> Option<String> {
    let text = value?.trim();
    let head = text.get(..10)?;
    NaiveDate::parse_from_str(head, "%Y-%m-%d").ok()?;
    Some(head.to_string())
}

async fn fetch_notices_one(client: &reqwest::Client, code: &str, start: &str, end: &str) -> Result<Value, String> {
    let mut findings: BTreeMap<String, Value> = BTreeMap::new();
    let mut total = 0i64;
    let mut scanned = 0usize;
    let mut complete = true;
    for page in 1..=6u32 {
        let params = [
            ("sr", "-1"), ("page_size", "100"), ("page_index", &page.to_string()), ("ann_type", "A"),
            ("client_source", "web"), ("f_node", "0"), ("s_node", "0"), ("stock_list", code),
            ("begin_time", start), ("end_time", end),
        ];
        let response = client
            .get(EM_NOTICE_URL)
            .query(&params)
            .header("Referer", "https://data.eastmoney.com/")
            .send()
            .await
            .map_err(|err| format!("公告查询失败: {err}"))?;
        if !response.status().is_success() {
            return Err(format!("公告接口 HTTP {}", response.status()));
        }
        let payload: Value = response.json().await.map_err(|err| format!("公告解析失败: {err}"))?;
        let data = &payload["data"];
        let items = data["list"].as_array().cloned().unwrap_or_default();
        total = data["total_hits"].as_i64().unwrap_or(0);
        if items.is_empty() {
            if total == 0 {
                break;
            }
            complete = false;
            break;
        }
        scanned += items.len();
        for item in &items {
            let stamp = match valid_date_prefix(item["notice_date"].as_str()) {
                Some(stamp) if stamp.as_str() >= start && stamp.as_str() <= end => stamp,
                _ => continue,
            };
            let title = item["title_ch"].as_str().or_else(|| item["title"].as_str()).unwrap_or("").trim().to_string();
            let art = item["art_code"].as_str().unwrap_or("").to_string();
            if title.is_empty() || art.is_empty() {
                continue;
            }
            let belongs = item["codes"].as_array().is_some_and(|list| {
                list.iter().any(|entry| entry["stock_code"].as_str() == Some(code))
            });
            if !belongs {
                continue;
            }
            let Some(level) = classify(&title) else { continue };
            findings.insert(
                art.clone(),
                json!({
                    "date": stamp,
                    "title": title.chars().take(180).collect::<String>(),
                    "level": level,
                    "art": art,
                    "link": format!("https://data.eastmoney.com/notices/detail/{code}/{art}.html"),
                }),
            );
        }
        if (page * 100) as i64 >= total {
            break;
        }
        if page == 6 {
            complete = false;
        }
    }
    let mut ordered: Vec<Value> = findings.into_values().collect();
    ordered.sort_by(|a, b| {
        let major_a = a["level"] == "major";
        let major_b = b["level"] == "major";
        major_b.cmp(&major_a).then_with(|| b["date"].as_str().cmp(&a["date"].as_str()))
    });
    let major = ordered.iter().filter(|item| item["level"] == "major").count();
    let watch = ordered.iter().filter(|item| item["level"] == "watch").count();
    ordered.truncate(60);
    Ok(json!({
        "from": start, "to": end, "total": total.max(0) as usize, "scanned": scanned,
        "complete": complete && total > 0 && scanned > 0,
        "fetchedAt": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        "counts": {"major": major, "watch": watch},
        "findings": ordered,
    }))
}

async fn check_notice_with_retry(client: &reqwest::Client, code: String, start: String, end: String) -> (String, Result<Value, String>) {
    tokio::time::sleep(Duration::from_millis(320)).await;
    let mut last = String::new();
    for attempt in 0..3u32 {
        match fetch_notices_one(client, &code, &start, &end).await {
            Ok(value) => return (code, Ok(value)),
            Err(error) => {
                last = error;
                tokio::time::sleep(Duration::from_secs(2 + u64::from(attempt) * 4)).await;
            }
        }
    }
    (code, Err(last))
}

/// 第二级：对候选股票按需核查近 180 天公告（东方财富个股公告目录），写入 v2-notices.json。
pub async fn check_notices(root: &Path, codes: &[String]) -> Result<Value, String> {
    let mut unique: Vec<String> = Vec::new();
    for code in codes {
        let code = code.trim().to_string();
        if code.len() == 6 && code.chars().all(|c| c.is_ascii_digit()) && !unique.contains(&code) {
            unique.push(code);
        }
    }
    unique.truncate(80);
    if unique.is_empty() {
        return Err("没有可核查的 6 位股票代码".into());
    }
    let client = client()?;
    let today = today_east8();
    let end = today.format("%Y-%m-%d").to_string();
    let start = (today - ChronoDuration::days(180)).format("%Y-%m-%d").to_string();
    let allowed: std::collections::HashSet<String> = universe_codes(root)?.into_iter().collect();
    let session = latest_session(root);
    let mut doc = load_notices_doc(root);
    if !doc["codes"].is_object() {
        doc["codes"] = json!({});
    }
    let mut checked = Vec::new();
    let mut failed: Vec<Value> = Vec::new();
    // 分 4 并发批次，遵守数据源访问限制。
    let mut join = JoinSet::new();
    let mut pending = unique.into_iter();
    let mut in_flight = 0usize;
    loop {
        while in_flight < 4 {
            let Some(code) = pending.next() else { break };
            if !allowed.contains(&code) {
                failed.push(json!({"code": code, "error": "行情库没有该代码"}));
                continue;
            }
            let client = client.clone();
            let start = start.clone();
            let end = end.clone();
            join.spawn(async move { check_notice_with_retry(&client, code, start, end).await });
            in_flight += 1;
        }
        let Some(result) = join.join_next().await else { break };
        in_flight = in_flight.saturating_sub(1);
        match result {
            Ok((code, Ok(entry))) => {
                doc["codes"][&code] = entry;
                checked.push(code);
            }
            Ok((code, Err(error))) => failed.push(json!({"code": code, "error": error})),
            Err(error) => failed.push(json!({"error": format!("任务失败: {error}")})),
        }
    }
    let count = universe_codes(root).map(|list| list.len()).unwrap_or(0);
    let valid = doc["codes"].as_object().map(|map| map.values().filter(|entry| entry["error"].is_null()).count()).unwrap_or(0);
    doc["builtAt"] = json!(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
    doc["source"] = json!("东方财富个股公告目录（按候选/研判个股按需核查，近 180 天，标题规则分级）");
    doc["session"] = json!(session);
    doc["from"] = json!(start);
    doc["to"] = json!(end);
    doc["count"] = json!(count);
    write_json(&root.join(NOTICES_FILE), &doc)?;
    Ok(json!({"checked": checked, "failed": failed, "covered": valid, "declared": count, "windowFrom": start, "windowTo": end}))
}

/// 第一级：全市场公告按日期增量获取，建立统一公告索引（标题规则分级）。
/// 与第二级「候选个股 180 天完整核查」互补：索引用于每日增量扫描，不替代候选个股完整核查。
pub async fn refresh_notice_index(root: &Path, days: Option<u32>) -> Result<Value, String> {
    let days = days.unwrap_or(5).clamp(1, 30);
    let today = today_east8();
    let end = today.format("%Y-%m-%d").to_string();
    let start = (today - ChronoDuration::days(i64::from(days - 1))).format("%Y-%m-%d").to_string();
    let client = client()?;
    let mut findings: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();
    let mut total = 0i64;
    let mut scanned = 0usize;
    let mut complete = true;
    let mut issue: Option<String> = None;
    for page in 1..=150u32 {
        let params = [
            ("sr", "-1"), ("page_size", "100"), ("page_index", &page.to_string()), ("ann_type", "A"),
            ("client_source", "web"), ("f_node", "0"), ("s_node", "0"),
            ("begin_time", start.as_str()), ("end_time", end.as_str()),
        ];
        let response = match client.get(EM_NOTICE_URL).query(&params).header("Referer", "https://data.eastmoney.com/").send().await {
            Ok(response) => response,
            Err(error) => { issue = Some(error.to_string()); complete = false; break; }
        };
        if !response.status().is_success() {
            issue = Some(format!("HTTP {}", response.status()));
            complete = false;
            break;
        }
        let payload: Value = match response.json().await {
            Ok(value) => value,
            Err(error) => { issue = Some(error.to_string()); complete = false; break; }
        };
        let items = payload["data"]["list"].as_array().cloned().unwrap_or_default();
        total = payload["data"]["total_hits"].as_i64().unwrap_or(total);
        if items.is_empty() {
            break;
        }
        scanned += items.len();
        for item in &items {
            let stamp = valid_date_prefix(item["notice_date"].as_str()).unwrap_or_default();
            if stamp.is_empty() || stamp < start || stamp > end {
                continue;
            }
            let title = item["title_ch"].as_str().or_else(|| item["title"].as_str()).unwrap_or("").trim().to_string();
            let art = item["art_code"].as_str().unwrap_or("").to_string();
            let Some(level) = classify(&title) else { continue };
            if art.is_empty() {
                continue;
            }
            if let Some(list) = item["codes"].as_array() {
                for entry in list {
                    let code = entry["stock_code"].as_str().unwrap_or("");
                    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
                        continue;
                    }
                    findings.entry(code.to_string()).or_default().insert(
                        art.clone(),
                        json!({
                            "date": stamp, "title": title.chars().take(180).collect::<String>(), "level": level,
                            "art": art, "link": format!("https://data.eastmoney.com/notices/detail/{code}/{art}.html"),
                        }),
                    );
                }
            }
        }
        if (page * 100) as i64 >= total {
            break;
        }
        if page == 150 {
            complete = false;
        }
    }
    let mut codes: BTreeMap<String, Value> = BTreeMap::new();
    for (code, map) in findings {
        let mut list: Vec<Value> = map.into_values().collect();
        list.sort_by(|a, b| {
            (b["level"] == "major").cmp(&(a["level"] == "major")).then_with(|| b["date"].as_str().cmp(&a["date"].as_str()))
        });
        let major = list.iter().filter(|item| item["level"] == "major").count();
        let watch = list.iter().filter(|item| item["level"] == "watch").count();
        codes.insert(code, json!({"counts": {"major": major, "watch": watch}, "findings": list}));
    }
    let payload = json!({
        "builtAt": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        "source": "东方财富全市场公告目录（按日期增量，标题规则分级）",
        "from": start, "to": end, "total": total.max(0), "scanned": scanned,
        "complete": complete && issue.is_none(),
        "issue": issue,
        "codes": codes,
    });
    write_json(&root.join(NOTICE_INDEX_FILE), &payload)?;
    Ok(json!({
        "from": start, "to": end, "total": payload["total"], "scanned": scanned,
        "complete": payload["complete"], "issue": payload["issue"],
        "codesWithRisk": payload["codes"].as_object().map(|map| map.len()).unwrap_or(0),
    }))
}

fn strip_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"")
        .split_whitespace().collect::<Vec<_>>().join(" ")
}

async fn fetch_notice_content(client: &reqwest::Client, art: &str) -> Result<(String, Vec<Value>), String> {
    let response = client
        .get(EM_CONTENT_URL)
        .query(&[("art_code", art), ("client_source", "web"), ("page_index", "1")])
        .header("Referer", "https://data.eastmoney.com/")
        .send()
        .await
        .map_err(|err| err.to_string())?;
    let payload: Value = response.json().await.map_err(|err| err.to_string())?;
    let data = &payload["data"];
    let html = data["notice_content"].as_str().unwrap_or("");
    let text = strip_tags(html);
    // 附件：保存 PDF/文件链接与大小元数据；不解析附件全文，界面与研判提示会如实标注。
    let attachments: Vec<Value> = data["attach_list"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|item| {
                    let url = item["attach_url"].as_str()?;
                    Some(json!({
                        "seq": item["seq"], "type": item["attach_type"],
                        "sizeKb": item["attach_size"], "url": url,
                    }))
                })
                .collect()
        })
        .unwrap_or_default();
    if text.is_empty() && attachments.is_empty() {
        return Err("公告正文为空且无附件元数据".into());
    }
    Ok((text.chars().take(5000).collect(), attachments))
}

/// 十五五政策参考（本地整理自官方公开文件，仅作信息展示，不参与评分）。
pub const POLICY_REFERENCE: &str = "《中共中央关于制定国民经济和社会发展第十五个五年规划的建议》（2025-10-23 二十届四中全会通过，2025-10-28 新华社受权全文播发，中国政府网 https://www.gov.cn/zhengce/202510/content_7046050.htm）。官方公开要点：1) 建设现代化产业体系，把发展经济着力点放在实体经济，坚持智能化、绿色化、融合化，保持制造业合理比重；2) 培育壮大新兴产业和未来产业（量子科技、生物制造、氢能和核聚变能、脑机接口、具身智能、第六代移动通信）；3) 全面实施「人工智能+」行动；4) 加快高水平科技自立自强，催生新质生产力；5) 建设强大国内市场、扩大内需、全国统一大市场；6) 经济社会发展全面绿色转型（碳达峰碳中和）；7) 统筹发展和安全（粮食能源资源产业链供应链安全、战略性矿产、房地产/地方债/中小金融机构风险化解）；8) 农业农村现代化与乡村振兴；9) 区域协调发展与新型城镇化；10) 文化强国与民生保障。仅为公开要点摘录，不含具体补贴/订单金额，不代表任何公司已受益；须区分已形成收入/已布局/潜在受益/仅概念/资料不足。";

async fn fetch_financial_reports(client: &reqwest::Client, code: &str) -> Value {
    let filter = format!("(SECURITY_CODE=\"{code}\")");
    let mut results: Vec<Value> = Vec::new();
    for report_name in ["RPT_DMSK_FN_INCOME", "RPT_DMSK_FN_CASHFLOW"] {
        let params = [
            ("reportName", report_name), ("columns", "ALL"), ("pageSize", "12"), ("pageNumber", "1"),
            ("source", "WEB"), ("client", "WEB"), ("sortColumns", "REPORT_DATE"), ("sortTypes", "-1"), ("filter", filter.as_str()),
        ];
        let rows = match client.get(EM_VALUATION_URL).query(&params).header("Referer", "https://data.eastmoney.com/").send().await {
            Ok(response) => match response.json::<Value>().await {
                Ok(payload) => payload["result"]["data"].as_array().cloned().unwrap_or_default(),
                Err(_) => Vec::new(),
            },
            Err(_) => Vec::new(),
        };
        results.push(json!({"reportName": report_name, "rows": rows.iter().take(10).map(|row| json!({
            "reportDate": valid_date_prefix(row["REPORT_DATE"].as_str()),
            "totalOperatingIncome": row["TOTAL_OPERATE_INCOME"].as_f64(),
            "parentNetProfit": row["PARENT_NETPROFIT"].as_f64(),
            "parentNetProfitYoYPercent": row["PARENT_NETPROFIT_RATIO"].as_f64(),
            "operatingCashFlowNet": row["NETCASH_OPERATE"].as_f64(),
            "operatingCashFlowYoYPercent": row["NETCASH_OPERATE_RATIO"].as_f64(),
        })).collect::<Vec<_>>()}));
    }
    let balance_params = [
        ("reportName", "RPT_DMSK_FN_BALANCE"), ("columns", "ALL"), ("pageSize", "8"), ("pageNumber", "1"),
        ("source", "WEB"), ("client", "WEB"), ("sortColumns", "REPORT_DATE"), ("sortTypes", "-1"), ("filter", filter.as_str()),
    ];
    let balance_rows = match client.get(EM_VALUATION_URL).query(&balance_params).header("Referer", "https://data.eastmoney.com/").send().await {
        Ok(response) => match response.json::<Value>().await {
            Ok(payload) => payload["result"]["data"]
                .as_array()
                .map(|rows| rows.iter().map(|row| json!({
                    "reportDate": valid_date_prefix(row["REPORT_DATE"].as_str()),
                    "totalAssets": row["TOTAL_ASSETS"].as_f64(),
                    "totalLiabilities": row["TOTAL_LIABILITIES"].as_f64(),
                    "totalEquity": row["TOTAL_EQUITY"].as_f64(),
                    "debtAssetRatioPercent": row["DEBT_ASSET_RATIO"].as_f64(),
                    "totalAssetsYoYPercent": row["TOTAL_ASSETS_RATIO"].as_f64(),
                    "totalLiabYoYPercent": row["TOTAL_LIAB_RATIO"].as_f64(),
                })).collect::<Vec<_>>())
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        },
        Err(_) => Vec::new(),
    };
    json!({
        "source": "东方财富数据中心 RPT_DMSK_FN_INCOME / RPT_DMSK_FN_CASHFLOW / RPT_DMSK_FN_BALANCE（最近 8~10 期）",
        "income_and_cashflow": results,
        "balance_sheet": balance_rows,
        "note": "按报告期倒序；含营收、归母净利、经营现金流净额及同比，以及总资产/总负债/净资产/资产负债率；不含分产品收入明细；一季报/中报/三季报为累计数",
    })
}

async fn fetch_business_review(client: &reqwest::Client, code: &str) -> Value {
    let filter = format!("(SECURITY_CODE=\"{code}\")");
    let params = [
        ("reportName", "RPT_F10_OP_BUSINESSANALYSIS"), ("columns", "ALL"), ("pageSize", "3"), ("pageNumber", "1"),
        ("source", "WEB"), ("client", "WEB"), ("sortColumns", "REPORT_DATE"), ("sortTypes", "-1"), ("filter", filter.as_str()),
    ];
    let rows = match client.get(EM_VALUATION_URL).query(&params).header("Referer", "https://data.eastmoney.com/").send().await {
        Ok(response) => match response.json::<Value>().await {
            Ok(payload) => payload["result"]["data"].as_array().cloned().unwrap_or_default(),
            Err(_) => Vec::new(),
        },
        Err(_) => Vec::new(),
    };
    let periods: Vec<Value> = rows.iter().filter_map(|row| {
        let review = row["BUSINESS_REVIEW"].as_str().unwrap_or("");
        let future = row["FUTURE_EXPECT"].as_str().unwrap_or("");
        let composition = row["MAIN_BUSINESS_COMPOSITION"].as_str().unwrap_or("");
        if review.is_empty() && future.is_empty() && composition.is_empty() {
            return None;
        }
        Some(json!({
            "reportName": row["REPORT_NAME"],
            "reportDate": valid_date_prefix(row["REPORT_DATE"].as_str()),
            "businessReview": review.chars().take(2600).collect::<String>(),
            "futureExpect": future.chars().take(1600).collect::<String>(),
            "mainBusinessComposition": composition.chars().take(1200).collect::<String>(),
        }))
    }).collect();
    json!({
        "source": "东方财富 F10 主营构成/经营评述 RPT_F10_OP_BUSINESSANALYSIS（公司定期报告原文摘录）",
        "periods": periods,
        "note": if periods.is_empty() { "未取得公司经营评述/行业情况原文，资料不足" } else { "来自公司定期报告原文的行业形势、主营业务、经营情况与管理层展望摘录；可能不含完整分产品收入表" },
    })
}

fn extract_pdf_text(bytes: &[u8]) -> Result<(String, usize, usize), String> {
    if bytes.len() > 12 * 1024 * 1024 {
        return Err("PDF 超过 12MB，未读取".into());
    }
    let doc = lopdf::Document::load_mem(bytes).map_err(|err| format!("PDF 解析失败: {err}"))?;
    if doc.is_encrypted() {
        return Err("PDF 已加密，未读取".into());
    }
    let pages = doc.get_pages();
    let total_pages = pages.len();
    let mut text = String::new();
    // 不再机械限定前4页：按页顺序提取全部页，直到达到总字数上限 18000 字或 40 页；文本过长时分段检索关键章节。
    for page in pages.keys().take(40) {
        if let Ok(chunk) = doc.extract_text_with_limit(&[*page], 3 * 1024 * 1024) {
            text.push_str(&chunk);
            text.push('\n');
        }
        if text.chars().count() >= 18000 {
            break;
        }
    }
    let cleaned = text.split_whitespace().collect::<Vec<_>>().join(" ");
    Ok((cleaned.chars().take(18000).collect(), total_pages, bytes.len()))
}

async fn fetch_pdf_attachment(client: &reqwest::Client, url: &str) -> Value {
    let response = match client.get(url).header("Referer", "https://data.eastmoney.com/").timeout(Duration::from_secs(25)).send().await {
        Ok(response) => response,
        Err(error) => return json!({"pdfStatus": format!("下载失败：{error}"), "pdfChars": 0, "pdfPages": 0, "pdfText": ""}),
    };
    if !response.status().is_success() {
        return json!({"pdfStatus": format!("下载失败：HTTP {}", response.status()), "pdfChars": 0, "pdfPages": 0, "pdfText": ""});
    }
    let bytes = match response.bytes().await {
        Ok(bytes) => bytes.to_vec(),
        Err(error) => return json!({"pdfStatus": format!("下载失败：{error}"), "pdfChars": 0, "pdfPages": 0, "pdfText": ""}),
    };
    let size = bytes.len();
    match tokio::task::spawn_blocking(move || extract_pdf_text(&bytes)).await {
        Ok(Ok((text, pages, bytes_len))) => {
            let chars = text.chars().count();
            let status = if chars == 0 {
                "未提取到文字（可能为扫描件、图片型 PDF 或特殊字体编码），未读取附件内容".to_string()
            } else {
                format!("已提取文字 {chars} 字（共 {pages} 页，PDF {bytes_len} 字节；最多 18000 字/40 页供研判）")
            };
            json!({"pdfStatus": status, "pdfChars": chars, "pdfPages": pages, "pdfBytes": size, "pdfText": text})
        }
        Ok(Err(error)) => json!({"pdfStatus": error, "pdfChars": 0, "pdfPages": 0, "pdfBytes": size, "pdfText": ""}),
        Err(error) => json!({"pdfStatus": format!("PDF 解析线程失败：{error}"), "pdfChars": 0, "pdfPages": 0, "pdfBytes": size, "pdfText": ""}),
    }
}


fn key_excerpts(text:&str)->Vec<String>{
    let words=["收入","利润","现金流","负债","诉讼","仲裁","减值","立案","调查","处罚","订单","中标","合同","补贴","产能","投产","扩产","价格","行业","十五五","停产","亏损","问询","回复","担保","质押","退市","风险"];
    let mut sentences:Vec<(usize,String)>=text.split(|c|c=='。'||c=='；'||c=='\n').filter(|s|s.len()>8).map(|s|{let score=words.iter().filter(|w|s.contains(**w)).count();(score,s.trim().chars().take(220).collect::<String>())}).filter(|(s,_)|*s>0).collect();
    sentences.sort_by(|a,b|b.0.cmp(&a.0));
    sentences.into_iter().take(6).map(|(_,s)|s).collect()
}

async fn fetch_extra_docs(client:&reqwest::Client,code:&str,start:&str,end:&str,exclude:&[String],keywords:&[&str],reason:&str,limit:usize)->Vec<Value>{
    let mut out=Vec::new(); let mut candidates:BTreeMap<String,Value>=BTreeMap::new();
    for page in 1..=2u32{
        let page_text=page.to_string();
        let params=[("sr","-1"),("page_size","100"),("page_index",page_text.as_str()),("ann_type","A"),("client_source","web"),("f_node","0"),("s_node","0"),("stock_list",code),("begin_time",start),("end_time",end)];
        let Ok(resp)=client.get(EM_NOTICE_URL).query(&params).header("Referer","https://data.eastmoney.com/").send().await else{break};
        let Ok(payload)=resp.json::<Value>().await else{break};
        let items=payload["data"]["list"].as_array().cloned().unwrap_or_default();
        if items.is_empty(){break}
        let total=payload["data"]["total_hits"].as_i64().unwrap_or(0); let n=items.len();
        for item in items{
            let art=item["art_code"].as_str().unwrap_or("").to_string(); let title=item["title_ch"].as_str().or_else(||item["title"].as_str()).unwrap_or("").to_string();
            if art.is_empty()||title.is_empty()||exclude.contains(&art)||candidates.contains_key(&art){continue}
            if !keywords.iter().any(|k|title.contains(k)){continue}
            let Some(stamp)=valid_date_prefix(item["notice_date"].as_str()) else{continue};
            let belongs=item["codes"].as_array().is_some_and(|l|l.iter().any(|c|c["stock_code"].as_str()==Some(code)));
            if !belongs{continue}
            candidates.insert(art.clone(),json!({"date":stamp,"title":title.chars().take(180).collect::<String>(),"level":"evidence","art":art,"link":format!("https://data.eastmoney.com/notices/detail/{code}/{art}.html")}));
        }
        if (page as usize)*100>=total as usize{break}
    }
    let mut chosen:Vec<Value>=candidates.into_values().collect(); chosen.sort_by(|a,b|b["date"].as_str().cmp(&a["date"].as_str())); chosen.truncate(limit);
    for item in chosen{
        let art=item["art"].as_str().unwrap_or("").to_string();
        let (content,mut attachments)=fetch_notice_content(client,&art).await.unwrap_or_else(|e|(format!("（正文抓取失败：{e}）"),Vec::new()));
        for i in 0..attachments.len().min(1){ if let Some(url)=attachments[i]["url"].as_str().map(|s|s.to_string()){ let pdf=fetch_pdf_attachment(client,&url).await; if let Some(obj)=attachments[i].as_object_mut(){ for (k,v) in pdf.as_object().cloned().unwrap_or_default(){obj.insert(k,v);} } } }
        let pdf_text=attachments.iter().filter_map(|a|a["pdfText"].as_str()).collect::<Vec<_>>().join(" ");
        let excerpts=key_excerpts(&format!("{content} {pdf_text}"));
        out.push(json!({"date":item["date"],"title":item["title"],"level":"evidence","art":art,"link":item["link"],"reason":reason,"content":content,"attachments":attachments,"keyExcerpts":excerpts}));
    }
    out
}

/// 第三级：个股深度研究资料 —— 拉取重要公告正文（真实资料），连同本地估值/行业/买点事实交给云端 AI。
pub async fn deep_research(root: &Path, code: &str) -> Result<Value, String> {
    let code = code.trim().to_string();
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Err("请输入 6 位股票代码".into());
    }
    let client = client()?;
    // 确保该股公告已核查（个股级别）。
    let _ = check_notices(root, std::slice::from_ref(&code)).await?;
    let doc = load_notices_doc(root);
    let entry = doc["codes"][&code].clone();
    if entry.is_null() || !entry["error"].is_null() {
        return Err("该股公告目录获取失败，资料不足，暂不能做深度研判".into());
    }
    let findings = entry["findings"].as_array().cloned().unwrap_or_default();
    let mut docs: Vec<Value> = Vec::new();
    for item in findings.iter().take(4) {
        let art = item["art"].as_str().unwrap_or("");
        if art.is_empty() {
            continue;
        }
        let (content, mut attachments) = fetch_notice_content(&client, art).await.unwrap_or_else(|error| (format!("（正文抓取失败：{error}）"), Vec::new()));
        // 对重要公告的前 2 个 PDF 附件实际下载并提取文本；扫描件/加密/失败都写入 pdfStatus 明示未读取内容。
        for index in 0..attachments.len().min(2) {
            let Some(url) = attachments[index]["url"].as_str().map(|text| text.to_string()) else { continue };
            let pdf = fetch_pdf_attachment(&client, &url).await;
            if let Some(obj) = attachments[index].as_object_mut() {
                for (key, value) in pdf.as_object().cloned().unwrap_or_default() {
                    obj.insert(key, value);
                }
            }
        }
        docs.push(json!({
            "date": item["date"], "title": item["title"], "level": item["level"],
            "art": art, "link": item["link"], "attachments": attachments,
            "content": if content.is_empty() { "（未取得正文，请打开原文链接查看）".to_string() } else { content },
        }));
    }
    // 对初始公告提取关键章节；发现重大风险关键词时主动补充“后续进展/结果/回复”类公告；另主动检索订单/产能/价格/补贴等业务证据。
    for doc in docs.iter_mut(){
        let content=doc["content"].as_str().unwrap_or("");
        let pdf=doc["attachments"].as_array().cloned().unwrap_or_default().iter().filter_map(|a|a["pdfText"].as_str()).collect::<Vec<_>>().join(" ");
        let excerpts=key_excerpts(&format!("{content} {pdf}"));
        if let Some(obj)=doc.as_object_mut(){obj.insert("keyExcerpts".into(),json!(excerpts));}
    }
    let existing_arts:Vec<String>=docs.iter().filter_map(|d|d["art"].as_str().map(|s|s.to_string())).collect();
    let window_end=entry["to"].as_str().map(|s|s.to_string()).unwrap_or_else(||today_east8().format("%Y-%m-%d").to_string());
    let window_start=entry["from"].as_str().map(|s|s.to_string()).unwrap_or_else(||(today_east8()-ChronoDuration::days(180)).format("%Y-%m-%d").to_string());
    let risk_text=docs.iter().map(|d|format!("{} {}",d["title"].as_str().unwrap_or(""),d["content"].as_str().unwrap_or(""))).collect::<Vec<_>>().join(" ");
    let follow_terms=["进展","结果","回复","问询","处罚","判决","执行","受理","整改","进展公告"];
    let follow_docs = if ["立案","调查","诉讼","仲裁","处罚","问询","减值","违约","冻结","退市","亏损"].iter().any(|k|risk_text.contains(k)) {
        fetch_extra_docs(&client,&code,&window_start,&window_end,&existing_arts,&follow_terms,"重大风险后续进展",2).await
    } else { Vec::new() };
    let business_terms=["订单","中标","合同","补贴","产能","投产","扩产","价格","经营","业绩","合作","研发","投资者关系"];
    let business_docs=fetch_extra_docs(&client,&code,&window_start,&window_end,&existing_arts,&business_terms,"业务/行业/政策受益证据",3).await;
    let financials = fetch_financial_reports(&client, &code).await;
    let business_review = fetch_business_review(&client, &code).await;
    let analysis = crate::stock_research::v2_backtest::stock_analysis(root, &code, None)?;
    let industry = fs::read_to_string(root.join(INDUSTRY_FILE)).ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value["codes"].get(code.as_str()).cloned());
    let quote = json!({
        "name": analysis["name"], "lastClose": analysis["lastClose"], "through": analysis["through"],
        "drawdown120": analysis["drawdown120"], "drawdown250": analysis["drawdown250"],
        "pricePercentile": analysis["pricePercentile"],
        "valuation": analysis["valuation"],
        "notices": analysis["notices"],
        "researchState": analysis["finalState"],
        "productionAlgorithm": analysis["production"],
    });
    let cfg = crate::deepseek_client::load_ai_config();
    if cfg.api_key.trim().is_empty() {
        return Err("尚未配置云端 AI 密钥，已取得公告资料但无法生成 AI 深度研判".into());
    }
    let system = "你是严谨的 A 股基本面与政策研究助手。只能依据用户提供的真实资料与本地事实作答；资料不足必须明确写「资料不足」，不得编造收入、利润、现金流、政策文件或公告内容。不得给出新的买卖点，不得改写正式历史买卖点；十五五关联必须区分「已形成收入 / 已布局 / 潜在受益 / 仅概念 / 资料不足」，并说明依据。输出中文 Markdown，总篇幅控制在 900~1300 字，使用简洁条目；结构固定为：1 行业前景（3-5年）2 公司真实业务 3 行业好/公司受益/价格值得三分法 4 十五五关联与依据 5 收入利润现金流质量（资料不足要写）6 夕阳行业或技术替代风险 7 公告重大风险核查（区分已确认重大风险/已完成必要核查暂未发现重大风险/资料不足尚不能排除风险）8 关键跟踪指标与失效条件。";
    let user_payload = json!({
        "code": code,
        "quote_and_local_facts": quote,
        "industry": industry,
        "announcement_documents": docs.iter().map(|d| json!({"date":d["date"],"title":d["title"],"level":d["level"],"link":d["link"],"keyExcerpts":d["keyExcerpts"],"content":d["content"].as_str().unwrap_or("").chars().take(1200).collect::<String>()})).collect::<Vec<_>>(),
        "risk_followup_documents": follow_docs.iter().map(|d| json!({"date":d["date"],"title":d["title"],"reason":d["reason"],"link":d["link"],"keyExcerpts":d["keyExcerpts"],"content":d["content"].as_str().unwrap_or("").chars().take(1200).collect::<String>()})).collect::<Vec<_>>(),
        "business_evidence_documents": business_docs.iter().map(|d| json!({"date":d["date"],"title":d["title"],"reason":d["reason"],"link":d["link"],"keyExcerpts":d["keyExcerpts"],"content":d["content"].as_str().unwrap_or("").chars().take(1200).collect::<String>()})).collect::<Vec<_>>(),
        "independent_industry_evidence_boundary": "本地未接入独立第三方行业供需/产能/产品价格数据库；如行业数据只来自公司定期报告（管理层表述），必须标明来源局限，不得当作独立第三方证据",
        "financial_reports": financials,
        "business_review": business_review,
        "policy_reference": POLICY_REFERENCE,
        "notice_catalog_complete": entry["complete"],
        "notice_window": {"from": entry["from"], "to": entry["to"]},
        "instruction": "请基于以上真实公告正文/PDF附件摘录、风险后续公告、业务证据公告、公司定期报告经营评述与行业情况、财务报表、本地估值/行情事实做主动深度研究；必须明确回答：1 公司是否值得关注 2 当前价格贵不贵 3 值博率是否有合理依据 4 股价下跌是否有基本面恶化原因 5 是否存在重大基本面风险（含金额、进展、一次性或长期影响）6 应该继续等待吗 7 需要等待什么价格或条件；每个关键判断标注[已核实事实]/[基于证据的分析]/[不确定推断]/[资料不足]，缺第三方行业数据要如实说明；行业供需、产能、公司主营业务与政策受益必须引用这些材料，缺证写资料不足；公告正文只是摘录，若需附件/完整原文请注明资料不足。十五五部分必须只依据 policy_reference 的官方要点摘录 + 公司公告/财报公开信息判断，区分已形成收入/已布局/潜在受益/仅概念/资料不足并给出依据；没有证据就写资料不足，不得把概念当作业绩。"
    });
    let body = json!({
        "model": cfg.model,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user_payload.to_string()},
        ],
        "temperature": 0.2,
        "max_tokens": 2200,
    });
    let reply = crate::ai_provider::chat(&cfg, body, 150).await?;
    let markdown = reply["choices"][0]["message"]["content"].as_str().unwrap_or("").to_string();
    if markdown.trim().is_empty() {
        return Err("云端 AI 未返回有效内容".into());
    }
    let mut cache = fs::read_to_string(root.join(RESEARCH_FILE)).ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_else(|| json!({"codes": {}}));
    if !cache["codes"].is_object() {
        cache["codes"] = json!({});
    }
    let record = json!({
        "code": code,
        "markdown": markdown,
        "model": cfg.model,
        "provider": cfg.provider,
        "generatedAt": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        "documents": docs.iter().map(|doc| json!({
            "date": doc["date"], "title": doc["title"], "level": doc["level"], "art": doc["art"], "link": doc["link"],
            "chars": doc["content"].as_str().map(|t| t.chars().count()).unwrap_or(0),
            "attachments": doc["attachments"].as_array().map(|list| list.iter().map(|item| json!({
                "seq": item["seq"], "type": item["type"], "sizeKb": item["sizeKb"], "url": item["url"],
                "pdfStatus": item["pdfStatus"], "pdfChars": item["pdfChars"], "pdfPages": item["pdfPages"],
            })).collect::<Vec<_>>()).unwrap_or_default(),
        })).collect::<Vec<_>>(),
        "attachmentCount": docs.iter().map(|doc| doc["attachments"].as_array().map(|a| a.len()).unwrap_or(0)).sum::<usize>(),
        "attachmentParsedChars": docs.iter().flat_map(|doc| doc["attachments"].as_array().cloned().unwrap_or_default()).map(|item| item["pdfChars"].as_u64().unwrap_or(0) as usize).sum::<usize>(),
        "attachmentBoundary": "对重要公告的 PDF 附件实际下载并用 lopdf 逐页提取文字（最多 40 页/18000 字）；扫描件、加密或解析失败会在 pdfStatus 标明未读取，不谎称已读附件",
        "docCount": docs.len(),
        "noticeComplete": entry["complete"],
        "noticeCounts": entry["counts"],
        "note": "AI 深度研判只作基本面/政策/公告解释，不生成或改写买卖点，不计入选股评分与排序",
    });
    cache["codes"][&code] = record;
    cache["updatedAt"] = json!(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
    write_json(&root.join(RESEARCH_FILE), &cache)?;
    Ok(json!({"code": code, "markdown": cache["codes"][&code]["markdown"], "record": cache["codes"][&code], "documents": docs}))
}

pub fn saved_research(root: &Path, code: &str) -> Value {
    fs::read_to_string(root.join(RESEARCH_FILE)).ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|cache| cache["codes"][code].clone())
        .filter(|value| !value.is_null())
        .unwrap_or(Value::Null)
}

// ---------- 估值分位刷新（Rust 端口，与开发脚本同一口径） ----------

fn parse_date(value: &str) -> Option<NaiveDate> {
    let head = value.get(..10)?;
    NaiveDate::parse_from_str(head, "%Y-%m-%d").ok()
}

fn x_years(day: NaiveDate, years: i32) -> NaiveDate {
    NaiveDate::from_ymd_opt(day.year() - years, day.month(), day.day())
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(day.year() - years, day.month(), 28).unwrap_or(day))
}

fn percentile_center(series: &[f64], value: Option<f64>) -> Option<f64> {
    let value = value?;
    if series.is_empty() || !value.is_finite() || !(value > 0.0) {
        return None;
    }
    let mut sorted = series.to_vec();
    sorted.sort_by(f64::total_cmp);
    let low = sorted.partition_point(|item| *item < value - 1e-8);
    let high = sorted.partition_point(|item| *item <= value + 1e-8);
    Some((low as f64 + high as f64) / (2.0 * sorted.len() as f64))
}

fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    Some(if sorted.len() % 2 == 1 { sorted[mid] } else { (sorted[mid - 1] + sorted[mid]) / 2.0 })
}

fn round4(value: Option<f64>) -> Value {
    match value {
        Some(number) if number.is_finite() => json!((number * 10_000.0).round() / 10_000.0),
        _ => Value::Null,
    }
}

fn positive(value: Option<f64>) -> Option<f64> {
    value.filter(|number| number.is_finite() && *number > 0.0)
}

fn summarize_valuation(_code: &str, rows: &[(String, Option<f64>, Option<f64>, Option<f64>, Option<f64>)], session: &str) -> Value {
    let Some((last_date, _last_pe, _last_pb, _last_ps, last_price)) = rows.last() else {
        return json!({"error": "估值日报为空"});
    };
    let as_of = parse_date(last_date).unwrap_or_else(|| today_east8());
    let last = rows.last().unwrap();
    let pe_now = last.1;
    let pb_now = last.2;
    let pe_negative = pe_now.is_some_and(|value| value <= 0.0);
    let stale = parse_date(session).is_some_and(|day| (day - as_of).num_days() > 10);
    let prior = &rows[..rows.len().saturating_sub(1)];
    let mut windows = serde_json::Map::new();
    for years in [3i32, 5, 10] {
        let cutoff = x_years(as_of, years);
        let window: Vec<&(String, Option<f64>, Option<f64>, Option<f64>, Option<f64>)> = prior
            .iter()
            .filter(|row| {
                parse_date(&row.0).is_some_and(|day| day >= cutoff && day < as_of)
            })
            .collect();
        let first_ok = window.first().and_then(|row| parse_date(&row.0)).is_some_and(|day| day <= cutoff + ChronoDuration::days(14));
        let mut entry = serde_json::Map::new();
        for (field, index, current) in [("pe", 1usize, pe_now), ("pb", 2usize, pb_now)] {
            let values: Vec<f64> = window
                .iter()
                .filter_map(|row| positive(match index { 1 => row.1, _ => row.2 }))
                .collect();
            let complete = first_ok && values.len() >= (years as usize) * 150;
            let pct = if current.is_some_and(|value| value > 0.0) {
                percentile_center(&values, current)
            } else {
                None
            };
            entry.insert(
                field.to_string(),
                json!({
                    "percentile": round4(pct),
                    "samples": values.len(),
                    "complete": complete,
                    "median": round4(median(&values)),
                }),
            );
        }
        windows.insert(years.to_string(), Value::Object(entry));
    }
    json!({
        "asOf": as_of.format("%Y-%m-%d").to_string(),
        "stale": stale,
        "pe": round4(pe_now),
        "pb": round4(pb_now),
        "ps": round4(last.3),
        "price": round4(*last_price),
        "peNegative": pe_negative,
        "rows": rows.len(),
        "from": rows.first().map(|row| row.0.clone()).unwrap_or_default(),
        "windows": windows,
    })
}

type ValuationRow = (String, Option<f64>, Option<f64>, Option<f64>, Option<f64>);
async fn fetch_valuation_one(client: &reqwest::Client, code: String) -> (String, Result<Vec<ValuationRow>, String>) {
    let mut rows: Vec<ValuationRow> = Vec::new();
    let mut last_error = String::new();
    for attempt in 0..3u32 {
        rows.clear();
        let mut ok = true;
        for page in 1..=2u32 {
            let filter = format!("(SECURITY_CODE=\"{code}\")(TRADE_DATE>='2016-01-01')");
            let params = [
                ("reportName", "RPT_VALUEANALYSIS_DET"),
                ("columns", "SECURITY_CODE,TRADE_DATE,PE_TTM,PB_MRQ,PS_TTM,CLOSE_PRICE,TOTAL_MARKET_CAP"),
                ("sortColumns", "TRADE_DATE"), ("sortTypes", "-1"), ("source", "WEB"), ("client", "WEB"),
                ("pageSize", "5000"), ("pageNumber", &page.to_string()), ("filter", &filter),
            ];
            let response = match client.get(EM_VALUATION_URL).query(&params).header("Referer", "https://data.eastmoney.com/").send().await {
                Ok(response) => response,
                Err(error) => { last_error = error.to_string(); ok = false; break; }
            };
            if !response.status().is_success() {
                last_error = format!("HTTP {}", response.status());
                ok = false;
                break;
            }
            let payload: Value = match response.json().await {
                Ok(value) => value,
                Err(error) => { last_error = error.to_string(); ok = false; break; }
            };
            let result = &payload["result"];
            let records = result["data"].as_array().cloned().unwrap_or_default();
            let pages = result["pages"].as_i64().unwrap_or(1).clamp(1, 3);
            if records.is_empty() {
                last_error = "估值日报为空".into();
                ok = false;
                break;
            }
            for record in records {
                if record["SECURITY_CODE"].as_str() != Some(code.as_str()) {
                    continue;
                }
                let Some(stamp) = valid_date_prefix(record["TRADE_DATE"].as_str()) else { continue };
                rows.push((
                    stamp,
                    record["PE_TTM"].as_f64(),
                    record["PB_MRQ"].as_f64(),
                    record["PS_TTM"].as_f64(),
                    record["CLOSE_PRICE"].as_f64(),
                ));
            }
            if i64::from(page) >= pages {
                break;
            }
        }
        if ok && !rows.is_empty() {
            rows.sort_by(|a, b| a.0.cmp(&b.0));
            rows.dedup_by(|a, b| a.0 == b.0);
            return (code, Ok(rows));
        }
        tokio::time::sleep(Duration::from_secs(1 + u64::from(attempt) * 2)).await;
    }
    (code, Err(if last_error.is_empty() { "估值日报抓取失败".into() } else { last_error }))
}

/// 增量刷新全市场历史估值分位缓存：只补缺失/过期的股票，单次最多处理 limit 只（默认 150），可多次调用直至 remaining=0。
pub async fn refresh_valuation(root: &Path, limit: Option<usize>) -> Result<Value, String> {
    let limit = limit.unwrap_or(150).clamp(1, 400);
    let codes = universe_codes(root)?;
    let session = latest_session(root);
    let mut doc = fs::read_to_string(root.join(VALUATION_FILE)).ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_else(|| json!({"source": "东方财富逐日估值日报 RPT_VALUEANALYSIS_DET（Rust 运行时刷新）", "codes": {}}));
    if !doc["codes"].is_object() {
        doc["codes"] = json!({});
    }
    let session_day = parse_date(&session);
    let mut todo: Vec<String> = Vec::new();
    for code in &codes {
        let entry = &doc["codes"][code.as_str()];
        let fresh_entry = entry.is_object()
            && entry["windows"].is_object()
            && !entry["stale"].as_bool().unwrap_or(false)
            && entry["error"].is_null()
            && entry["asOf"].as_str().and_then(parse_date).is_some_and(|as_of| {
                session_day.map(|day| (day - as_of).num_days() <= 5).unwrap_or(true)
            });
        if !fresh_entry {
            todo.push(code.clone());
        }
    }
    let total_todo = todo.len();
    todo.truncate(limit);
    let client = client()?;
    let mut processed = 0usize;
    let mut failed = 0usize;
    let mut join = JoinSet::new();
    let mut pending = todo.into_iter();
    let mut in_flight = 0usize;
    loop {
        while in_flight < 6 {
            let Some(code) = pending.next() else { break };
            let client = client.clone();
            join.spawn(async move { fetch_valuation_one(&client, code).await });
            in_flight += 1;
        }
        let Some(result) = join.join_next().await else { break };
        in_flight = in_flight.saturating_sub(1);
        match result {
            Ok((code, Ok(rows))) => {
                doc["codes"][&code] = summarize_valuation(&code, &rows, &session);
                processed += 1;
            }
            Ok((code, Err(error))) => {
                doc["codes"][&code] = json!({"error": error, "failedAt": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()});
                failed += 1;
            }
            Err(_) => failed += 1,
        }
    }
    doc["builtAt"] = json!(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
    doc["source"] = json!("东方财富逐日估值日报 RPT_VALUEANALYSIS_DET（Rust 运行时刷新）");
    doc["session"] = json!(session);
    doc["count"] = json!(codes.len());
    write_json(&root.join(VALUATION_FILE), &doc)?;
    Ok(json!({"processed": processed, "failed": failed, "remaining": total_todo.saturating_sub(processed + failed), "totalToRefresh": total_todo, "covered": doc["codes"].as_object().map(|map| map.len()).unwrap_or(0)}))
}

/// 供选股/研判读取的只读快照（不触发网络）。
pub fn data_status(root: &Path) -> Value {
    let valuation = fs::read_to_string(root.join(VALUATION_FILE)).ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|doc| json!({"builtAt": doc["builtAt"], "count": doc["codes"].as_object().map(|map| map.len()).unwrap_or(0)}))
        .unwrap_or_else(|| json!({"count": 0}));
    let industry = fs::read_to_string(root.join(INDUSTRY_FILE)).ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|doc| json!({"builtAt": doc["builtAt"], "count": doc["codes"].as_object().map(|map| map.len()).unwrap_or(0)}))
        .unwrap_or_else(|| json!({"count": 0}));
    let notices = load_notices_doc(root);
    let notice_valid = notices["codes"].as_object().map(|map| map.values().filter(|entry| entry["error"].is_null() && entry["findings"].is_array()).count()).unwrap_or(0);
    let mut research_count = 0usize;
    let research = fs::read_to_string(root.join(RESEARCH_FILE)).ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|doc| {
            research_count = doc["codes"].as_object().map(|map| map.len()).unwrap_or(0);
            doc
        });
    let _ = research;
    let index = fs::read_to_string(root.join(NOTICE_INDEX_FILE)).ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|doc| json!({"builtAt": doc["builtAt"], "from": doc["from"], "to": doc["to"], "total": doc["total"], "scanned": doc["scanned"], "complete": doc["complete"]}))
        .unwrap_or_else(|| json!({"total": 0}));
    json!({
        "valuation": valuation,
        "industry": industry,
        "notices": {"builtAt": notices["builtAt"], "covered": notice_valid, "mode": "per-stock"},
        "noticeIndex": index,
        "research": {"count": research_count},
    })
}


fn tx_symbol(code:&str)->String{ if code.starts_with('6'){format!("sh{code}")} else if code.starts_with('0')||code.starts_with('3'){format!("sz{code}")} else {format!("bj{code}")} }

async fn tx_get_json(client:&reqwest::Client,path:&str,query:&[(&str,&str)])->Result<Value,String>{
    let mut last=String::new();
    for base in ["https://proxy.finance.qq.com/ifzqgtimg/appstock/app/","https://ifzq.gtimg.cn/appstock/app/","https://web.ifzq.gtimg.cn/appstock/app/"]{
        let url=format!("{base}{path}");
        let req=client.get(&url).query(query).header("Referer","https://gu.qq.com/").timeout(Duration::from_secs(12));
        match req.send().await{
            Ok(r) if r.status().is_success()=>match r.json::<Value>().await{Ok(v)=>return Ok(v),Err(e)=>last=e.to_string()},
            Ok(r)=>{last=format!("HTTP {}",r.status())},
            Err(e)=>{last=e.to_string()}
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Err(last)
}

/// T08 分时走势（独立缓存，不阻塞K线/历史行情）：腾讯分时接口，含价格、均价、昨收、分钟量、时间。
pub async fn intraday(root:&Path, code:&str, force:bool)->Result<Value,String>{
    let code=code.trim(); if code.len()!=6||!code.bytes().all(|b|b.is_ascii_digit()){return Err("请输入 6 位股票代码".into());}
    let cache_path=root.join(format!("v2-intraday-{code}.json"));
    let client=client()?; let symbol=tx_symbol(code);
    match tx_get_json(&client,"minute/query",&[("code",&symbol)]).await{
        Ok(v)=>{
            let block=&v["data"][&symbol]; let lines=block["data"]["data"].as_array().cloned().unwrap_or_default();
            let qt=&block["qt"][&symbol]; let name=qt[1].as_str().unwrap_or("").to_string();
            let prev=qt[4].as_str().and_then(|s|s.parse::<f64>().ok());
            let last=qt[3].as_str().and_then(|s|s.parse::<f64>().ok());
            // 按时间戳去重（同一分钟重复只保留最后一条）、跳过非交易时段及午休时段；分钟量=累计量差分（手）。
            let mut by_time:BTreeMap<String,(f64,f64,f64)>=BTreeMap::new();
            for line in lines{ let parts:Vec<&str>=line.as_str().unwrap_or("").split_whitespace().collect(); if parts.len()<4{continue}
                let raw=parts[0]; if raw.len()<4{continue}; let hh:u32=raw[..2].parse().unwrap_or(0); let mm:u32=raw[2..4].parse().unwrap_or(0); let mins=hh*60+mm;
                if mins < 9*60+15 || mins > 15*60 || (mins > 11*60+30 && mins < 13*60) { continue; }
                let hhmm=format!("{}:{}",&raw[..2],&raw[2..]);
                let price=parts[1].parse::<f64>().unwrap_or(0.0); let cum_vol=parts[2].parse::<f64>().unwrap_or(0.0); let cum_amt=parts[3].parse::<f64>().unwrap_or(0.0);
                if price<=0.0 {continue;}
                by_time.insert(hhmm,(price,cum_vol,cum_amt));
            }
            let mut points=Vec::new(); let mut prev_vol=0f64;
            for (hhmm,(price,cum_vol,cum_amt)) in by_time { let vol=(cum_vol-prev_vol).max(0.0); prev_vol=cum_vol; let avg=if cum_vol>0.0{cum_amt/(cum_vol*100.0)}else{price}; points.push(json!({"time":hhmm,"price":price,"avg":avg,"volume":vol,"amount":cum_amt})); }
            let d=block["data"]["date"].as_str().unwrap_or("");
            let date=if d.len()==8{format!("{}-{}-{}",&d[..4],&d[4..6],&d[6..])}else{"".to_string()};
            let updated=qt[30].as_str().unwrap_or("").to_string();
            let out=json!({"available":!points.is_empty(),"code":code,"name":name,"date":date,"prevClose":prev,"lastPrice":last,"updatedAt":updated,"points":points,"source":"腾讯分时（代理域名）","fetchedAt":chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),"cached":false});
            let _=write_json(&cache_path,&out);
            Ok(out)
        }
        Err(error)=>{
            if let Ok(text)=fs::read_to_string(&cache_path){ if let Ok(mut cached)=serde_json::from_str::<Value>(&text){ cached["cached"]=json!(true); cached["note"]=json!(format!("网络失败，使用上次缓存分时：{error}")); return Ok(cached);} }
            let _=force;
            Err(format!("分时获取失败且无本地缓存：{error}"))
        }
    }
}

/// T09 历史行情按代码首次补齐 / 增量更新（前复权口径核对后再追加；不一致拒绝混拼）。
pub async fn refresh_history(root:&Path, code:&str, force_full:bool)->Result<Value,String>{
    let code=code.trim(); if code.len()!=6||!code.bytes().all(|b|b.is_ascii_digit()){return Err("请输入 6 位股票代码".into());}
    let path=root.join("v2-history.sqlite3"); let symbol=tx_symbol(code);
    let db=rusqlite::Connection::open(&path).map_err(|e|format!("打开历史缓存失败：{e}"))?;
    db.execute("CREATE TABLE IF NOT EXISTS bars(code TEXT PRIMARY KEY, payload BLOB NOT NULL, rows INTEGER NOT NULL, from_date TEXT, to_date TEXT, name TEXT, fetched_at TEXT NOT NULL)",[]).map_err(|e|e.to_string())?;
    let existing:Option<Vec<u8>>=db.query_row("SELECT payload FROM bars WHERE code=?",[code],|r|r.get(0)).ok();
    let mut old_bars=existing.as_deref().map(|b|decode_payload_for_history(b)).transpose().map_err(|e|e.to_string())?.unwrap_or_default();
    let client=client()?;
    let today=today_east8(); let end_year=today.year(); let today_str=today.format("%Y-%m-%d").to_string();
    let mut rebuild=force_full||old_bars.is_empty();
    let mut ranges:Vec<(String,String)>=Vec::new();
    if rebuild {
        // 按当前日期动态向前分段（每段约两年），直到数据源返回空区间或最早 2005 年；不写死年份。
        let mut y=end_year;
        while y>=2006 { let start=format!("{:04}-01-01",(y-1).max(2005)); let end=if y==end_year{today_str.clone()}else{format!("{y:04}-12-31")}; ranges.push((start,end)); y-=2; }
    } else {
        let last_date=old_bars.last().map(|b|b.0.clone()).unwrap_or_else(||format!("{}-01-01",end_year));
        let last_year:i32=last_date[..4].parse().unwrap_or(end_year);
        let mut y:i32=last_year;
        while y<=end_year { let start=if y==last_year{last_date.clone()}else{format!("{y:04}-01-01")}; let end=if y==end_year{today_str.clone()}else{format!("{y:04}-12-31")}; ranges.push((start,end)); y+=1; }
    }
    let mut fetched:BTreeMap<String,(f64,f64,f64,f64,f64)>=BTreeMap::new(); let mut name=String::new();
    let mut empty_streak=0usize; let mut first_window:Option<(String,String)>=None;
    for (start,end) in &ranges{
        let param=format!("{symbol},day,{start},{end},800,qfq");
        let v=tx_get_json(&client,"newfqkline/get",&[("param",&param)]).await?;
        let block=&v["data"][&symbol]; if name.is_empty(){name=block["qt"].as_object().and_then(|o|o.get(&symbol)).and_then(|a|a.get(1)).and_then(|x|x.as_str()).unwrap_or("").to_string();}
        let rows=block["qfqday"].as_array().or_else(||block["day"].as_array()).cloned().unwrap_or_default();
        if rows.is_empty(){ empty_streak+=1; if rebuild && empty_streak>=2 {break;} continue; }
        empty_streak=0; if first_window.is_none(){first_window=Some((start.clone(),end.clone()));}
        for row in rows{ let arr=row.as_array().cloned().unwrap_or_default(); if arr.len()<6{continue} let Some(t)=arr[0].as_str()else{continue};
            let f=|i:usize|arr[i].as_str().and_then(|x|x.parse::<f64>().ok()).unwrap_or(0.0);
            fetched.insert(t.to_string(),(f(1),f(3),f(4),f(2),f(5)));
        }
    }
    let mut adjusted_note=String::new(); let mut basis_ok=true;
    if !old_bars.is_empty()&&!rebuild{
        let check:Vec<_>=old_bars.iter().rev().take(5).filter_map(|b|fetched.get(&b.0).map(|n|(b.1,n.0))).collect();
        let mismatch=check.iter().any(|(o,n)|(*o-*n).abs()>0.01);
        if mismatch{
            // 优先自动执行定向全量重建：已在上方用动态区间重新抓取完整序列；若抓取结果覆盖旧序列则替换，否则保留旧缓存。
            let fetched_first=fetched.keys().next().cloned().unwrap_or_default();
            let old_first=old_bars.first().map(|b|b.0.clone()).unwrap_or_default();
            if !fetched.is_empty() && fetched_first <= old_first {
                rebuild=true; adjusted_note="检测到前复权基准变化（如除权除息），已自动抓取完整区间并定向重建".to_string();
            } else {
                basis_ok=false; adjusted_note="检测到前复权基准变化但自动重建覆盖不足，已保留原缓存，需稍后重试".to_string(); }
        }
    }
    if rebuild && basis_ok { old_bars.clear(); }
    let mut added=0usize;
    if basis_ok{
        let last=old_bars.last().map(|b|b.0.clone()).unwrap_or_default();
        for (t,v) in &fetched{
            if rebuild||old_bars.is_empty()||t.as_str()>last.as_str(){old_bars.push((t.clone(),v.0,v.1,v.2,v.3,v.4));added+=1;}
        }
        old_bars.sort_by(|a,b|a.0.cmp(&b.0)); old_bars.dedup_by(|a,b|a.0==b.0);
        if added>0||force_full{
            let payload:Vec<Value>=old_bars.iter().map(|b|json!({"time":b.0,"open":b.1,"high":b.2,"low":b.3,"close":b.4,"volume":b.5})).collect();
            let comp=compress_json(&json!(payload))?; let now=chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
            db.execute("INSERT OR REPLACE INTO bars(code,payload,rows,from_date,to_date,name,fetched_at) VALUES (?,?,?,?,?,?,?)",rusqlite::params![code,comp,old_bars.len(),old_bars.first().map(|b|b.0.clone()),old_bars.last().map(|b|b.0.clone()),name,now]).map_err(|e|e.to_string())?;
        }
    }
    Ok(json!({"code":code,"basisConsistent":basis_ok,"note":adjusted_note,"added":added,"rows":old_bars.len(),"from":old_bars.first().map(|b|b.0.clone()),"to":old_bars.last().map(|b|b.0.clone()),"incremental":!rebuild,"rebuilt":rebuild,"requestWindow":first_window,"cache":"v2-history.sqlite3","coverageNote":"若数据源最早无更早区间，返回实际覆盖起点，不宣称上市以来完整"}))
}

fn decode_payload_for_history(bytes:&[u8])->Result<Vec<(String,f64,f64,f64,f64,f64)>,String>{
    use std::io::Read; let mut out=Vec::new(); flate2::read::ZlibDecoder::new(bytes).take(64*1024*1024).read_to_end(&mut out).map_err(|e|e.to_string())?;
    let rows:Vec<Value>=serde_json::from_slice(&out).map_err(|e|e.to_string())?;
    Ok(rows.into_iter().filter_map(|r|Some((r["time"].as_str()?.to_string(),r["open"].as_f64()?,r["high"].as_f64()?,r["low"].as_f64()?,r["close"].as_f64()?,r["volume"].as_f64()?))).collect())
}
fn compress_json(v:&Value)->Result<Vec<u8>,String>{
    use std::io::Write; let raw=serde_json::to_vec(v).map_err(|e|e.to_string())?; let mut enc=flate2::write::ZlibEncoder::new(Vec::new(),flate2::Compression::fast()); enc.write_all(&raw).map_err(|e|e.to_string())?; enc.finish().map_err(|e|e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn data_root() -> Option<PathBuf> {
        let base = std::env::var("STOCK_RESEARCH_ROOT").ok().map(PathBuf::from).or_else(|| {
            std::env::var("LOCALAPPDATA").ok().map(|value| PathBuf::from(value).join("com.xiaomishu.efficiency-tools/stock-research"))
        })?;
        base.join("market-library/daily.sqlite3").is_file().then_some(base)
    }

    #[test]
    fn strip_tags_removes_markup() {
        assert_eq!(strip_tags("<p>立案<b>调查</b>&nbsp;公告</p>"), "立案 调查 公告");
        assert_eq!(classify("关于公司被立案调查的公告"), Some("major"));
        assert_eq!(classify("关于收到监管问询函的公告"), Some("watch"));
        assert_eq!(classify("关于诉讼进展暨已结案的公告"), Some("watch"));
        assert_eq!(classify("年度利润分配公告"), None);
    }

    #[test]
    #[ignore]
    fn runtime_data_probe() {
        let Some(root) = data_root() else {
            eprintln!("skip: market db not found");
            return;
        };
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
        runtime.block_on(async {
            let client = client().expect("client");
            let rows = fetch_sina_board(&client, "hangye_ZA01", 1, Duration::from_millis(100)).await.expect("sina board");
            eprintln!("sina board sample={} first={:?}", rows.len(), rows.first().map(|row| (row.code.clone(), row.name.clone())));
            assert!(!rows.is_empty());
            let (code, valuation) = fetch_valuation_one(&client, "600000".into()).await;
            let valuation = valuation.expect("valuation");
            let summary = summarize_valuation(&code, &valuation, "2026-12-23");
            eprintln!("rust valuation {} rows={} summary={}", code, valuation.len(), &summary.to_string()[..summary.to_string().len().min(280)]);
            assert!(valuation.len() > 1000);
            let result = check_notices(&root, &["600000".into(), "000001".into()]).await.expect("check notices");
            eprintln!("check_notices={}", result);
            let doc = load_notices_doc(&root);
            let entry = &doc["codes"]["600000"];
            eprintln!("600000 notice entry total={} complete={} counts={} findings={}", entry["total"], entry["complete"], entry["counts"], entry["findings"].as_array().map(|a| a.len()).unwrap_or(0));
            assert!(entry["complete"].as_bool().unwrap_or(false));
            let status = data_status(&root);
            eprintln!("data_status={}", status);
        });
    }

    #[test]
    #[ignore]
    fn deep_research_probe() {
        let Some(root) = data_root() else { eprintln!("skip"); return; };
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
        runtime.block_on(async {
            let result = deep_research(&root, "000006").await;
            match result {
                Ok(value) => {
                    let text = value["markdown"].as_str().unwrap_or("");
                    eprintln!("deep research ok docs={} chars={} head={}", value["record"]["docCount"], text.chars().count(), text.chars().take(160).collect::<String>());
                    assert!(!text.is_empty());
                }
                Err(error) => eprintln!("deep research error: {error}"),
            }
        });
    }

    #[test]
    #[ignore]
    fn notice_index_probe() {
        let Some(root) = data_root() else { eprintln!("skip"); return; };
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
        runtime.block_on(async {
            match refresh_notice_index(&root, Some(1)).await {
                Ok(value) => eprintln!("notice index ok {}", value),
                Err(error) => eprintln!("notice index error: {error}"),
            }
        });
    }

    #[test]
    #[ignore]
    fn intraday_and_history_probe() {
        let Some(root) = data_root() else { eprintln!("skip"); return; };
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
        runtime.block_on(async {
            match intraday(&root, "600000", true).await {
                Ok(v) => eprintln!("intraday ok date={} points={} last={} prev={} updated={}", v["date"], v["points"].as_array().map(|a|a.len()).unwrap_or(0), v["lastPrice"], v["prevClose"], v["updatedAt"]),
                Err(e) => eprintln!("intraday err {e}"),
            }
            match refresh_history(&root, "600000", false).await {
                Ok(v) => eprintln!("history refresh {v}"),
                Err(e) => eprintln!("history err {e}"),
            }
        });
    }
}

use chrono::{DateTime, Utc};
use reqwest::{header, StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tokio::sync::Mutex;

const FEATURED: &str = "https://aihot.news/api/v1/items?mode=selected&window=7d&limit=20";
const DAILY: &str = "https://aihot.news/api/v1/dailies/latest";
const MAX_BYTES: usize = 1024 * 1024;
const MIN_REFRESH_SECS: i64 = 60;
const FEATURED_TTL_SECS: i64 = 30 * 60;

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Featured,
    Daily,
}

impl View {
    fn parse(value: &str) -> Result<Self, String> {
        match value {
            "featured" => Ok(Self::Featured),
            "daily" => Ok(Self::Daily),
            _ => Err("未知的资讯栏目".into()),
        }
    }

    fn path(self, app: &AppHandle) -> Result<PathBuf, String> {
        let dir = app.path().app_cache_dir().map_err(|e| e.to_string())?;
        Ok(dir.join("ai-news").join(match self {
            Self::Featured => "featured-v1.json",
            Self::Daily => "daily-v1.json",
        }))
    }

    fn gate(self) -> &'static Mutex<Throttle> {
        static FEATURED_GATE: Mutex<Throttle> = Mutex::const_new(Throttle::new());
        static DAILY_GATE: Mutex<Throttle> = Mutex::const_new(Throttle::new());
        match self {
            Self::Featured => &FEATURED_GATE,
            Self::Daily => &DAILY_GATE,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewsItem {
    id: String,
    title: String,
    summary: String,
    source: String,
    published_at: String,
    url: String,
    original_url: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewsSnapshot {
    items: Vec<NewsItem>,
    fetched_at: String,
    fresh_until: String,
    report_date: Option<String>,
    report_url: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Cached {
    snapshot: NewsSnapshot,
    etag: Option<String>,
    #[serde(default)]
    cache_control: String,
}

struct Throttle {
    next_attempt: i64,
    failures: u32,
    last_error: Option<String>,
}

impl Throttle {
    const fn new() -> Self {
        Self {
            next_attempt: 0,
            failures: 0,
            last_error: None,
        }
    }
}

// AIHOT's quota applies to the same IP across both endpoints.
static RATE_LIMITED_UNTIL: AtomicI64 = AtomicI64::new(0);

pub(super) fn news_web_url(input: &str) -> Option<String> {
    if input.chars().any(char::is_control) {
        return None;
    }
    let url = Url::parse(input.trim()).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.to_string())
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default().trim()
}

fn article(value: &Value) -> Option<NewsItem> {
    let title = text(value, "title");
    let id = text(value, "id");
    if title.is_empty() || id.is_empty() {
        return None;
    }
    let url = news_web_url(text(&value["links"], "aihot"))
        .or_else(|| news_web_url(text(&value["attribution"], "url")))?;
    let source = text(&value["source"], "name");
    Some(NewsItem {
        id: id.to_owned(),
        title: title.to_owned(),
        summary: text(value, "summary").to_owned(),
        source: if source.is_empty() { "AIHOT" } else { source }.to_owned(),
        published_at: text(value, "publishedAt").to_owned(),
        url,
        original_url: news_web_url(text(&value["links"], "original")),
    })
}

fn decode(view: View, input: &[u8]) -> Result<NewsSnapshot, String> {
    let doc: Value = serde_json::from_slice(input).map_err(|_| "AIHOT 返回的资讯格式有误")?;
    if doc["schemaVersion"].as_u64() != Some(1) {
        return Err("AIHOT 资讯接口版本暂不兼容".into());
    }
    let mut result = NewsSnapshot {
        items: vec![],
        fetched_at: String::new(),
        fresh_until: String::new(),
        report_url: None,
        report_date: None,
    };
    match view {
        View::Featured => {
            let rows = doc["items"]
                .as_array()
                .ok_or("AIHOT 返回的精选列表不完整")?;
            result.items = rows.iter().filter_map(article).collect();
            if !rows.is_empty() && result.items.is_empty() {
                return Err("AIHOT 返回的精选资讯缺少可阅读的条目".into());
            }
        }
        View::Daily => {
            let report = &doc["report"];
            let date = text(report, "date");
            let published_at = text(report, "generatedAt");
            chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
                .map_err(|_| "AIHOT 日报日期无效")?;
            let url =
                news_web_url(text(&report["links"], "aihot")).ok_or("AIHOT 日报缺少阅读地址")?;
            let lead = &report["lead"];
            let lead_title = text(lead, "title");
            if !lead_title.is_empty() {
                result.items.push(NewsItem {
                    id: format!("daily-{date}"),
                    title: lead_title.to_owned(),
                    summary: text(lead, "leadParagraph").to_owned(),
                    source: "AIHOT".into(),
                    published_at: published_at.to_owned(),
                    url: url.clone(),
                    original_url: None,
                });
            }
            let section_items = report["sections"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|section| section["items"].as_array())
                .flatten();
            let rows = section_items
                .chain(report["highlights"].as_array().into_iter().flatten())
                .chain(report["flashes"].as_array().into_iter().flatten());
            result.items.extend(rows.filter_map(article));
            if result.items.is_empty() {
                return Err("AIHOT 日报尚无可阅读的内容".into());
            }
            result.report_date = Some(date.to_owned());
            result.report_url = Some(url);
        }
    }
    let mut seen = HashSet::new();
    result.items.retain(|item| seen.insert(item.id.clone()));
    Ok(result)
}

fn has_directive(control: &str, name: &str) -> bool {
    control.split(',').any(|part| {
        part.trim()
            .split('=')
            .next()
            .unwrap_or("")
            .trim()
            .eq_ignore_ascii_case(name)
    })
}

fn mark_checked(data: &mut Cached, now: DateTime<Utc>, age: i64) {
    let snapshot = &mut data.snapshot;
    // The daily report is scheduled at 08:00 Beijing time, i.e. 00:00 UTC.
    let schedule = if snapshot.report_date.as_deref() == Some(&now.format("%Y-%m-%d").to_string()) {
        (now.date_naive()
            .succ_opt()
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            - now)
            .num_seconds()
    } else {
        FEATURED_TTL_SECS
    };
    let max_age = data.cache_control.split(',').find_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case("max-age")
            .then(|| value.trim().trim_matches('"').parse::<i64>().ok())
            .flatten()
    });
    let ttl = if has_directive(&data.cache_control, "no-cache")
        || has_directive(&data.cache_control, "no-store")
    {
        0
    } else {
        max_age.map_or(schedule, |m| schedule.min(m.saturating_sub(age).max(0)))
    };
    snapshot.fetched_at = now.to_rfc3339();
    snapshot.fresh_until = (now + chrono::Duration::seconds(ttl)).to_rfc3339();
}

fn read_cache(path: &Path) -> Option<Cached> {
    if std::fs::metadata(path).ok()?.len() > 2 * MAX_BYTES as u64 {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn write_cache(path: &Path, data: &Cached) -> Result<(), String> {
    if has_directive(&data.cache_control, "no-store") {
        return match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        };
    }
    std::fs::create_dir_all(path.parent().ok_or("资讯缓存目录无效")?).map_err(|e| e.to_string())?;
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let bytes = serde_json::to_vec(data).map_err(|e| e.to_string())?;
    if let Err(e) = std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, path)) {
        let _ = std::fs::remove_file(tmp);
        return Err(e.to_string());
    }
    Ok(())
}

fn retry_seconds(headers: &header::HeaderMap, now: DateTime<Utc>) -> i64 {
    let value = headers
        .get(header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    value
        .parse::<i64>()
        .ok()
        .or_else(|| {
            DateTime::parse_from_rfc2822(value)
                .ok()
                .map(|t| t.timestamp() - now.timestamp())
        })
        .unwrap_or(MIN_REFRESH_SECS)
        .max(MIN_REFRESH_SECS)
}

async fn fetch(view: View, cached: Option<Cached>) -> Result<Cached, String> {
    fetch_endpoint(
        view,
        match view {
            View::Featured => FEATURED,
            View::Daily => DAILY,
        },
        cached,
    )
    .await
}

async fn fetch_endpoint(
    view: View,
    endpoint: &str,
    cached: Option<Cached>,
) -> Result<Cached, String> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("ClipFlow/0.1 (AI news reader)")
        .build()
        .map_err(|_| "无法初始化资讯连接")?;
    // AIHOT serves its public feeds only to clients that accept compression.
    let mut request = client
        .get(endpoint)
        .header(header::ACCEPT, "application/json")
        .header(header::ACCEPT_ENCODING, "gzip");
    if let Some(etag) = cached.as_ref().and_then(|c| c.etag.as_deref()) {
        if let Ok(value) = header::HeaderValue::from_str(etag) {
            request = request.header(header::IF_NONE_MATCH, value);
        }
    }
    let mut response = request.send().await.map_err(|e| {
        if e.is_timeout() {
            "连接 AIHOT 超时，请稍后重试"
        } else {
            "暂时无法连接 AIHOT，请检查网络"
        }
    })?;
    let now = Utc::now();
    let status = response.status();
    if status == StatusCode::TOO_MANY_REQUESTS
        || (status == StatusCode::SERVICE_UNAVAILABLE
            && response.headers().contains_key(header::RETRY_AFTER))
    {
        let wait = retry_seconds(response.headers(), now);
        RATE_LIMITED_UNTIL.fetch_max(now.timestamp().saturating_add(wait), Ordering::Relaxed);
        return Err(format!("AIHOT 暂时限制请求，请在 {wait} 秒后重试"));
    }
    let etag = response
        .headers()
        .get(header::ETAG)
        .and_then(|s| s.to_str().ok())
        .map(str::to_owned);
    let headers = response.headers();
    let encoding = headers
        .get(header::CONTENT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("identity")
        .to_ascii_lowercase();
    let age = headers
        .get(header::AGE)
        .and_then(|v| v.to_str().ok()?.parse::<i64>().ok())
        .unwrap_or(0)
        .max(0);
    let cache_control: Vec<_> = headers
        .get_all(header::CACHE_CONTROL)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect();
    let control = (!cache_control.is_empty()).then(|| cache_control.join(","));
    let mut data = if status == StatusCode::NOT_MODIFIED {
        let mut prior = cached.ok_or("AIHOT 返回未更新，但本机没有对应的资讯缓存")?;
        if etag.is_some() {
            prior.etag = etag;
        }
        if let Some(control) = control {
            prior.cache_control = control;
        }
        prior
    } else {
        if status != StatusCode::OK {
            return Err(format!(
                "AIHOT 暂时无法提供资讯（HTTP {}）",
                status.as_u16()
            ));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| "AIHOT 资讯下载中断")? {
            if bytes.len() + chunk.len() > MAX_BYTES {
                return Err("AIHOT 本次返回内容过大".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        if encoding == "gzip" {
            let mut decoded = Vec::new();
            flate2::read::MultiGzDecoder::new(bytes.as_slice())
                .take(MAX_BYTES as u64 + 1)
                .read_to_end(&mut decoded)
                .map_err(|_| "AIHOT 资讯压缩数据无法解码")?;
            if decoded.len() > MAX_BYTES {
                return Err("AIHOT 本次返回内容过大".into());
            }
            bytes = decoded;
        }
        Cached {
            snapshot: decode(view, &bytes)?,
            etag,
            cache_control: control.unwrap_or_default(),
        }
    };
    mark_checked(&mut data, now, age);
    Ok(data)
}

#[tauri::command]
pub fn ai_news_cached(app: AppHandle, view: String) -> Result<Option<NewsSnapshot>, String> {
    Ok(read_cache(&View::parse(&view)?.path(&app)?).map(|c| c.snapshot))
}

#[tauri::command]
pub async fn ai_news_refresh(app: AppHandle, view: String) -> Result<NewsSnapshot, String> {
    let view = View::parse(&view)?;
    let path = view.path(&app)?;
    let mut gate = view.gate().lock().await;
    let now = Utc::now().timestamp();
    let cached = read_cache(&path);
    if let Some(c) = &cached {
        if let Ok(stamp) = DateTime::parse_from_rfc3339(&c.snapshot.fetched_at) {
            if (0..MIN_REFRESH_SECS).contains(&(now - stamp.timestamp())) {
                return Ok(c.snapshot.clone());
            }
        }
    }
    let site_wait = RATE_LIMITED_UNTIL
        .load(Ordering::Relaxed)
        .saturating_sub(now);
    if site_wait > 0 {
        return Err(format!("AIHOT 暂时限制请求，请在 {site_wait} 秒后重试"));
    }
    if now < gate.next_attempt {
        return Err(gate
            .last_error
            .clone()
            .unwrap_or_else(|| "刷新过于频繁，请稍后重试".into()));
    }
    match fetch(view, cached).await {
        Ok(data) => {
            *gate = Throttle::new();
            gate.next_attempt = Utc::now().timestamp() + MIN_REFRESH_SECS;
            if let Err(e) = write_cache(&path, &data) {
                log::warn!("保存 AIHOT 私有缓存失败: {e}");
            }
            Ok(data.snapshot)
        }
        Err(e) => {
            gate.next_attempt =
                Utc::now().timestamp() + MIN_REFRESH_SECS * (1 << gate.failures.min(4));
            gate.failures = gate.failures.saturating_add(1);
            gate.last_error = Some(e.clone());
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report() -> Value {
        json!({
            "schemaVersion":1,
            "report":{
                "date":"2026-11-30","generatedAt":"2026-11-30T00:00:18Z",
                "links":{"aihot":"https://aihot.news/daily/2026-11-30"},
                "lead":{"title":"今日无大事","leadParagraph":"安静的一天。"},
                "sections":[],"highlights":[],"flashes":[]
            }
        })
    }

    #[test]
    fn daily_keeps_quiet_editions_and_deduplicates_sections() {
        let mut doc = report();
        let quiet = decode(View::Daily, &serde_json::to_vec(&doc).unwrap()).unwrap();
        assert_eq!(quiet.items.len(), 1);
        assert_eq!(quiet.report_date.as_deref(), Some("2026-11-30"));
        let row = json!({"id":"first","title":"一条资讯","source":{"name":"原始来源"},
            "links":{"aihot":"https://aihot.news/items/first","original":"https://example.org/first"}});
        doc["report"]["sections"] = json!([{"label":"模型更新","items":[row]}]);
        doc["report"]["highlights"] = json!([row]);
        let news = decode(View::Daily, &serde_json::to_vec(&doc).unwrap()).unwrap();
        assert_eq!(news.items.len(), 2);
        assert_eq!(news.items[1].published_at, "");
        assert_eq!(
            news.items[1].original_url.as_deref(),
            Some("https://example.org/first")
        );
    }

    #[test]
    fn empty_featured_and_broken_responses_are_distinct() {
        assert!(decode(View::Featured, br#"{"schemaVersion":1,"items":[]}"#)
            .unwrap()
            .items
            .is_empty());
        assert!(decode(View::Featured, br#"{"schemaVersion":1,"items":[{}]}"#).is_err());
        assert!(decode(View::Featured, br#"{"schemaVersion":2,"items":[]}"#).is_err());
    }

    #[test]
    fn external_links_require_http_and_no_credentials() {
        for bad in [
            "file:///C:/test",
            "javascript:alert(1)",
            "//example.org",
            "https://user:pass@example.org",
            "http://exa\nmple.org",
        ] {
            assert!(news_web_url(bad).is_none(), "{bad}");
        }
        assert_eq!(
            news_web_url("https://example.org/a").as_deref(),
            Some("https://example.org/a")
        );
    }

    #[test]
    fn cache_respects_freshness_replacement_and_no_store() {
        let snapshot = decode(View::Daily, &serde_json::to_vec(&report()).unwrap()).unwrap();
        let mut c = Cached {
            snapshot,
            etag: Some("old".into()),
            cache_control: "public, max-age=600".into(),
        };
        let now = DateTime::parse_from_rfc3339("2026-11-30T01:00:00Z")
            .unwrap()
            .to_utc();
        mark_checked(&mut c, now, 20);
        assert_eq!(c.snapshot.fresh_until, "2026-11-30T01:09:40+00:00");
        let temp = std::env::temp_dir().join(format!("ai-news-test-{}.json", uuid::Uuid::new_v4()));
        write_cache(&temp, &c).unwrap();
        c.etag = Some("updated".into());
        write_cache(&temp, &c).unwrap();
        assert_eq!(read_cache(&temp).unwrap().etag.as_deref(), Some("updated"));
        c.cache_control = "no-store".into();
        write_cache(&temp, &c).unwrap();
        assert!(!temp.exists());
    }

    #[tokio::test]
    #[ignore = "reads public AIHOT endpoints over the network only on explicit invocation"]
    async fn live_aihot_news() {
        let featured = fetch(View::Featured, None).await.unwrap().snapshot;
        let daily = fetch(View::Daily, None).await.unwrap().snapshot;
        assert!(featured.items.len() <= 20);
        assert!(featured.items.iter().all(|i| !i.title.is_empty()
            && !i.source.is_empty()
            && news_web_url(&i.url).is_some()
            && DateTime::parse_from_rfc3339(&i.published_at).is_ok()));
        assert!(
            !daily.items.is_empty() && daily.report_date.is_some() && daily.report_url.is_some()
        );
        let historical = fetch_endpoint(
            View::Daily,
            "https://aihot.news/api/v1/dailies/2026-11-26",
            None,
        )
        .await
        .unwrap()
        .snapshot;
        assert!(historical
            .items
            .iter()
            .any(|i| !i.source.is_empty() && i.original_url.is_some()));
        println!(
            "AIHOT: featured={} latest_daily={:?}({} rows) archived_daily={} rows",
            featured.items.len(),
            daily.report_date,
            daily.items.len(),
            historical.items.len()
        );
    }
}

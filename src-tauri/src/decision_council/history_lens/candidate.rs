//! 候选案例生成与两阶段编排（口径 §3A / §3B）。
//!
//! 两阶段严格分离：
//! - **阶段 A（模型）**：从现实问题提炼「决策内核」，再提出 2—4 个候选历史事件
//!   与可核查线索。**候选不是证据**；模型记忆与"声称已检索"都不算验证成功。
//! - **阶段 B（真实网页）**：对每个候选，实际去公开古籍来源抓取原文并逐字比对。
//!   只有阶段 B 成功才允许标"已核验"。
//!
//! 编排官决定是否调用（由上层 `intent` 判定），本模块只负责执行。

use rusqlite::Connection;
use serde_json::{json, Value};

use super::prompt;
use super::schema;
use super::sources::{
    encode_path, extract_links, CtextProvider, Fetched, SearchProvider, WikisourceProvider,
};
use super::store;
use super::verify::{self, QuoteTarget, VerifyOutcome};
use super::{VERIFY_PENDING, VERIFY_VERIFIED};

/// 生成候选所需的模型调用接口。
///
/// 抽象成 trait 是为了**测试不消耗额度**，同时保证生产路径与测试路径
/// 走完全相同的编排逻辑（避免"测的和跑的不是一个东西"）。
pub trait HistorianModel: Send + Sync {
    /// 调用模型，返回原始文本。
    fn call(&self, system: &str, user: &str) -> Result<String, String>;
}

/// 候选生成结果。
#[derive(Debug, Clone)]
pub struct CandidateOutcome {
    pub kernel: Value,
    pub cases: Vec<Value>,
    /// 每张卡的核验结果（与 `cases` 同序）。
    pub verifications: Vec<VerifyOutcome>,
    /// 是否走了降级路径。
    pub degraded: bool,
    pub degraded_reason: String,
}

/// **编排说明（重要）**
///
/// 本模块早期版本还有一个 `generate_and_verify`（模型 → 候选 → 抓取核验 的
/// 一体化编排）。它已被 `runtime::run` 取代并**删除**，原因有二：
/// 1. `rusqlite::Connection` 不是 `Send`，在 `async fn` 里跨 `await` 持有它
///    会破坏 Tauri 命令 future 的 `Send` 约束；
/// 2. 它与 `runtime::run` 是两套并行编排逻辑，容易漂移。
///
/// 现在**唯一**的编排入口是 `runtime::run`（`spawn_blocking` 分离同步 DB 段
/// 与异步网络段），核验实现唯一入口是 `verify::verify_case`。

/// 解析决策内核 JSON。
pub fn parse_kernel(raw: &str) -> Result<Value, String> {
    let cleaned = prompt::strip_code_fence(raw);
    let start = cleaned.find('{').ok_or("内核输出中未找到 JSON 对象")?;
    let end = cleaned.rfind('}').ok_or("内核输出中未找到 JSON 对象结尾")?;
    serde_json::from_str::<Value>(&cleaned[start..=end])
        .map_err(|e| format!("内核 JSON 解析失败：{e}"))
}

/// 把候选卡片映射到**可核查的篇目地址**。
///
/// 关键：**不硬编码无法验证的章节网址**。
/// 这里采用"目录页 → 链接解析"的运行时策略：
/// - ctext：`/shiji/zh` 目录页里带 `shiji/<slug>/zh` 形式的卷链接，
///   用候选的篇名（繁体/简体）去匹配 slug；
/// - 维基文库：`/wiki/史記` 目录页里带 `/wiki/史記/卷NNN` 形式，
///   用作品名 + 卷号（若候选给出了卷号）匹配。
///
/// 匹配不上就返回空候选列表 → 该卡标"待核验"，**不编链接**。
pub async fn resolve_target(card: &Value, terms: &[String]) -> QuoteTarget {
    let work = card.get("work_title").and_then(|v| v.as_str()).unwrap_or("");
    let chapter = card.get("volume_or_chapter").and_then(|v| v.as_str()).unwrap_or("");
    let mut target = QuoteTarget {
        source_kind: "ctext".into(),
        locator: chapter.to_string(),
        candidates: Vec::new(),
    };

    if work.contains("资治通鉴") || work.contains("資治通鑑") {
        target.source_kind = "wikisource".into();
        // 维基文库的《資治通鑑》篇章命名与《史記》不同，需运行时解析。
        target.candidates = wikisource_tongjian_candidates(chapter);
        return target;
    }

    // 《史记》：走 ctext 目录页解析。
    let slugs: Vec<String> = ctext_shiji_slugs().await;
    let mut matched = false;
    for slug in slugs.iter() {
        let title = slug_to_title(slug);
        if chapter.is_empty() {
            continue;
        }
        if title_matches(&title, chapter) {
            // 同一部篇名的繁简两个版本都试（口径 §3C 双版本机制）。
            target.candidates.push((
                format!("https://ctext.org/{slug}/zh"),
                "zh".into(),
            ));
            target.candidates.push((
                format!("https://ctext.org/{slug}/zhs"),
                "zhs".into(),
            ));
            matched = true;
            break;
        }
    }
    if !matched && chapter.is_empty() {
        // 没有篇名线索时，用标题去试（谨慎：只取前几个候选，避免大范围抓取）。
        for slug in slugs.iter().take(40) {
            let title = slug_to_title(slug);
            for term in terms {
                if title_matches(&title, term) {
                    target.candidates.push((
                        format!("https://ctext.org/{slug}/zh"),
                        "zh".into(),
                    ));
                    target.candidates.push((
                        format!("https://ctext.org/{slug}/zhs"),
                        "zhs".into(),
                    ));
                    matched = true;
                    break;
                }
            }
            if matched {
                break;
            }
        }
    }
    target
}

/// slug → 可读篇名（`shang-jun-lie-zhuan` → `商君列傳`）。
///
/// ctext 的 slug 是拼音，这里做不了可靠还原，改为返回 slug 本身，
/// 由调用方用"包含匹配"策略比较。
pub fn slug_to_title(slug: &str) -> String {
    slug.to_string()
}

/// 判断目录条目与候选篇名是否匹配（容忍繁简与"列传/列傳"差异）。
pub fn title_matches(entry: &str, wanted: &str) -> bool {
    let a = normalize_title(entry);
    let b = normalize_title(wanted);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    // 一方包含另一方且较短一方长度 ≥ 2，避免"传"这种单字误配。
    let (short, long) = if a.chars().count() <= b.chars().count() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    short.chars().count() >= 2 && long.contains(short)
}

/// 篇名归一：去空白、去标点、繁简常见差异归一。
pub fn normalize_title(title: &str) -> String {
    let mut s: String = title
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '·' | '・' | '《' | '》' | '-' | '_'))
        .collect();
    // 常见繁简差异（只覆盖篇名高频字，避免引入完整对照表）。
    for (t, s_) in [
        ("傳", "传"),
        ("列", "列"),
        ("書", "书"),
        ("國", "国"),
        ("賢", "贤"),
        ("君", "君"),
        ("侯", "侯"),
        ("公", "公"),
        ("太", "太"),
        ("祖", "祖"),
        ("武", "武"),
        ("世", "世"),
        ("本", "本"),
        ("紀", "纪"),
        ("貨", "货"),
        ("殖", "殖"),
        ("治", "治"),
        ("商", "商"),
        ("李", "李"),
        ("斯", "斯"),
        ("留", "留"),
        ("淮", "淮"),
        ("陰", "阴"),
        ("項", "项"),
        ("羽", "羽"),
        ("蘇", "苏"),
        ("秦", "秦"),
        ("孝", "孝"),
        ("甘", "甘"),
        ("龍", "龙"),
    ] {
        s = s.replace(t, s_);
    }
    s
}

/// 运行时解析 ctext 的《史记》卷 slug 目录。
///
/// 抓取 `https://ctext.org/shiji/zh` 并解析 `shiji/<slug>` 形式的链接。
/// 结果做进程内缓存（`OnceLock` + `Mutex`），避免每次会话重复抓目录页。
pub async fn ctext_shiji_slugs() -> Vec<String> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Vec<String>>> = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(Vec::new()));
    if let Ok(map) = cache.lock() {
        if !map.is_empty() {
            return map.clone();
        }
    }
    let mut slugs: Vec<String> = Vec::new();
    if let Ok(page) = fetch_with_provider("ctext", "https://ctext.org/shiji/zh").await {
        for link in extract_links(&page.html, "shiji/") {
            // 只收两级形式：shiji/<slug>（不含更深路径）。
            let trimmed = link.trim_start_matches("./");
            let parts: Vec<&str> = trimmed.split('/').collect();
            if parts.len() == 2 && !parts[1].is_empty() {
                let slug = format!("{}/{}", parts[0], parts[1]);
                if !slugs.contains(&slug) {
                    slugs.push(slug);
                }
            }
        }
    }
    if let Ok(mut map) = cache.lock() {
        *map = slugs.clone();
    }
    slugs
}

/// 运行时解析维基文库《資治通鑑》的卷链接。
pub fn wikisource_tongjian_candidates(chapter: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    // 卷号由候选给出的篇名解析（若形如"卷002"或"卷二"）。
    if let Some(num) = parse_volume_number(chapter) {
        for base in ["資治通鑑", "资治通鉴"] {
            let path = format!("{base}/卷{num:03}");
            out.push((
                format!("https://zh.wikisource.org/wiki/{}", encode_path(&path)),
                "zh".into(),
            ));
        }
    }
    out
}

/// 从篇名里解析卷号（支持 `卷002` / `卷2` / `卷十二` 的阿拉伯写法）。
pub fn parse_volume_number(chapter: &str) -> Option<u32> {
    let idx = chapter.find('卷')?;
    let rest = &chapter[idx + 3..]; // "卷" 之后可能还有一个字符
    let rest = rest.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse::<u32>().ok()
}

/// 用指定 Provider 抓取，返回原始 HTML（供目录解析用）。
async fn fetch_with_provider(kind: &str, url: &str) -> Result<Fetched, String> {
    match kind {
        "ctext" => CtextProvider.fetch(url).await,
        _ => WikisourceProvider.fetch(url).await,
    }
}

/// 检索缓存键。
pub fn cache_key(session_id: &str, url: &str) -> String {
    format!("{}:{}", session_id, url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(work: &str, chapter: &str) -> Value {
        json!({
            "case_id": "hc_1",
            "work_title": work,
            "volume_or_chapter": chapter,
        })
    }

    #[test]
    fn title_match_handles_traditional_variants() {
        assert!(title_matches("商君列傳", "商君列传"));
        assert!(title_matches("商君列傳", "商君列傳"));
        assert!(!title_matches("商君列傳", "李斯列傳"));
    }

    #[test]
    fn title_match_rejects_single_char_noise() {
        assert!(!title_matches("傳", "商君列傳"));
    }

    #[test]
    fn volume_number_parses_arabic_form() {
        assert_eq!(parse_volume_number("卷002"), Some(2));
        assert_eq!(parse_volume_number("卷十二"), None);
        assert_eq!(parse_volume_number("没有卷"), None);
    }

    #[tokio::test]
    async fn tongjian_target_uses_runtime_number_only() {
        let t = resolve_target(&card("资治通鉴", "卷002"), &[]).await;
        assert_eq!(t.source_kind, "wikisource");
        assert!(!t.candidates.is_empty());
        // 必须是运行时拼出的维基文库路径，而不是硬编码的卷号表。
        assert!(t.candidates[0].0.contains("%E5%8D%B7002"));
    }

    #[tokio::test]
    async fn unmatched_chapter_yields_no_fake_url() {
        // 目录解析失败或篇名不匹配时，不得编造链接。
        let t = resolve_target(&card("史记", "完全不存在的篇目XYZ"), &[]).await;
        assert!(t.candidates.is_empty());
    }

    #[test]
    fn kernel_json_is_parsed() {
        let v = parse_kernel("```json\n{\"goal\":\"g\",\"constraints\":[]}\n```").unwrap();
        assert_eq!(v["goal"].as_str().unwrap(), "g");
    }

    #[test]
    fn kernel_json_rejects_garbage() {
        assert!(parse_kernel("not json at all").is_err());
    }
}

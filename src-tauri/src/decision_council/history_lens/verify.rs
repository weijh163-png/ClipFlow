//! 原文核验（口径 §3C）。
//!
//! 强制规则：
//! - **对每条拟展示为"已核验"的古文，实际抓取源文本并比对字句**；
//! - 保留来源 URL、作品名、卷/篇、章节定位、访问时间、源文本片段、片段哈希；
//! - **无法定位就标"待核验"**，不得生成貌似准确的引文、篇卷与伪链接。
//!
//! 繁简字形处理（阶段 0 实测结论）：
//! ctext 对同一篇目同时提供 `/zh`（繁體）与 `/zhs`（简体）两个版本，
//! 且**段落锚点 id 完全相同**（实测《商君列傳》11 段 id 一一对应、
//! 逐段字数全等）。因此不必自建繁简对照表：
//! **同一锚点在两个版本各取一次，任一版本逐字命中即算命中**。
//!
//! 比对策略：先精确子串匹配；失败再做**标点与空白归一**后的匹配；
//! 再失败则判定为「未命中」，**绝不**用"大概意思相似"蒙混过关。

use serde_json::{json, Value};

use super::schema;
use super::sources::{self, sha256_hex, Fetched};
use super::store;
use super::{VERIFY_DEGRADED, VERIFY_NOT_FOUND, VERIFY_PENDING, VERIFY_VERIFIED};

/// 抓取回调类型：boxed future（`impl Trait` 不能用于 `Fn` trait bound）。
pub type FetchFuture = std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<Fetched, String>> + Send>,
>;

/// 一次核验的结果。
#[derive(Debug, Clone)]
pub struct VerifyOutcome {
    pub state: String,
    pub source_url: String,
    pub quote_location: String,
    pub exact_quote: String,
    pub retrieval_time: String,
    pub edition_note: String,
    pub snippet_hash: String,
    pub detail: String,
    /// 双源冲突说明（口径 §8 要求覆盖"古籍两来源说法冲突"）。
    pub conflict_note: String,
    /// 实际命中的来源数量（跨来源冲突检测的样本量）。
    pub sources_count: usize,
    /// 真实匹配比率（**不是**硬编码 1.0；口径 §4 禁止虚构相似度）。
    pub match_ratio: f64,
}

/// 标点与空白归一：用于在原文排版差异下做逐字比对。
///
/// 只处理**排版噪声**（标点、空白、全角空格），**不做**同义改写、
/// 不做繁简转换（繁简由双版本解决），更不做模糊匹配。
pub fn normalize_for_compare(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            // 去掉所有空白（含全角空格、换行、Tab）
            c if c.is_whitespace() || c == '\u{3000}' => {}
            // 中英文标点：比对时统一去掉。
            // ⚠️ 必须覆盖**全部**引号形态：直角「」『』、弯引号“”‘’、
            // 书名号《》、方头括号【】。实测 ctext 简体版用弯引号“”，
            // 维基文库用直角「」，两者混用会导致归一化后仍不相等。
            '，' | '。' | '、' | '；' | '：' | '？' | '！' | '（' | '）' | '《' | '》'
            | '「' | '」' | '『' | '』' | '【' | '】' | '…' | '—' | '～' | '·'
            | '“' | '”' | '‘' | '’' | '〈' | '〉' | '［' | '］' | '｛' | '｝'
            | 'ー' | '々' | '〃' => {}
            ',' | '.' | ';' | ':' | '?' | '!' | '(' | ')' | '[' | ']' | '{' | '}'
            | '"' | '\'' | '`' | '-' | '_' | '*' | '/' | '\\' | '|' | '<' | '>' | '&'
            | '#' | '$' | '%' | '^' | '+' | '=' | '~' | '@' => {}
            _ => out.push(c),
        }
    }
    out
}

/// 判断候选引文是否在原文中命中。
///
/// 返回 `(是否命中, 归一后匹配比率, 定位串)`。
pub fn match_quote(text: &str, quote: &str) -> (bool, f64, String) {    let q = quote.trim();
    if q.is_empty() {
        return (false, 0.0, String::new());
    }
    // 1) 精确子串匹配。
    if let Some(pos) = text.find(q) {
        return (true, 1.0, format!("原文偏移 {pos}，逐字一致"));
    }
    // 2) 标点/空白归一后匹配。
    let nq = normalize_for_compare(q);
    if nq.is_empty() {
        return (false, 0.0, String::new());
    }
    let ntext = normalize_for_compare(text);
    if let Some(pos) = ntext.find(&nq) {
        let ratio = nq.chars().count() as f64 / ntext.chars().count().max(1) as f64;
        return (true, ratio.min(1.0), format!("归一化后命中（原文偏移 {pos}）"));
    }
    // 3) 逐字符滑窗最长公共子串占比（只用于报告接近程度，**不作为通过依据**）。
    let ratio = longest_common_ratio(&nq, &ntext);
    (false, ratio, format!("未逐字命中，最长连续重合占比 {ratio:.2}"))
}

/// 最长公共子串长度占比（诊断用，不作为通过依据）。
pub fn longest_common_ratio(a: &str, b: &str) -> f64 {
    let av: Vec<char> = a.chars().collect();
    let bv: Vec<char> = b.chars().collect();
    if av.is_empty() || bv.is_empty() {
        return 0.0;
    }
    let mut best = 0usize;
    let mut prev = vec![0usize; bv.len() + 1];
    for i in 1..=av.len() {
        let mut cur = vec![0usize; bv.len() + 1];
        for j in 1..=bv.len() {
            if av[i - 1] == bv[j - 1] {
                cur[j] = prev[j - 1] + 1;
                if cur[j] > best {
                    best = cur[j];
                }
            }
        }
        prev = cur;
    }
    best as f64 / av.len() as f64
}

/// 从 ctext 抓取的文本中定位段落锚点。
///
/// ctext 正文段落带 `<tr id="nNNNN">` 锚点，但 `extract_text` 已把标签去掉。
/// 这里用**段首 12 字**反查锚点，保证"章节定位"可复核。
pub fn locate_anchor(text: &str, anchor_hint: &str) -> String {
    let hint = anchor_hint.trim();
    if hint.is_empty() {
        return String::new();
    }
    if text.contains(hint) {
        return hint.to_string();
    }
    // 用候选引文首字反查所在段落序号。
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    for (i, line) in lines.iter().enumerate() {
        if line.contains(hint) {
            return format!("段 {}/{}", i + 1, lines.len());
        }
    }
    String::new()
}

/// 一个来源上的**真实命中记录**。
///
/// 口径 §4 要求案例卡给出「卷/篇/章节定位」，因此这里记录的是
/// 段落锚点（ctext 的 `nNNNN`、维基文库的 `第3段`），
/// 而**不是**字节偏移 —— 偏移对读者不可复核。
#[derive(Debug, Clone)]
pub struct SourceHit {
    /// 命中所在来源的 URL。
    pub url: String,
    /// 来源主机名（用于区分「同源不同版本」与「跨源」）。
    pub host: String,
    /// 版本标识（ctext 的 `zh` / `zhs`、维基文库的页面路径）。
    pub variant: String,
    /// 段落锚点 id（可人工复核的定位）。
    pub anchor_id: String,
    /// 命中所在段落的原文。
    pub anchor_text: String,
    /// 真实匹配比率（来自 `match_quote`，**不是**硬编码 1.0）。
    pub ratio: f64,
}

/// 在段落锚点列表里定位引文所在段落。
///
/// 返回 `(锚点 id, 段落原文)`。找不到返回 `None` —— 调用方不得编造定位。
pub fn locate_in_anchors(anchors: &[sources::Anchor], quote: &str) -> Option<(String, String)> {
    let nq = normalize_for_compare(quote);
    if nq.is_empty() {
        return None;
    }
    // 先找"段落包含完整引文"的锚点（最精确）。
    for a in anchors {
        if normalize_for_compare(&a.text).contains(&nq) {
            return Some((a.id.clone(), a.text.clone()));
        }
    }
    // 再找"引文首字落在该段"的锚点（引文可能跨段）。
    let head: String = nq.chars().take(12).collect();
    if head.is_empty() {
        return None;
    }
    for a in anchors {
        if normalize_for_compare(&a.text).contains(&head) {
            return Some((a.id.clone(), a.text.clone()));
        }
    }
    None
}

/// 跨来源交叉比对的结果。
#[derive(Debug, Clone, Default)]
pub struct CrossCheck {
    /// 实际命中的来源数量。
    pub sources_count: usize,
    /// 参与比对的来源数（含未命中但成功抓取的）。
    pub fetched_count: usize,
    /// 冲突说明；无冲突时为空串。
    pub conflict_note: String,
    /// 底本差异说明（同源不同版本的字形/断句差异，不算冲突）。
    pub edition_note: String,
}

/// 对多个来源的命中结果做交叉比对。
///
/// **关键区分**（口径 §8 要求覆盖"古籍两来源说法冲突"）：
/// - **跨来源**（不同 host）同一处文本归一化后不一致 → 记为**冲突**，
///   必须让读者看到两方说法，不能默默择一；
/// - **同来源不同版本**（ctext 的繁简两版）归一化后不一致 → 这是**字形/断句差异**，
///   属于底本差异，**不算冲突**，但要写进底本说明。
///
/// 归一化只剥离标点空白、**不做繁简转换**，因此繁简两版的字形差异必然被检出 ——
/// 这正是我们要区分两类差异的原因。
pub fn cross_check(hits: &[SourceHit], fetched_count: usize) -> CrossCheck {
    let mut result = CrossCheck {
        sources_count: hits.len(),
        fetched_count,
        ..Default::default()
    };
    if hits.is_empty() {
        return result;
    }

    // 按 host 分组。
    let mut hosts: Vec<String> = Vec::new();
    for h in hits {
        if !hosts.contains(&h.host) {
            hosts.push(h.host.clone());
        }
    }

    // 同 host 的版本差异（底本差异）。
    if hosts.len() == 1 && hits.len() > 1 {
        let mut texts: Vec<String> = Vec::new();
        for h in hits {
            let n = normalize_for_compare(&h.anchor_text);
            if !texts.contains(&n) {
                texts.push(n);
            }
        }
        if texts.len() > 1 {
            result.edition_note = format!(
                "同一来源（{}）的 {} 个版本在标点归一后文本仍不相同，判定为底本/字形差异（非冲突），\
                 长度分别为 {}",
                hits[0].host,
                hits.len(),
                texts
                    .iter()
                    .map(|t| t.chars().count())
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(" / ")
            );
        } else {
            result.edition_note = format!(
                "同一来源（{}）的 {} 个版本文本一致",
                hits[0].host,
                hits.len()
            );
        }
        return result;
    }

    // 跨来源：比较各来源的归一化文本。
    let mut by_text: Vec<(String, Vec<String>)> = Vec::new();
    for h in hits {
        let n = normalize_for_compare(&h.anchor_text);
        match by_text.iter_mut().find(|(t, _)| *t == n) {
            Some((_, urls)) => urls.push(h.url.clone()),
            None => by_text.push((n, vec![h.url.clone()])),
        }
    }
    if by_text.len() > 1 {
        let detail = by_text
            .iter()
            .map(|(t, urls)| {
                format!(
                    "{}（归一后 {} 字）",
                    urls.first().cloned().unwrap_or_default(),
                    t.chars().count()
                )
            })
            .collect::<Vec<_>>()
            .join("；");
        result.conflict_note = format!(
            "两个来源在同一处的记载不一致（标点归一后仍不相同）：{detail}。\
             本案例引用的是其中一种说法，另一说法同样有效，需人工复核后再引用。"
        );
    } else if hosts.len() > 1 {
        result.edition_note = format!(
            "{} 个来源（{}）在标点归一后文本一致",
            hosts.len(),
            hosts.join("、")
        );
    }
    result
}

/// 核验一个候选案例卡 —— **本模块唯一的核验实现**。
///
/// `fetch` 由调用方注入（便于测试时替换为假 Provider），
/// 生产环境传入真实的 `WikisourceProvider` / `CtextProvider`。
///
/// 刻意**不持有数据库连接**：`rusqlite::Connection` 不是 `Send`，
/// 跨 `await` 持有会破坏 Tauri 命令的 future 约束。落库由调用方负责。
///
/// 核验流程（口径 §3C）：
/// 1. 抓取**全部**候选来源（不"命中即停"），否则无法做跨源冲突检测；
/// 2. 每个来源做逐字比对（精确 → 标点归一），并定位到**段落锚点**；
/// 3. 跨来源比对归一化文本，区分「跨源冲突」与「同源版本/底本差异」；
/// 4. 命中 → `VERIFIED`；抓到页面但没命中 → `NOT_FOUND`；
///    一个来源都没抓到 → `DEGRADED`（断网 / 429 / 超时 / 站点拒绝）。
pub async fn verify_case(
    quote: &str,
    target: &QuoteTarget,
    // ⚠️ 必须带 `+ Send + Sync`：`&dyn Fn(...)` 默认不是 `Send`，
    // 会让本函数的 future 失去 `Send` 性质，进而让 Tauri 命令编译失败。
    fetch: &(dyn Fn(&str, &str) -> FetchFuture + Send + Sync),
) -> VerifyOutcome {
    if quote.trim().is_empty() {
        return VerifyOutcome {
            state: VERIFY_PENDING.into(),
            source_url: String::new(),
            quote_location: String::new(),
            exact_quote: String::new(),
            retrieval_time: String::new(),
            edition_note: String::new(),
            snippet_hash: String::new(),
            detail: "候选未给出引文，无法核验；保留为待核验，不展示为已核验史料".into(),
            conflict_note: String::new(),
            sources_count: 0,
            match_ratio: 0.0,
        };
    }

    let mut hits: Vec<SourceHit> = Vec::new();
    let mut fetched = 0usize;
    let mut last_err = String::new();
    let mut best_ratio = 0.0f64;

    for (url, variant) in target.urls() {
        match fetch(&target.source_kind, &url).await {
            Ok(page) => {
                fetched += 1;
                let (hit, ratio, _) = match_quote(&page.text, quote);
                if hit {
                    best_ratio = best_ratio.max(ratio);
                    let (anchor_id, anchor_text) =
                        locate_in_anchors(&page.anchors, quote).unwrap_or_else(|| {
                            (String::new(), quote.to_string())
                        });
                    let host = sources::split_url(&page.url)
                        .map(|(h, _)| h)
                        .unwrap_or_else(|| target.source_kind.clone());
                    hits.push(SourceHit {
                        url: page.url.clone(),
                        host,
                        variant,
                        anchor_id,
                        anchor_text,
                        ratio,
                    });
                } else {
                    last_err = format!("{} 未命中引文", page.url);
                }
            }
            Err(e) => last_err = e,
        }
    }

    let cross = cross_check(&hits, fetched);

    if !hits.is_empty() {
        let primary = &hits[0];
        let snippet = extract_snippet(&primary.anchor_text, quote, 240);
        return VerifyOutcome {
            state: VERIFY_VERIFIED.into(),
            source_url: primary.url.clone(),
            quote_location: if primary.anchor_id.is_empty() {
                target.locator.clone()
            } else {
                primary.anchor_id.clone()
            },
            exact_quote: if snippet.trim().is_empty() {
                quote.to_string()
            } else {
                snippet
            },
            retrieval_time: now_iso(),
            edition_note: if cross.edition_note.is_empty() {
                build_edition_note(&target.source_kind, &primary.variant)
            } else {
                cross.edition_note
            },
            snippet_hash: sha256_hex(quote),
            detail: format!(
                "已抓取并逐字命中（{} 个来源命中 / 共抓取 {} 个候选，定位 {}）",
                hits.len(),
                fetched,
                if primary.anchor_id.is_empty() {
                    "（未定位到段落锚点）"
                } else {
                    primary.anchor_id.as_str()
                }
            ),
            conflict_note: cross.conflict_note.clone(),
            sources_count: hits.len(),
            match_ratio: best_ratio,
        };
    }

    if fetched > 0 {
        // 抓到了页面但引文没命中 —— 这是「核验失败」，不是「没联网」。
        return VerifyOutcome {
            state: VERIFY_NOT_FOUND.into(),
            source_url: String::new(),
            quote_location: String::new(),
            exact_quote: String::new(),
            retrieval_time: String::new(),
            edition_note: String::new(),
            snippet_hash: String::new(),
            detail: format!(
                "已抓取 {fetched} 个来源，但引文均未逐字命中：{last_err}。\
                 按规则保留为待核验，不生成貌似准确的引文与篇卷。"
            ),
            conflict_note: String::new(),
            sources_count: 0,
            match_ratio: best_ratio,
        };
    }

    // 一个来源都没抓到 —— 降级（断网 / 429 / 超时 / 站点拒绝）。
    degraded_outcome(&last_err)
}

/// 从原文中截取引文所在片段（带上下文）。
///
/// 注意：中文是 UTF-8 多字节，**必须用字符边界切片**，
/// 直接用字节偏移会切在字符中间导致 panic（实测踩过）。
pub fn extract_snippet(text: &str, quote: &str, window: usize) -> String {
    let q = quote.trim();
    match text.find(q) {
        Some(pos) => {
            let chars: Vec<char> = text.chars().collect();
            // 把字节偏移换成字符偏移。
            let char_idx = text[..pos].chars().count();
            let quote_chars = q.chars().count();
            let start = char_idx.saturating_sub(window / 2);
            let end = (char_idx + quote_chars + window / 2).min(chars.len());
            let mut s: String = chars[start..end].iter().collect();
            if start > 0 {
                s.insert_str(0, "…");
            }
            if end < chars.len() {
                s.push('…');
            }
            s
        }
        None => {
            // 归一命中时给出定位不到的提示。
            let nq = normalize_for_compare(q);
            let ntext = normalize_for_compare(text);
            if ntext.contains(&nq) {
                format!("（原文标点排版差异较大）{q}")
            } else {
                q.to_string()
            }
        }
    }
}

/// 构建底本/版本说明（对外公开，供运行时模块复用）。
pub fn edition_note_for(source_kind: &str, variant: &str) -> String {
    build_edition_note(source_kind, variant)
}

/// 构建底本/版本说明。
fn build_edition_note(source_kind: &str, variant: &str) -> String {
    match source_kind {
        "ctext" => format!(
            "中国哲学书电子化计划（ctext.org）{} 版本；维基文库同名篇目为另一底本，文字或有异文",
            if variant == "zhs" { "简体" } else { "繁体" }
        ),
        "wikisource" => "维基文库（zh.wikisource.org）公有领域底本，页面标注的最后编辑时间见来源页".into(),
        _ => String::new(),
    }
}

/// 核验目标：候选来源地址集合。
#[derive(Debug, Clone, Default)]
pub struct QuoteTarget {
    pub source_kind: String,
    pub locator: String,
    /// 候选 URL 列表；`(url, variant)`。
    pub candidates: Vec<(String, String)>,
}

impl QuoteTarget {
    pub fn urls(&self) -> Vec<(String, String)> {
        self.candidates.clone()
    }
}

/// 记录核验流水。
fn log(
    conn: &rusqlite::Connection,
    session_id: &str,
    case_id: &str,
    work_title: &str,
    target: &QuoteTarget,
    outcome: &VerifyOutcome,
    matched: bool,
    ratio: f64,
) {
    let entry = json!({
        "session_id": session_id,
        "case_id": case_id,
        "work_title": work_title,
        "query_term": target.locator,
        "source_kind": target.source_kind,
        "source_url": outcome.source_url,
        "quote_location": outcome.quote_location,
        "matched": matched,
        "match_ratio": ratio,
        "conflict_note": outcome.conflict_note,
        "state": outcome.state,
        "detail": outcome.detail,
    });
    let _ = store::log_verification(conn, &entry);
}

/// 当前时间（RFC3339 风格，UTC）。
pub fn now_iso() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// 降级态：无联网检索能力或服务失效时使用。
pub fn degraded_outcome(reason: &str) -> VerifyOutcome {
    VerifyOutcome {
        state: VERIFY_DEGRADED.into(),
        source_url: String::new(),
        quote_location: String::new(),
        exact_quote: String::new(),
        retrieval_time: String::new(),
        edition_note: String::new(),
        snippet_hash: String::new(),
        detail: format!(
            "本次未完成原文核对（{reason}）。以下内容为模型记忆提供的历史候选与启发，\
             **不得视为已核验历史案例**，也不按古籍已证实事实影响委员会证据等级。"
        ),
        conflict_note: String::new(),
        sources_count: 0,
        match_ratio: 0.0,
    }
}

/// 把核验结果写回案例卡。
pub fn apply_outcome(
    conn: &rusqlite::Connection,
    case_id: &str,
    outcome: &VerifyOutcome,
) -> Result<(), String> {
    schema::update_verification(
        conn,
        case_id,
        &outcome.state,
        &outcome.source_url,
        &outcome.quote_location,
        &outcome.exact_quote,
        &outcome.retrieval_time,
        &outcome.edition_note,
    )?;
    // 冲突说明与命中来源数单独落列（口径 §8 要求冲突可追溯）。
    schema::update_sources(
        conn,
        case_id,
        &outcome.conflict_note,
        outcome.sources_count as i64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "公孫鞅者，衛之諸庶孽公子也，名鞅，姓公孫氏。\
甘龍曰：「夫仁者不憂。」秦孝公既見衛鞅，語事良久。";

    #[test]
    fn exact_quote_is_matched() {
        let (hit, ratio, _) = match_quote(SRC, "甘龍曰：「夫仁者不憂。」");
        assert!(hit);
        assert_eq!(ratio, 1.0);
    }

    #[test]
    fn quote_with_different_punctuation_still_matches_after_normalization() {
        let (hit, _, _) = match_quote(SRC, "甘龍曰:夫仁者不憂");
        assert!(hit, "仅标点差异应算命中");
    }

    #[test]
    fn wrong_quote_is_not_matched() {
        let (hit, ratio, detail) = match_quote(SRC, "商鞅曰：「治世不一道，便國不法古」");
        assert!(!hit, "不存在的引文不得命中");
        assert!(ratio < 1.0);
        assert!(detail.contains("未逐字命中"));
    }

    #[test]
    fn empty_quote_is_never_matched() {
        assert!(!match_quote(SRC, "").0);
        assert!(!match_quote(SRC, "   ").0);
    }

    #[test]
    fn normalization_strips_punctuation_and_space_only() {
        assert_eq!(normalize_for_compare("甲，乙。丙"), "甲乙丙");
        assert_eq!(normalize_for_compare("甲 乙\t丙"), "甲乙丙");
        // 不做同义改写。
        assert_ne!(normalize_for_compare("商鞅"), normalize_for_compare("商君"));
    }

    #[test]
    fn longest_common_ratio_is_diagnostic_only() {
        let r = longest_common_ratio("甘龍曰夫仁者不憂", "公孫鞅者衛之諸庶孽公子也");
        assert!(r > 0.0);
        assert!(r < 1.0);
    }

    #[test]
    fn snippet_contains_quote_and_context() {
        let s = extract_snippet(SRC, "甘龍曰", 20);
        assert!(s.contains("甘龍曰"));
        assert!(s.contains('…'));
    }

    #[test]
    fn degraded_outcome_states_no_verification() {
        let o = degraded_outcome("网络不可用");
        assert_eq!(o.state, VERIFY_DEGRADED);
        assert!(o.detail.contains("未完成原文核对"));
        assert!(o.detail.contains("不得视为已核验"));
    }

    #[test]
    fn anchor_locate_returns_hint_when_present() {
        assert_eq!(locate_anchor(SRC, "甘龍"), "甘龍");
    }

    // ── 段落锚点定位 ──────────────────────────────────────────────

    fn anchors() -> Vec<sources::Anchor> {
        vec![
            sources::Anchor {
                id: "n7614".into(),
                text: "公孫鞅者，衛之諸庶孽公子也，名鞅，姓公孫氏。".into(),
            },
            sources::Anchor {
                id: "n7615".into(),
                text: "甘龍曰：「夫仁者不憂。」秦孝公既見衛鞅，語事良久。".into(),
            },
        ]
    }

    #[test]
    fn locate_in_anchors_finds_the_exact_paragraph() {
        let (id, text) = locate_in_anchors(&anchors(), "甘龍曰：「夫仁者不憂。」")
            .expect("应定位到段落");
        assert_eq!(id, "n7615");
        assert!(text.contains("夫仁者不憂"));
    }

    #[test]
    fn locate_in_anchors_returns_none_when_absent() {
        assert!(locate_in_anchors(&anchors(), "根本不在这段里的话").is_none());
    }

    #[test]
    fn locate_in_anchors_handles_quote_spanning_paragraphs() {
        // 引文跨段时，退化为"首字落在哪段"的定位。
        let (id, _) = locate_in_anchors(&anchors(), "秦孝公既見衛鞅").expect("应定位");
        assert_eq!(id, "n7615");
    }

    // ── 跨来源冲突检测 ────────────────────────────────────────────

    fn hit(host: &str, variant: &str, text: &str) -> SourceHit {
        SourceHit {
            url: format!("https://{host}/{variant}"),
            host: host.to_string(),
            variant: variant.to_string(),
            anchor_id: "n7615".into(),
            anchor_text: text.to_string(),
            ratio: 1.0,
        }
    }

    #[test]
    fn cross_source_difference_is_reported_as_conflict() {
        let hits = vec![
            hit("zh.wikisource.org", "a", "甘龍曰：「夫仁者不憂。」"),
            hit("ctext.org", "b", "甘龍曰：「夫仁者不喜。」"),
        ];
        let c = cross_check(&hits, 2);
        assert_eq!(c.sources_count, 2);
        assert!(!c.conflict_note.is_empty(), "跨源不一致必须记为冲突");
        assert!(c.conflict_note.contains("记载不一致"));
        assert!(c.conflict_note.contains("需人工复核"));
    }

    #[test]
    fn cross_source_agreement_is_not_a_conflict() {
        let hits = vec![
            hit("zh.wikisource.org", "a", "甘龍曰：「夫仁者不憂。」"),
            hit("ctext.org", "b", "甘龍曰：「夫仁者不憂。」"),
        ];
        let c = cross_check(&hits, 2);
        assert!(c.conflict_note.is_empty(), "两源一致不得误报冲突");
        assert!(c.edition_note.contains("一致"));
    }

    #[test]
    fn same_source_different_versions_are_edition_difference_not_conflict() {
        // ctext 繁简两版：字形不同但不是冲突，必须归入底本差异。
        let hits = vec![
            hit("ctext.org", "zh", "甘龍曰：「夫仁者不憂。」"),
            hit("ctext.org", "zhs", "甘龙曰：“夫仁者不忧。”"),
        ];
        let c = cross_check(&hits, 2);
        assert!(c.conflict_note.is_empty(), "同源版本差异不得记为冲突");
        assert!(c.edition_note.contains("底本"));
    }

    #[test]
    fn no_hits_means_no_conflict_and_no_sources() {
        let c = cross_check(&[], 0);
        assert_eq!(c.sources_count, 0);
        assert!(c.conflict_note.is_empty());
    }

    #[test]
    fn single_source_hit_is_not_a_conflict() {
        let c = cross_check(&[hit("ctext.org", "zh", "甘龍曰")], 1);
        assert!(c.conflict_note.is_empty());
        assert_eq!(c.sources_count, 1);
    }
}

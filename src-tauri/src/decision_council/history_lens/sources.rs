//! 真实网页检索与原文抓取适配器（口令 §3B）。
//!
//! 设计原则（逐条对应口径 §3）：
//! - **可插拔 `SearchProvider` 接口** —— 换源不影响上层；口径 §3D 明确要求
//!   「不要将 API 聊天能力误当成网页检索能力」，所以聊天与检索是两条独立通道。
//! - **来源许可校验** —— 抓取前先读该源 robots.txt，按 `User-agent: *` 组
//!   判定路径是否被禁；被禁就不抓。
//! - **频率限制** —— 每个来源单独限速（维基文库 `Crawl-delay: 5`、
//!   ctext `Crawl-delay: 2`），并有全局最小间隔兜底。
//! - **超时** —— 连接与读取各有上限，避免挂死。
//! - **缓存** —— 命中缓存不重复抓取；可清除（见 `store::clear_fetch_cache`）。
//! - **后备来源** —— 首选源失败自动降级到后备源。
//! - **不硬编码无法验证的章节网址** —— 篇名 → URL 的映射由**运行时抓取**
//!   目录页解析得到（维基文库 `/wiki/史記`、ctext `/shiji/zh`），
//!   不在代码里写死具体卷号链接。
//! - **不擅自大规模爬取** —— 每次会议最多抓取有限篇目，且逐篇限速。

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

/// 正文中的一个**可定位段落**。
///
/// 口径 §4 要求案例卡必须给出「卷/篇/章节定位」，而不是字节偏移。
/// 因此抽取阶段就把段落锚点（ctext 的 `nNNNN`、维基文库的段落序号）
/// 与该段文本一起保留下来，供核验阶段做真实定位与跨源比对。
#[derive(Debug, Clone)]
pub struct Anchor {
    /// 锚点标识（如 ctext 的 `n7614`、维基文库的 `第3段`）。
    pub id: String,
    /// 该锚点对应的段落文本。
    pub text: String,
}

/// 抓取结果的统一表示。
#[derive(Debug, Clone)]
pub struct Fetched {
    pub url: String,
    pub title: String,
    /// 定位串（卷/篇/段锚点）。
    pub locator: String,
    /// 抽取出的正文（纯文本）。
    pub text: String,
    /// 原始 HTML —— 目录页解析链接时需要（只在本进程内使用，不落库）。
    pub html: String,
    /// 正文整体哈希。
    pub content_hash: String,
    pub http_status: i64,
    /// 可定位段落列表（口径 §4 的「章节定位」与跨源比对都依赖它）。
    pub anchors: Vec<Anchor>,
}

/// 检索适配器接口：可插拔（口径 §3B）。
///
/// 刻意做成**异步**：真实抓取必须走网络 I/O，而本模块的调用方
/// （委员会引擎）本身就是异步上下文。同步包装会引入嵌套运行时问题。
pub trait SearchProvider: Send + Sync {
    /// 来源标识（写入 `source_kind`）。
    fn kind(&self) -> &str;
    /// 该来源是否允许自动抓取（用于许可与授权判断）。
    fn allowed(&self) -> bool;
    /// 抓取给定 URL 的正文。失败返回错误字符串，不 panic。
    fn fetch(&self, url: &str) -> impl std::future::Future<Output = Result<Fetched, String>> + Send;
}

/// ── HTTP 客户端：按 WinINET 注册表走系统代理 ──────────────────────
///
/// **实测结论（2026-10-25）**：
/// - 直连 `zh.wikisource.org` 会超时（15s 无响应）；
/// - 经 Clash `127.0.0.1:7892` 正常 200；
/// - 环境变量 `HTTP_PROXY` 指向 `127.0.0.1:12130`，**该端口不通**。
///
/// 因此本模块**不读环境变量**，而是像 `ai_provider.rs` 那样读
/// Windows 注册表的 `ProxyEnable` / `ProxyServer`。这是能否真正抓到
/// 古籍原文的分水岭。
fn build_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .connect_timeout(Duration::from_secs(15))
        .user_agent(USER_AGENT)
        .redirect(reqwest::redirect::Policy::limited(3));

    #[cfg(windows)]
    {
        // 与 ai_provider.rs 一致：显式归一化当前用户的 WinINET 代理，
        // 避免裸 host:port 被当成 TLS 代理。证书校验保持开启。
        let settings = windows_registry::CURRENT_USER
            .open("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
            .ok();
        if let Some(r) = settings {
            if r.get_u32("ProxyEnable").unwrap_or(0) != 0 {
                let value = r.get_string("ProxyServer").unwrap_or_default();
                let host = if value.contains('=') {
                    value
                        .split(';')
                        .find_map(|p| p.trim().strip_prefix("https="))
                        .or_else(|| value.split(';').find_map(|p| p.trim().strip_prefix("http=")))
                        .unwrap_or("")
                } else {
                    value.trim()
                };
                if !host.is_empty() {
                    let url = if host.contains("://") {
                        host.to_string()
                    } else {
                        format!("http://{host}")
                    };
                    let bypass = r
                        .get_string("ProxyOverride")
                        .unwrap_or_default()
                        .replace(';', ",")
                        .replace("*.", "");
                    if let Ok(proxy) = reqwest::Proxy::all(&url) {
                        builder = builder
                            .no_proxy()
                            .proxy(proxy.no_proxy(reqwest::NoProxy::from_string(&bypass)));
                    }
                }
            }
        }
    }
    builder
        .build()
        .map_err(|e| format!("初始化历史检索连接失败：{e}"))
}

/// 明确的 User-Agent。**不使用** GPTBot / ChatGPT-User 等被 ctext 拒绝的 UA。
pub const USER_AGENT: &str =
    "HistoryLens/0.1 (local desktop research tool; single-user; respects robots.txt)";

// ── 限速 ─────────────────────────────────────────────────────────

/// 每个来源的最小请求间隔（秒），来自各自 robots.txt 的 Crawl-delay。
fn crawl_delay(source_kind: &str) -> u64 {
    match source_kind {
        "wikisource" => 5,
        "ctext" => 2,
        _ => 2,
    }
}

fn last_hit() -> &'static Mutex<HashMap<String, Instant>> {
    static MAP: std::sync::OnceLock<Mutex<HashMap<String, Instant>>> = std::sync::OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 按来源限速：同一来源两次请求间隔不得小于 `Crawl-delay`。
fn throttle(source_kind: &str) {
    let delay = Duration::from_secs(crawl_delay(source_kind));
    let mut map = match last_hit().lock() {
        Ok(m) => m,
        Err(_) => return,
    };
    if let Some(prev) = map.get(source_kind) {
        let elapsed = prev.elapsed();
        if elapsed < delay {
            std::thread::sleep(delay - elapsed);
        }
    }
    map.insert(source_kind.to_string(), Instant::now());
}

// ── robots 校验 ──────────────────────────────────────────────────

/// 读取并缓存某来源的 robots.txt 规则。
async fn robots_rules(host: &str) -> Vec<(String, String)> {
    static MAP: std::sync::OnceLock<Mutex<HashMap<String, Vec<(String, String)>>>> =
        std::sync::OnceLock::new();
    let cache = MAP.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock() {
        if let Some(rules) = map.get(host) {
            return rules.clone();
        }
    }
    let mut rules: Vec<(String, String)> = Vec::new();
    if let Ok(client) = build_client(20) {
        if let Ok(resp) = client.get(format!("https://{host}/robots.txt")).send().await {
            if resp.status().is_success() {
                if let Ok(body) = resp.text().await {
                    rules = parse_robots(&body);
                }
            }
        }
    }
    if let Ok(mut map) = cache.lock() {
        map.insert(host.to_string(), rules.clone());
    }
    rules
}

/// 解析 robots.txt，取 `User-agent: *` 组（口径 §3B 要求对通用 UA 生效）。
///
/// 注意：`User-agent: *` 组可能分散在文件中（维基文库就有两段），
/// 这里把**所有** `*` 组的规则合并 —— 取最严格的解释。
pub fn parse_robots(body: &str) -> Vec<(String, String)> {
    let mut rules = Vec::new();
    let mut in_star = false;
    let mut saw_any_agent = false;
    for line in body.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("User-agent:").or_else(|| line.strip_prefix("User-Agent:")) {
            let agent = rest.trim().to_lowercase();
            saw_any_agent = true;
            in_star = agent == "*";
            continue;
        }
        if let Some(rest) = line.strip_prefix("Disallow:") {
            if in_star {
                rules.push(("disallow".into(), rest.trim().to_string()));
            }
        } else if let Some(rest) = line.strip_prefix("Allow:") {
            if in_star {
                rules.push(("allow".into(), rest.trim().to_string()));
            }
        } else if let Some(rest) = line.strip_prefix("Crawl-delay:") {
            if in_star {
                rules.push(("crawl_delay".into(), rest.trim().to_string()));
            }
        }
    }
    let _ = saw_any_agent;
    rules
}

/// 判断某路径是否被 robots 允许。
///
/// 规则：最长匹配优先；同长度时 `Allow` 胜出（标准 robots 语义）。
pub fn path_allowed(rules: &[(String, String)], path: &str) -> bool {
    let mut best_allow: Option<(usize, bool)> = None;
    for (kind, pattern) in rules {
        if kind == "crawl_delay" {
            continue;
        }
        if !pattern_matches(pattern, path) {
            continue;
        }
        let len = pattern.len();
        let allow = kind == "allow";
        match best_allow {
            Some((blen, ballow)) if blen > len => {}
            Some((blen, ballow)) if blen == len && ballow => {}
            _ => best_allow = Some((len, allow)),
        }
    }
    match best_allow {
        // 空 Disallow 规则等价于允许全部。
        None => true,
        Some((_, allowed)) => allowed,
    }
}

/// robots 路径匹配：支持 `*` 通配与 `$` 结尾锚定。
fn pattern_matches(pattern: &str, path: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    let anchored = pattern.ends_with('$');
    let core = if anchored {
        &pattern[..pattern.len() - 1]
    } else {
        pattern
    };
    let parts: Vec<&str> = core.split('*').collect();
    let mut pos = 0usize;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        match path[pos..].find(part) {
            Some(idx) => {
                if i == 0 && !anchored && parts.len() > 1 {
                    // 前缀通配：允许任意前缀。
                }
                pos += idx + part.len();
            }
            None => return false,
        }
    }
    if anchored {
        return path.ends_with(core);
    }
    true
}

// ── HTML → 正文 ──────────────────────────────────────────────────

/// 从 HTML 抽取可读正文。
///
/// 两个来源的正文容器结构不同（见阶段 0 检查记录 §3）：
/// - 维基文库：`<div class="mw-content-ltr mw-parser-output">`
/// - ctext：`<td class="ctext">`（英文译文在 `class="etext"`，必须排除）
///
/// 返回 `(正文, 标题, 可定位段落)`。段落列表是口径 §4「章节定位」的依据，
/// 也是跨来源冲突检测的比对单元。
pub fn extract_text(html: &str, source_kind: &str) -> (String, String, Vec<Anchor>) {
    match source_kind {
        "ctext" => extract_ctext(html),
        _ => extract_wikisource(html),
    }
}

/// 维基文库正文抽取。
///
/// 段落锚点：维基文库正文用 `<p>` 分段，没有 ctext 那样的 `nNNNN` id，
/// 因此这里用「段落序号」作为锚点标识（如 `第3段`），配合页面标题
/// （`史記/卷068`）就能形成可人工复核的定位。
fn extract_wikisource(html: &str) -> (String, String, Vec<Anchor>) {
    let start = match html.find("mw-content-ltr mw-parser-output") {
        Some(i) => i,
        None => return (String::new(), String::new(), Vec::new()),
    };
    let mut seg = &html[start..];
    // 截到页面底部注释之前，避免把站点导航、协议脚注混进正文。
    if let Some(idx) = seg.find("此页面最后编辑于") {
        seg = &seg[..idx];
    }
    let anchors = split_wikisource_paragraphs(seg);
    let text = anchors
        .iter()
        .map(|a| a.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    let title = extract_title(html);
    (text, title, anchors)
}

/// 把维基文库正文按 `<p>` 切成可定位段落。
fn split_wikisource_paragraphs(html: &str) -> Vec<Anchor> {
    let mut anchors = Vec::new();
    let mut index = 0usize;
    for m in html.match_indices("<p") {
        let start = m.0;
        let rest = &html[start..];
        // 段落边界：下一个 `<p` 或正文区结束。
        let end = rest[3..]
            .find("<p")
            .map(|e| start + 3 + e)
            .unwrap_or(html.len());
        let block = &html[start..end];
        let t = html_to_text(block);
        let t = t.trim();
        if t.is_empty() {
            continue;
        }
        index += 1;
        anchors.push(Anchor {
            id: format!("第{index}段"),
            text: t.to_string(),
        });
    }
    anchors
}

/// ctext 正文抽取：取 `<td class="ctext">` 段落，跳过 `class="etext"`（英文译文）。
///
/// 段落锚点直接用 `<tr id="nNNNN">` 的 id —— 这是 ctext 提供的**稳定定位**，
/// 繁简两个版本（`/zh` 与 `/zhs`）的 id 完全一致，可直接跨版本比对。
fn extract_ctext(html: &str) -> (String, String, Vec<Anchor>) {
    let mut parts: Vec<String> = Vec::new();
    let mut anchors: Vec<Anchor> = Vec::new();
    let mut title = String::new();
    for m in html.match_indices("<tr id=\"n") {
        let start = m.0;
        let rest = &html[start..];
        let end = match rest.find("</tr>") {
            Some(e) => start + e,
            None => continue,
        };
        let block = &html[start..];
        // 锚点 id：`nNNNN`（取到引号为止）。
        let anchor_id = block[8..]
            .find('"')
            .map(|e| block[8..8 + e].to_string())
            .unwrap_or_default();
        // 只取中文列，排除译文列。
        let mut chinese = None;
        for tm in block.match_indices("<td") {
            let cell_start = tm.0;
            let cell_end = match block[cell_start..].find("</td>") {
                Some(e) => cell_start + e,
                None => continue,
            };
            let cell = &block[cell_start..cell_end];
            if cell.contains("class=\"ctext\"") && !cell.contains("class=\"etext\"") {
                chinese = Some(cell);
                break;
            }
        }
        if let Some(cell) = chinese {
            let t = html_to_text(cell);
            if !t.trim().is_empty() {
                parts.push(t.clone());
                anchors.push(Anchor {
                    id: anchor_id,
                    text: t,
                });
            }
        }
    }
    if title.is_empty() {
        // 标题取面包屑最后一段。
        if let Some(idx) = html.find("breadcrumbs") {
            let seg = &html[idx..];
            let t = html_to_text(&seg[..seg.len().min(2000)]);
            if let Some(last) = t.split('>').filter(|s| !s.trim().is_empty()).last() {
                title = last.trim().to_string();
            }
        }
        if title.is_empty() {
            title = extract_title(html);
        }
    }
    (parts.join("\n"), title, anchors)
}

/// 通用 HTML → 纯文本。
fn html_to_text(html: &str) -> String {
    let mut s = html.to_string();
    s = strip_tags(&s, "script");
    s = strip_tags(&s, "style");
    // 块级标签转换行，避免段落粘连。
    for tag in ["p", "br", "div", "tr", "li", "h1", "h2", "h3", "h4"] {
        s = s.replace(&format!("<{tag}"), "\n<{tag}");
        s = s.replace(&format!("</{tag}>"), "</{tag}>\n");
    }
    s = strip_all_tags(&s);
    s = decode_entities(&s);
    s = s.replace('\u{3000}', " ");
    // 合并空白但保留换行。
    let mut out = String::new();
    for line in s.lines() {
        let t: String = line.chars().filter(|c| !c.is_whitespace()).collect();
        if !t.is_empty() {
            out.push_str(&t);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

fn strip_tags(html: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let mut out = String::new();
    let mut rest = html;
    loop {
        match rest.find(&open) {
            Some(i) => {
                out.push_str(&rest[..i]);
                let after = &rest[i..];
                match after.find(&format!("</{tag}>")) {
                    Some(j) => rest = &after[j + tag.len() + 3..],
                    None => {
                        rest = "";
                        break;
                    }
                }
            }
            None => {
                out.push_str(rest);
                break;
            }
        }
    }
    out
}

fn strip_all_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut depth = 0usize;
    for c in html.chars() {
        match c {
            '<' => depth += 1,
            '>' => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// 解码 HTML 实体（覆盖常见命名实体 + 数字实体）。
pub fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '&' {
            // 找 ';'
            let mut j = i + 1;
            let mut entity = String::new();
            while j < bytes.len() && bytes[j] != ';' && j - i < 12 {
                entity.push(bytes[j]);
                j += 1;
            }
            if j < bytes.len() && bytes[j] == ';' {
                if let Some(decoded) = decode_entity(&entity) {
                    out.push_str(&decoded);
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn decode_entity(entity: &str) -> Option<String> {
    if let Some(num) = entity.strip_prefix('#') {
        let code = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            num.parse::<u32>().ok()?
        };
        return char::from_u32(code).map(|c| c.to_string());
    }
    Some(match entity {
        "amp" => "&".into(),
        "lt" => "<".into(),
        "gt" => ">".into(),
        "quot" => "\"".into(),
        "apos" => "'".into(),
        "nbsp" => " ".into(),
        "ldquo" => "“".into(),
        "rdquo" => "”".into(),
        "lsquo" => "‘".into(),
        "rsquo" => "’".into(),
        "middot" => "·".into(),
        "hellip" => "…".into(),
        "mdash" => "—".into(),
        "ndash" => "–".into(),
        _ => return None,
    })
}

fn extract_title(html: &str) -> String {
    if let Some(i) = html.find("<title>") {
        let rest = &html[i + 7..];
        if let Some(j) = rest.find("</title>") {
            return decode_entities(&rest[..j]).trim().to_string();
        }
    }
    String::new()
}

/// 计算 SHA-256 十六进制哈希。
pub fn sha256_hex(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

// ── 具体 Provider ────────────────────────────────────────────────

/// 维基文库 Provider。
///
/// **robots 合规**：只抓 `/wiki/` 普通文章页。
/// `Disallow: /w/`（含常规 API）与 `Disallow: /api/` 明确禁止，故不使用。
/// `Disallow: /wiki/Special:*` 亦不使用（不走站内搜索页）。
pub struct WikisourceProvider;

impl SearchProvider for WikisourceProvider {
    fn kind(&self) -> &str {
        "wikisource"
    }
    fn allowed(&self) -> bool {
        true
    }
    async fn fetch(&self, url: &str) -> Result<Fetched, String> {
        fetch_generic("wikisource", url).await
    }
}

/// 中国哲学书电子化计划 Provider。
pub struct CtextProvider;

impl SearchProvider for CtextProvider {
    fn kind(&self) -> &str {
        "ctext"
    }
    fn allowed(&self) -> bool {
        true
    }
    async fn fetch(&self, url: &str) -> Result<Fetched, String> {
        fetch_generic("ctext", url).await
    }
}

/// 通用抓取：robots 校验 → 限速 → HTTP → 抽正文 → 哈希。
pub async fn fetch_generic(source_kind: &str, url: &str) -> Result<Fetched, String> {
    let (host, path) = split_url(url).ok_or_else(|| format!("无法解析来源地址：{url}"))?;

    // 许可校验：只对本站路径判定。
    let rules = robots_rules(&host).await;
    if !rules.is_empty() && !path_allowed(&rules, &path) {
        return Err(format!(
            "来源 {host} 的 robots.txt 不允许抓取该路径（{path}），已跳过"
        ));
    }

    throttle(source_kind);
    let client = build_client(30)?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("请求 {url} 失败：{e}"))?;
    let status = resp.status().as_u16() as i64;
    if !resp.status().is_success() {
        return Err(format!("来源 {host} 返回 HTTP {status}"));
    }
    let html = resp
        .text()
        .await
        .map_err(|e| format!("读取 {url} 正文失败：{e}"))?;
    let (text, title, anchors) = extract_text(&html, source_kind);
    if text.trim().is_empty() {
        return Err(format!("来源 {host} 未抽到正文内容"));
    }
    Ok(Fetched {
        url: url.to_string(),
        title,
        locator: path.clone(),
        content_hash: sha256_hex(&text),
        text,
        html,
        http_status: status,
        anchors,
    })
}

/// 拆 URL 成 (host, path)。
pub fn split_url(url: &str) -> Option<(String, String)> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if host.is_empty() {
        return None;
    }
    Some((host.to_string(), path.to_string()))
}

/// 从 HTML 链接中提取匹配模式的 href。
pub fn extract_links(html: &str, pattern: &str) -> Vec<String> {
    let mut out = Vec::new();
    for m in html.match_indices("href=\"") {
        let start = m.0 + 6;
        let end = match html[start..].find('"') {
            Some(e) => start + e,
            None => continue,
        };
        let href = &html[start..end];
        if href.contains(pattern) && !out.iter().any(|x: &String| x == href) {
            out.push(href.to_string());
        }
    }
    out
}

/// 对候选 URL 做百分号编码（维基文库篇名含中文与 `/`）。
pub fn encode_path(path: &str) -> String {
    let mut out = String::new();
    for b in path.as_bytes() {
        let c = *b as char;
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~' | '/') {
            out.push(c);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn robots_star_group_blocks_api_path() {
        let robots = "User-agent: *\nDisallow: /w/\nDisallow: /api/\nDisallow: /trap/\n";
        let rules = parse_robots(robots);
        assert!(!path_allowed(&rules, "/w/api.php"), "/w/api.php 必须被禁");
        assert!(!path_allowed(&rules, "/api/rest_v1/"), "/api/ 必须被禁");
        assert!(path_allowed(&rules, "/wiki/史記/卷068"), "/wiki/ 普通文章页应允许");
    }

    #[test]
    fn robots_merges_multiple_star_groups() {
        // 维基文库真实 robots 有两段 `User-agent: *`，都要生效。
        let robots = "User-agent: *\nDisallow: /w/\n\nUser-agent: *\nDisallow: /wiki/Special:Random\n";
        let rules = parse_robots(robots);
        assert!(!path_allowed(&rules, "/w/api.php"));
        assert!(!path_allowed(&rules, "/wiki/Special:Random"));
        assert!(path_allowed(&rules, "/wiki/史記"));
    }

    #[test]
    fn robots_allow_overrides_at_same_length() {
        let rules = vec![
            ("disallow".to_string(), "/w/".to_string()),
            ("allow".to_string(), "/w/".to_string()),
        ];
        assert!(path_allowed(&rules, "/w/"));
    }

    #[test]
    fn robots_longest_match_wins() {
        let rules = vec![
            ("disallow".to_string(), "/w/".to_string()),
            ("allow".to_string(), "/w/api.php?action=mobileview&".to_string()),
        ];
        assert!(path_allowed(&rules, "/w/api.php?action=mobileview&x=1"));
        assert!(!path_allowed(&rules, "/w/api.php"));
    }

    #[test]
    fn empty_disallow_means_allow_all() {
        let rules = vec![("disallow".to_string(), String::new())];
        assert!(path_allowed(&rules, "/anything"));
    }

    #[test]
    fn wikisource_extraction_finds_body_text() {
        let html = r#"<html><head><title>史記/卷068 - 维基文库</title></head><body>
        <div class="mw-content-ltr mw-parser-output"><p>公孫鞅者，衛之諸庶孽公子也。</p>
        <p>甘龍曰：「夫仁者不憂。」</p></div>
        <div class="printfooter">此页面最后编辑于2026年9月3日</div></body></html>"#;
        let (text, title, anchors) = extract_text(html, "wikisource");
        assert!(text.contains("公孫鞅者"));
        assert!(text.contains("甘龍"));
        assert!(!text.contains("此页面最后编辑于"), "页脚注释应被排除");
        assert!(title.contains("史記"));
        // 段落锚点必须存在且可定位（口径 §4 要求给出章节定位）。
        assert_eq!(anchors.len(), 2, "维基文库正文应切出 2 个段落");
        assert_eq!(anchors[0].id, "第1段");
        assert!(anchors[1].text.contains("甘龍"));
    }

    #[test]
    fn ctext_extraction_excludes_english_translation() {
        let html = r#"<table>
        <tr id="n7614"><td align="right" class="ctext opt">1</td><td class="ctext">
        <div id="comm7614"></div>公孫鞅者，衛之諸庶孽公子也。</td></tr>
        <tr><td class="etext opt"></td><td class="etext">Gongsun Yang was a prince.</td></tr>
        <tr id="n7615"><td class="ctext">甘龍曰：「夫仁者不憂。」</td></tr>
        </table>"#;
        let (text, _, anchors) = extract_text(html, "ctext");
        assert!(text.contains("公孫鞅者"));
        assert!(text.contains("甘龍"));
        assert!(!text.contains("Gongsun Yang"), "英文译文必须排除");
        // ctext 段落锚点 id 必须原样保留（跨版本比对靠它）。
        assert_eq!(anchors.len(), 2);
        assert_eq!(anchors[0].id, "n7614");
        assert_eq!(anchors[1].id, "n7615");
    }

    #[test]
    fn entity_decoding_works() {
        assert_eq!(decode_entities("&amp;"), "&");
        assert_eq!(decode_entities("&lt;a&gt;"), "<a>");
        assert_eq!(decode_entities("&#12354;"), "あ");
        assert_eq!(decode_entities("&#x4E2D;"), "中");
        // 未登记的实体必须原样保留，不得吞掉。
        assert_eq!(decode_entities("&unknownentity;"), "&unknownentity;");
    }

    #[test]
    fn split_url_extracts_host_and_path() {
        let (h, p) = split_url("https://zh.wikisource.org/wiki/史記/卷068").unwrap();
        assert_eq!(h, "zh.wikisource.org");
        assert!(p.starts_with("/wiki/"));
        assert!(split_url("not a url").is_none());
    }

    #[test]
    fn encode_path_keeps_ascii_and_escapes_cjk() {
        assert_eq!(encode_path("/wiki/史記"), "/wiki/%E5%8F%B2%E8%A8%98");
        assert_eq!(encode_path("/a-b_c.d~e"), "/a-b_c.d~e");
    }

    #[test]
    fn sha256_is_stable_and_64_hex() {
        let h = sha256_hex("公孫鞅");
        assert_eq!(h.len(), 64);
        assert_eq!(h, sha256_hex("公孫鞅"));
        assert_ne!(h, sha256_hex("公孫鞄"));
    }

    #[test]
    fn extract_links_collects_unique_hrefs() {
        let html = r#"<a href="/wiki/史記/卷068">A</a><a href="/wiki/史記/卷068">B</a><a href="/other">C</a>"#;
        let links = extract_links(html, "/wiki/史記");
        assert_eq!(links.len(), 1);
    }
}

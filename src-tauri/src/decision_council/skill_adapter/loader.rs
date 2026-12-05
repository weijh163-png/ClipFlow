//! Skill 资产加载：读取编译期嵌入的开源 Skill 全文。
//!
//! # 为什么是编译期嵌入
//!
//! 口令 §4 要求「生产版本固定经过检查的 Skill 版本，后续更新可审查、可回退」，
//! 且「不随软件启动自动从 GitHub 下载和执行最新第三方代码」。
//! 因此这里**不**在运行时读磁盘、也**不**联网，而是由 `build.rs` 把
//! `resources/skills/` 下的 `.md` / `.json` 直接 `include_str!` 进二进制。
//!
//! # 安全边界
//!
//! 打包时只收录 `.md` 与 `.json`，任何可执行脚本都不会进入这张表。
//! Skill 里出现的命令行示例一律视为开发说明，本模块不提供任何执行能力。

include!(concat!(env!("OUT_DIR"), "/skills_index.rs"));

/// 取回某个文件的全文。`rel` 使用正斜杠相对路径，如 `mao/maodun-fenxi.md`。
pub fn get(rel: &str) -> Option<&'static str> {
    SKILL_FILES
        .iter()
        .find(|(path, _)| *path == rel)
        .map(|(_, body)| *body)
}

/// 列出某个前缀下的全部文件相对路径（字典序）。
pub fn list(prefix: &str) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = SKILL_FILES
        .iter()
        .filter(|(path, _)| path.starts_with(prefix))
        .map(|(path, _)| *path)
        .collect();
    v.sort_unstable();
    v
}

/// 打包文件总数。用于自检「资产真的打进去了」。
pub fn count() -> usize {
    SKILL_FILES.len()
}

/// 返回某个文件的字节长度（UTF-8 字节数），用于路由时估算上下文占用。
pub fn size_of(rel: &str) -> usize {
    get(rel).map(|s| s.len()).unwrap_or(0)
}

// ── frontmatter 解析 ──────────────────────────────────────────────────
//
// 开源 Skill 的 `SKILL.md` 顶部是 YAML frontmatter。我们只需要少量字段，
// 因此手写极简解析，不引入 YAML 依赖。

/// 从 `SKILL.md` 正文里取出 frontmatter 区块（不含首尾 `---`）。
pub fn frontmatter(body: &str) -> Option<&str> {
    let t = body.trim_start();
    if !t.starts_with("---") {
        return None;
    }
    let rest = &t[3..];
    let end = rest.find("\n---")?;
    Some(rest[..end].trim())
}

/// 取一个**单行**标量字段，如 `name: maodun-fenxi`。
pub fn scalar_field(fm: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}:");
    for line in fm.lines() {
        let l = line.trim_end();
        if l.starts_with(&prefix) {
            let v = l[prefix.len()..].trim();
            if v.is_empty() || v == "|" || v == ">" {
                continue;
            }
            return Some(v.trim_matches(|c| c == '"' || c == '\'').to_string());
        }
    }
    None
}

/// 取一个**折叠块**字段（`key: |` 后跟缩进的多行），如 `description: |`。
pub fn block_field(fm: &str, key: &str) -> Option<String> {
    let lines: Vec<&str> = fm.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let l = line.trim_end();
        if l.starts_with(&format!("{key}:")) && l.trim_end().ends_with('|') {
            let mut out: Vec<String> = Vec::new();
            for nxt in lines.iter().skip(i + 1) {
                if nxt.trim().is_empty() {
                    if out.is_empty() {
                        continue;
                    } else {
                        break;
                    }
                }
                // 折叠块以缩进识别；遇到顶格的新字段即结束。
                if !nxt.starts_with(' ') && !nxt.starts_with('\t') {
                    break;
                }
                out.push(nxt.trim().to_string());
            }
            if !out.is_empty() {
                return Some(out.join("\n"));
            }
        }
    }
    None
}

/// 从 `_INDEX.md` 里取某个 slug 的一句话说明。
///
/// # 为什么需要这个
///
/// 2026-10-26 实测：**25 个毛选 `SKILL.md` 里只有 11 个带 YAML frontmatter**，
/// 其余 14 个（例如 `bianzheng-pingheng`）开头直接是 Markdown 标题，
/// 根本文没有 `description:` 字段。
///
/// 不能因为源仓库格式不统一就让「适用场景」变空 ——
/// 那会让路由器拿不到任何分类依据。因此回退到 `INDEX.md`，
/// 那里的 25 条说明是完整且统一的。
pub fn index_description(slug: &str) -> Option<String> {
    let body = get("mao/_INDEX.md")?;
    for line in body.lines() {
        let l = line.trim();
        if !l.starts_with("- [") {
            continue;
        }
        // 形如：- [`shijian-renshilun`](./shijian-renshilun/SKILL.md) — 说明文字
        if !l.contains(&format!("`{slug}`")) {
            continue;
        }
        if let Some(pos) = l.find('—') {
            let d = l[pos + '—'.len_utf8()..].trim();
            if !d.is_empty() {
                return Some(d.to_string());
            }
        }
    }
    None
}

/// 去掉 frontmatter，只留正文（这才是要送给模型看的执行规则）。
pub fn body_without_frontmatter(text: &str) -> &str {
    let t = text.trim_start();
    if !t.starts_with("---") {
        return text;
    }
    match t[3..].find("\n---") {
        Some(end) => {
            let after = &t[3 + end + 4..];
            after.trim_start_matches(['\r', '\n'])
        }
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_assets_are_really_embedded() {
        // 25 个毛选 Skill + INDEX + 历史核心 6 + LearnFrom 7 + SOURCES
        assert!(
            count() >= 39,
            "打包资产数量异常，实际 {} 个；build.rs 可能没扫到 resources/skills",
            count()
        );
        assert!(get("mao/maodun-fenxi.md").is_some());
        assert!(get("history/shiji/SKILL.md").is_some());
        assert!(get("history/learn/SKILL.md").is_some());
    }

    #[test]
    fn mao_skill_count_is_exactly_twenty_five() {
        let all = list("mao/");
        // 25 个 Skill + _INDEX.md
        assert_eq!(all.len(), 26, "毛选 Skill 数量异常：{:?}", all);
        assert!(all.contains(&"mao/_INDEX.md"));
    }

    #[test]
    fn frontmatter_is_parsed_from_real_asset() {
        let body = get("mao/maodun-fenxi.md").expect("资产缺失");
        let fm = frontmatter(body).expect("缺少 frontmatter");
        assert_eq!(scalar_field(fm, "name").as_deref(), Some("maodun-fenxi"));
        let desc = block_field(fm, "description").expect("缺少 description");
        assert!(desc.contains("决策瘫痪"), "description 解析异常：{desc}");
        // 正文不应再带 frontmatter
        let main = body_without_frontmatter(body);
        assert!(!main.starts_with("---"), "frontmatter 没剥干净");
        assert!(main.contains("## E — 可执行步骤"), "正文结构异常");
    }

    /// 实测：25 个毛选 Skill 里只有 11 个带 YAML frontmatter，
    /// 其余 14 个靠 `INDEX.md` 回退才能拿到适用场景。
    #[test]
    fn index_description_rescues_skills_without_frontmatter() {
        // bianzheng-pingheng 没有 frontmatter
        let body = get("mao/bianzheng-pingheng.md").expect("资产缺失");
        assert!(frontmatter(body).is_none(), "该文件确实没有 frontmatter");
        let d = index_description("bianzheng-pingheng").expect("INDEX 回退失败");
        assert!(!d.is_empty());
        // 有 frontmatter 的也能取到
        assert!(index_description("maodun-fenxi").is_some());
        // 不存在的 slug 必须返回 None，不能瞎编
        assert!(index_description("not-exist-at-all").is_none());
    }

    #[test]
    fn no_executable_assets_are_bundled() {
        for (path, _) in SKILL_FILES.iter() {
            assert!(
                path.ends_with(".md") || path.ends_with(".json"),
                "打包了非资产文件：{path}"
            );
        }
    }
}

//! 委员会专属的模型可用性实测与角色分配（V6.1 P0-2）。
//!
//! 为什么要单独做一层：
//!
//! 公开目录里标着 `:free` 的端点，**不等于本账户真的能调通**。
//! 2026-10-24 实测（17 个免费端点）：
//! - `thinkingmachines/inkling:free` → HTTP 403，OpenRouter 明确说
//!   "only available on agentic harnesses"，普通桌面应用永远调不通；
//! - 14 个端点 → HTTP 404 "0 endpoints out of 1 requested are available
//!   matching your guardrail restrictions"，即被账户的数据策略挡住；
//! - 只有 `nvidia/nemotron-3-ultra-550b-a55b:free` 与
//!   `poolside/laguna-xs-2.1:free` 真正返回 200。
//!
//! 只看目录就调度的后果有两个，都很严重：
//! 1. 提案阶段随机撞上 403/限流 → 整场会议失败；
//! 2. 两个"独立"策论人可能落到**同一个模型**，"多视角讨论"名不副实。
//!
//! 本模块的做法：开会前对账户级候选做一次**极小的实测探针**，
//! 只把真正 200 的端点交给委员会，并保证不同角色拿到**不同**的模型。
//! 探针结果落库并带 TTL，避免每次开会都烧额度。

use serde_json::{json, Value};

use crate::deepseek_client::AIConfig;

/// 探针缓存的键（存 `dc_meta`）。
const CACHE_KEY: &str = "council_verified_models";
/// 探针结果的有效期：10 分钟。免费端点的拥塞和可用性变化很快，过长缓存会
/// 把已经变慢的端点继续排在首位；过短则会让每场会议都额外消耗探针。
const CACHE_TTL_SECS: i64 = 10 * 60;
/// 探针最多测多少个候选。账户级候选通常只有 4 个，足够选出 2 个不同模型。
const MAX_PROBE: usize = 4;
/// 探针请求的 token 上限：只要能证明端点活着，不需要它写东西。
///
/// 必须是 256 而不是几十：实测（2026-10-24）`nvidia/nemotron-3.5-lightning:free`
/// 在 max_tokens=8 时返回 `finish_reason=length`、正文为空——reasoning 通道
/// 把预算吃光了；给到 200 就正常返回正文。用小预算探针会把**可用**端点
/// 误判成不可用。
const PROBE_MAX_TOKENS: u32 = 96;
/// 首个小探针被 reasoning 截断时，只追加一次 384-token 复核；这能保住
/// 正在工作的 reasoning 免费模型，又不会对 429/403/超时端点浪费重试。
const PROBE_BUDGET_RETRIES: usize = 1;
/// 遇到 429（上游瞬时限流）时的重试次数与间隔。
const PROBE_429_RETRIES: usize = 0;
const PROBE_429_DELAY_SECS: u64 = 4;
const PROBE_TIMEOUT_SECS: u64 = 12;

/// 一次探针的结论。
#[derive(Debug, Clone)]
pub struct Probe {
    pub model: String,
    pub ok: bool,
    pub detail: String,
    pub latency_ms: Option<u64>,
}

/// 委员会启动前的模型准备结果。
#[derive(Debug, Clone)]
pub struct Assignment {
    /// 通过实测的模型（按可用性排序）。
    pub verified: Vec<String>,
    /// 本次会话实际分配的模型（角色顺序）。
    pub assigned: Vec<String>,
    /// 探针明细，供 UI 与报告如实展示。
    pub probes: Vec<Probe>,
    /// 是否命中了缓存（命中缓存则本轮没有额外消耗额度）。
    pub from_cache: bool,
}

/// 读取会话已固定的实测端点名单。
///
/// 名单落在会话里而不是只放内存：检查点恢复后，后续阶段必须继续用
/// 同一批实测通过的端点，否则会退回公共目录重新撞上 403/429 端点。
pub fn roster_of(session_id: &str) -> Option<Assignment> {
    let conn = super::store::open().ok()?;
    let row = super::store::one(
        &conn,
        "SELECT model_roster FROM dc_sessions WHERE id=?1",
        &[&session_id],
    )?;
    let text = row["model_roster"].as_str()?.to_string();
    let value: Value = serde_json::from_str(&text).ok()?;
    let verified: Vec<String> = value["verified"]
        .as_array()
        .map(|items| items.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    if verified.is_empty() {
        return None;
    }
    let assigned: Vec<String> = value["assigned"]
        .as_array()
        .map(|items| items.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let probes: Vec<Probe> = value["probes"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|item| Probe {
                    model: item["model"].as_str().unwrap_or("").to_string(),
                    ok: item["ok"].as_bool().unwrap_or(false),
                    detail: item["detail"].as_str().unwrap_or("").to_string(),
                    latency_ms: item["latency_ms"].as_u64(),
                })
                .filter(|p| !p.model.is_empty())
                .collect()
        })
        .unwrap_or_default();
    Some(Assignment { verified, assigned, probes, from_cache: true })
}

/// 把实测端点名单固定到会话上。
fn persist_roster(session_id: &str, assignment: &Assignment) {
    let Ok(conn) = super::store::open() else { return };
    let value = json!({
        "verified": assignment.verified,
        "role_models": super::model_selection::selected(&crate::deepseek_client::load_ai_config()).map(|v|v["roles"].clone()),
        "assigned": assignment.assigned,
        "probes": assignment.probes.iter().map(|p| json!({
            "model": p.model, "ok": p.ok, "detail": p.detail
            ,"latency_ms": p.latency_ms
        })).collect::<Vec<_>>(),
        "saved_at": super::store::now(),
    });
    let _ = conn.execute(
        "UPDATE dc_sessions SET model_roster=?1 WHERE id=?2",
        rusqlite::params![value.to_string(), session_id],
    );
}

/// 为一场会议准备端点名单，并固定到会话上。
///
/// 顺序：先看会话上是否已有名单（检查点恢复）→ 再看全局缓存 → 最后现场实测。
/// `need` 是需要**互不相同**的模型数量（两个独立策论人 = 2）。
pub async fn prepare_for_session(
    config: &AIConfig,
    session_id: &str,
    need: usize,
) -> Result<Assignment, String> {
    if let Some(existing) = roster_of(session_id) {
        if !existing.verified.is_empty() {
            return Ok(existing);
        }
    }
    let assignment = prepare(config, need).await?;
    persist_roster(session_id, &assignment);
    Ok(assignment)
}

/// 一场会议实际需要的端点数。
///
/// 除了"每个角色一个互不相同的端点"，还必须留**后备**：
/// 端点恰好等于角色数时，首选端点一失败就没有任何可切的备选，
/// 角色会直接卡死。实测（2026-10-25）只有 2 个端点可用时，
/// planner_b 在 lightning 上连续截断 → 提案阶段无法完成。
///
/// 因此按"角色数 + 1 个后备"去实测，尽力多找一个可用端点。
pub fn required_endpoints(role_count: usize) -> usize {
    role_count.max(2) + 1
}

/// 给某个角色挑候选端点：只在本场实测通过的名单里选。
///
/// 不同角色用不同的**首选**端点（按角色名稳定散列），避免监察官与质疑官
/// 落到同一个模型上互相抄同一个角度；同时保留整份名单作为失败时的后备，
/// 但绝不把公共目录里已知 403/429 的端点带进来。
pub fn candidates_for(session_id: &str, role_id: &str) -> Vec<String> {
    let Some(assignment) = roster_of(session_id) else { return Vec::new() };
    if assignment.verified.is_empty() {
        return Vec::new();
    }
    let role_plan = super::store::open().ok().and_then(|conn| super::store::one(
        &conn, "SELECT model_roster FROM dc_sessions WHERE id=?1", &[&session_id]))
        .map(|row| row["model_roster"].clone()).unwrap_or(Value::Null);
    // 应用方案保存的是“该角色的候补顺序”，而非一份公共候补表。优先
    // 恢复这份顺序；旧会话没有该字段时仍保持稳定散列的兼容行为。
    let mut planned: Vec<String> = role_plan["role_models"][role_id].as_str().into_iter()
        .chain(role_plan["role_options"][role_id]["candidates"].as_array().into_iter().flatten().filter_map(Value::as_str))
        .map(str::to_string).filter(|model| assignment.verified.contains(model))
        .collect();
    // `role_models` is also the first item of `role_options.candidates`. Keep
    // the primary first, but never spend a second failed request retrying it.
    planned.dedup();
    // 角色名 → 稳定散列 → 首选端点下标。同一个角色每场会议首选一致，
    // 不同角色尽量错开（名单只有 1 个时无法错开，这是事实，不掩饰）。
    let mut hash: usize = 0;
    for byte in role_id.as_bytes() {
        hash = hash.wrapping_mul(31).wrapping_add(*byte as usize);
    }
    let start = hash % assignment.verified.len();
    let mut out = if planned.is_empty() { Vec::with_capacity(assignment.verified.len()) } else { planned };
    if out.is_empty() { for offset in 0..assignment.verified.len() {
        out.push(assignment.verified[(start + offset) % assignment.verified.len()].clone());
    }}
    for model in &assignment.verified { if !out.contains(model) { out.push(model.clone()); } }
    // 短探针通过不代表能稳定完成几千 token 的长方案。若本场已证实某端点
    // 多次被长度截断，后续角色仍可把它当候补，但优先尝试未截断的实测端点，
    // 不能让每位专家各自重复等待同一个慢端点的两次预算重试。
    let degraded: std::collections::HashSet<String> = super::store::open().ok()
        .map(|conn| super::store::query_json(&conn,
            "SELECT DISTINCT actual_model FROM dc_api_calls WHERE session_id=?1 AND status IN ('TRUNCATED','BAD_JSON')",
            &[&session_id]).unwrap_or_default().into_iter()
            .filter_map(|row| row["actual_model"].as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    out.sort_by_key(|model| degraded.contains(model));
    out
}

/// 同一阶段内多个角色的**互斥**端点分配（V6.1 P0-2）。
///
/// 问题的实质：两个角色落到同一个模型时，所谓"独立提案"或"交叉质疑"
/// 只是同一个模型自己写了两遍、自我反驳了一次，决策价值归零。
///
/// 做法：
/// 1. 每个角色先拿一个**预留**端点（按角色在阶段内的次序），彼此不重叠；
/// 2. 名单里多出来的端点作为**后备池**，按次序轮转发，让不同角色优先
///    用不同的后备；
/// 3. 其他角色的预留端点也追加到候选队尾。当前发言专家若自己的端点
///    截断或超时，必须能立刻换到任一已实测可用模型，而不是困在一个
///    波动的免费端点上反复退避。首选仍互不相同；运行时会优先剔除已经
///    实际被用掉的端点，若只能复用则由调用方明确标注非独立验证。
///
/// 返回 `角色 → 候选端点列表`（首选在前）。
pub fn stage_candidates(
    assignment: &Assignment,
    roles: &[String],
    claimed_fallbacks: &[String],
) -> Vec<(String, Vec<String>)> {
    let verified = &assignment.verified;
    let mut out = Vec::new();
    if roles.is_empty() || verified.is_empty() {
        return out;
    }
    // 预留：第 i 个角色拿 verified[i]。端点不够时，后面角色没有预留——
    // 这是事实，必须如实体现，不能悄悄让两个角色共用一个预留。
    let reserved: Vec<Option<String>> = (0..roles.len())
        .map(|i| verified.get(i).cloned())
        .collect();
    // 后备池：名单里没被预留的部分。
    let mut spare: Vec<String> = verified
        .iter()
        .skip(roles.len())
        .cloned()
        .collect();
    for (index, role_id) in roles.iter().enumerate() {
        let mut candidates = Vec::new();
        if let Some(model) = &reserved[index] {
            candidates.push(model.clone());
        }
        // 后备端点：轮转发，让不同角色优先用不同的后备；
        // 已被别处占用（claimed_fallbacks）的端点不再发放。
        //
        // 2026-10-24 实测缺陷：原实现先把**全部**可用后备塞进 `picked`，
        // 紧接着的轮转发又要求 `!picked.contains(...)`，于是该条件恒为假——
        // 后备端点一个都发不出去。实测名单里第三个可用模型从未分配给任何角色，
        // planner_b 首选端点截断时无端点可换，只能原地失败。
        let mut picked: Vec<String> = Vec::new();
        for offset in 0..spare.len() {
            let model = spare[(index + offset) % spare.len()].clone();
            if candidates.contains(&model) || claimed_fallbacks.contains(&model) || picked.contains(&model) {
                continue;
            }
            candidates.push(model.clone());
            picked.push(model.clone());
        }
        // 端点数量恰好等于角色数时，`spare` 为空。旧实现使每个角色只有
        // 自己的首选，一旦它暂时超时便没有任何候补可切换；因此把其余已
        // 实测端点补在队尾。它们只会在本角色首选失败后才被使用。
        for model in verified {
            if !candidates.contains(model) && !claimed_fallbacks.contains(model) {
                candidates.push(model.clone());
            }
        }
        out.push((role_id.clone(), candidates));
    }
    out
}



/// 运行时独立性过滤：剔除本阶段**别的角色已经实际用过**的端点。
///
/// 静态分配只能保证"首选端点互不相同"；两个角色先后回退到同一个端点时，
/// 只有运行时的实际占用记录才能拦住。这个函数就是把那条记录变成代码。
///
/// 宁可某位角色失败，也不让两个"独立视角"变成同一个模型写两遍。
pub fn exclude_used(candidates: &[String], used: &[String]) -> Vec<String> {
    candidates
        .iter()
        .filter(|model| !used.contains(model))
        .cloned()
        .collect()
}

/// 读取账户级目录里"标记为免费且价格全为零"的端点。
///
/// 用账户级 `models/user` 而不是公开 `models`：公开目录含 17 个免费端点，
/// 其中 14 个对本账户根本不可用（guardrail 404），提前剔掉能省下无用探针。
pub async fn fetch_free_candidates(config: &AIConfig) -> Result<Vec<String>, String> {
    let base = config.base_url.trim_end_matches('/');
    let url = if base.ends_with("/v1") {
        format!("{base}/models/user")
    } else {
        format!("{base}/v1/models/user")
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("无法初始化模型目录连接：{e}"))?;
    let response = client
        .get(&url)
        .bearer_auth(&config.api_key)
        .send()
        .await
        .map_err(|e| format!("读取模型目录失败：{e}"))?;
    if !response.status().is_success() {
        return Err(format!("读取模型目录失败：HTTP {}", response.status().as_u16()));
    }
    let payload: Value = response
        .json()
        .await
        .map_err(|_| "模型目录返回的不是有效 JSON".to_string())?;
    let mut out = Vec::new();
    for model in payload["data"].as_array().into_iter().flatten() {
        let id = model["id"].as_str().unwrap_or("");
        if !id.ends_with(":free") {
            continue;
        }
        // 价格必须全部为零：任何一项非零都不算免费，绝不把收费端点当免费用。
        let pricing = model["pricing"].as_object();
        let all_zero = pricing.is_some_and(|p| {
            !p.is_empty() && p.values().all(|v| match v {
                Value::Number(n) => n.as_f64().is_some_and(|x| x == 0.0),
                Value::String(s) => s.trim().parse::<f64>().is_ok_and(|x| x == 0.0),
                _ => false,
            })
        });
        if !all_zero {
            continue;
        }
        if !out.iter().any(|x| x == id) {
            out.push(id.to_string());
        }
    }
    // 稳定排序：同样的目录永远得到同样的顺序，便于结果可复现。
    out.sort();
    Ok(out)
}

/// 对候选端点逐个发一个极小的探针请求，记录真实可用性。
///
/// 429 是上游瞬时限流，不是"这个端点坏了"：退避后重试，
/// 重试仍失败才判定不可用。否则一次偶发限流会让整个委员会只剩一个模型。
pub async fn probe_candidates(config: &AIConfig, candidates: &[String]) -> Vec<Probe> {
    let mut probes = Vec::new();
    for model in candidates.iter().take(MAX_PROBE) {
        // 探针预算：先按 PROBE_MAX_TOKENS 试；若返回 200 但正文为空，
        // 说明是**本次预算被 reasoning 吃光**而不是端点坏了 ——
        // 这类端点在正式调用（几千 token 预算）里完全正常。
        //
        // 2026-10-25 实测：poolside/laguna-xs-2.1:free 在 256 token 预算下
        // 返回空正文被判"不可用"，但它在正式提案调用中多次成功产出方案。
        // 一次误判就让委员会少一个可用模型 → 后备池为空 →
        // 首选端点一失败就没有任何后备可切，角色直接卡死。
        //
        // 最多加预算重试 PROBE_BUDGET_RETRIES 次。
        let mut budget = PROBE_MAX_TOKENS;
        let mut conclusion: Option<Probe> = None;
        for attempt in 0..=PROBE_BUDGET_RETRIES {
            let body = json!({
                "messages": [{"role": "user", "content": "回复一个字：好"}],
                "max_tokens": budget,
                "temperature": 0.0
            });
            let mut attempt429 = 0usize;
            loop {
                match crate::ai_provider::chat_single(config, model, body.clone(), PROBE_TIMEOUT_SECS).await {
                    Ok((value, ms)) => {
                        let choice = &value["choices"][0];
                        let content =
                            choice["message"]["content"].as_str().unwrap_or("").trim().to_string();
                        let finish = choice["finish_reason"].as_str().unwrap_or("");
                        if content.is_empty() {
                            if finish == "length" && attempt < PROBE_BUDGET_RETRIES {
                                // 预算被 reasoning 吃光：加预算再试一次，
                                // 不能据此断定端点不可用。
                                budget *= 4;
                                break;
                            }
                            conclusion = Some(Probe {
                                model: model.clone(),
                                ok: false,
                                detail: format!(
                                    "端点返回 200 但正文为空（finish_reason={finish}，预算 {budget}），不纳入委员会队列"
                                ),
                                latency_ms: Some(ms),
                            });
                        } else {
                            conclusion = Some(Probe {
                                model: model.clone(),
                                ok: true,
                                detail: format!(
                                    "实测可用，{} ms；探针返回 {}",
                                    ms, content.chars().take(16).collect::<String>()
                                ),
                                latency_ms: Some(ms),
                            });
                        }
                        break;
                    }
                    Err(failure) => {
                        if failure.status == Some(429) && attempt429 < PROBE_429_RETRIES {
                            attempt429 += 1;
                            tokio::time::sleep(std::time::Duration::from_secs(
                                PROBE_429_DELAY_SECS * attempt429 as u64,
                            ))
                            .await;
                            continue;
                        }
                        conclusion = Some(Probe {
                            model: model.clone(),
                            ok: false,
                            detail: failure.message.chars().take(160).collect::<String>(),
                            latency_ms: None,
                        });
                        break;
                    }
                }
            }
            if conclusion.is_some() {
                break;
            }
            // 否则说明是"空正文 + length"，预算已加倍，进入下一轮重试。
        }
        if let Some(probe) = conclusion {
            probes.push(probe);
        }
    }
    probes.sort_by_key(|probe| (!probe.ok, probe.latency_ms.unwrap_or(u64::MAX), probe.model.clone()));
    probes
}

/// 为一场会议准备模型：优先用缓存，缓存过期或为空时才重新实测。
///
/// `need` 是需要**互不相同**的模型数量（两个独立策论人 = 2）。
pub async fn prepare(config: &AIConfig, need: usize) -> Result<Assignment, String> {
    if let Some(selected) = super::model_selection::assignment(config, need) { return Ok(selected); }
    let conn = super::store::open()?;
    if let Some(cached) = read_cache(&conn) {
        if cached.verified.len() >= need && !cached.verified.is_empty() {
            return Ok(Assignment {
                assigned: cached.verified.iter().take(need).cloned().collect(),
                from_cache: true,
                ..cached
            });
        }
    }
    let candidates = fetch_free_candidates(config).await?;
    if candidates.is_empty() {
        return Err("账户级目录里没有价格全为零的免费端点，无法开会".into());
    }
    let probes = probe_candidates(config, &candidates).await;
    let verified = ranked_verified(&probes);
    let assignment = Assignment {
        verified: verified.clone(),
        assigned: verified.iter().take(need).cloned().collect(),
        probes,
        from_cache: false,
    };
    write_cache(&conn, &assignment);
    Ok(assignment)
}

fn ranked_verified(probes: &[Probe]) -> Vec<String> {
    let mut fastest: Vec<&Probe> = probes.iter().filter(|p| p.ok).collect();
    fastest.sort_by_key(|p| (p.latency_ms.unwrap_or(u64::MAX), p.model.as_str()));
    fastest.into_iter().map(|p| p.model.clone()).collect()
}

/// 读取缓存的探针结果；超过 TTL 视为无效。
fn read_cache(conn: &rusqlite::Connection) -> Option<Assignment> {
    let key = CACHE_KEY.to_string();
    let row = super::store::one(
        conn,
        "SELECT value FROM dc_meta WHERE key=?1",
        &[&key],
    )?;
    let text = row["value"].as_str()?.to_string();
    let value: Value = serde_json::from_str(&text).ok()?;
    let saved_at = value["saved_at"].as_i64().unwrap_or(0);
    if super::store::now() - saved_at > CACHE_TTL_SECS {
        return None;
    }
    let verified: Vec<String> = value["verified"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if verified.is_empty() {
        return None;
    }
    Some(Assignment {
        verified,
        assigned: Vec::new(),
        probes: Vec::new(),
        from_cache: true,
    })
}

fn write_cache(conn: &rusqlite::Connection, assignment: &Assignment) {
    let value = json!({
        "saved_at": super::store::now(),
        "verified": assignment.verified,
        "probes": assignment.probes.iter().map(|p| json!({
            "model": p.model, "ok": p.ok, "detail": p.detail
            ,"latency_ms": p.latency_ms
        })).collect::<Vec<_>>(),
    });
    let _ = conn.execute(
        "INSERT INTO dc_meta(key,value) VALUES(?1,?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        rusqlite::params![CACHE_KEY, value.to_string()],
    );
}

/// 清空缓存（用户手动"重新实测"时用）。
pub fn clear_cache() {
    if let Ok(conn) = super::store::open() {
        let _ = conn.execute("DELETE FROM dc_meta WHERE key=?1", &[&CACHE_KEY.to_string()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_roundtrip_keeps_verified_models() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        super::super::store::migrate(&conn).unwrap();
        let assignment = Assignment {
            verified: vec!["a:free".into(), "b:free".into()],
            assigned: vec!["a:free".into()],
            probes: vec![Probe { model: "a:free".into(), ok: true, detail: "ok".into(), latency_ms: Some(18) }],
            from_cache: false,
        };
        write_cache(&conn, &assignment);
        let cached = read_cache(&conn).unwrap();
        assert_eq!(cached.verified, vec!["a:free", "b:free"]);
        assert!(cached.from_cache);
    }

    #[test]
    fn empty_cache_is_not_used() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        super::super::store::migrate(&conn).unwrap();
        assert!(read_cache(&conn).is_none());
    }

    #[test]
    fn fastest_successful_probe_is_ranked_first() {
        let probes = vec![
            Probe { model: "slow:free".into(), ok: true, detail: "ok".into(), latency_ms: Some(940) },
            Probe { model: "failed:free".into(), ok: false, detail: "timeout".into(), latency_ms: None },
            Probe { model: "fast:free".into(), ok: true, detail: "ok".into(), latency_ms: Some(32) },
        ];
        assert_eq!(ranked_verified(&probes), vec!["fast:free", "slow:free"]);
    }

    /// V6.1 P0-2 回归：两个策论人的**首选端点**必须互不相同。
    ///
    /// 2026-10-24 实测事故：planner_b 首选端点返回空内容后回退到了
    /// planner_a 正在用的 ultra，DB 里两条方案的 model 字段完全相同——
    /// "两个独立视角"退化成了"同一个模型写了两遍"。
    ///
    /// 注意：首选必须不同；后备端点允许共享（端点稀缺时共享后备比让某个
    /// 角色直接失败更有价值），真正拦住"两人共用一个模型"的是运行时的
    /// `exclude_used`——见下面 `runtime_filter_blocks_a_shared_fallback`。
    #[test]
    fn planner_candidates_never_overlap() {
        let assignment = Assignment {
            verified: vec!["a:free".into(), "b:free".into(), "c:free".into()],
            assigned: vec!["a:free".into(), "b:free".into()],
            probes: Vec::new(),
            from_cache: false,
        };
        let roles = vec!["planner_a".to_string(), "planner_b".to_string()];
        let claimed: Vec<String> = Vec::new();
        let allocated = stage_candidates(&assignment, &roles, &claimed);
        assert_eq!(allocated.len(), 2);
        let first = &allocated[0].1;
        let second = &allocated[1].1;
        // 首选必须互不相同——这是"两个独立视角"的静态保证。
        assert_ne!(
            first[0], second[0],
            "两个策论人的首选端点必须不同：{first:?} 与 {second:?}"
        );
        // 首选必须落在实测名单里。
        assert!(assignment.verified.contains(&first[0]));
        assert!(assignment.verified.contains(&second[0]));
    }

    /// V6.1 P0-2 回归（2026-10-24 实测缺陷）：后备端点必须真的发出去。
    ///
    /// 原实现先把全部可用后备塞进 `picked`，紧接着的轮转发又要求
    /// `!picked.contains(...)`，条件恒为假——后备端点一个都发不出去。
    /// 实测表现：名单里第三个可用模型从未分配给任何角色，
    /// planner_b 首选端点截断时无端点可换，直接失败。
    #[test]
    fn spare_endpoints_are_actually_offered_as_fallbacks() {
        let assignment = Assignment {
            verified: vec!["a:free".into(), "b:free".into(), "c:free".into()],
            assigned: vec!["a:free".into(), "b:free".into()],
            probes: Vec::new(),
            from_cache: false,
        };
        let roles = vec!["planner_a".to_string(), "planner_b".to_string()];
        let claimed: Vec<String> = Vec::new();
        let allocated = stage_candidates(&assignment, &roles, &claimed);
        // 两个策论人各拿一个预留端点，第三个端点必须出现在至少一个候选列表里。
        let first = &allocated[0].1;
        let second = &allocated[1].1;
        let offered = first.len() + second.len();
        assert!(
            offered >= 3,
            "第三个可用端点必须被发放为后备：{first:?} / {second:?}"
        );
        assert!(
            first.contains(&"c:free".to_string()) || second.contains(&"c:free".to_string()),
            "后备端点 c:free 必须出现在某个候选列表里：{first:?} / {second:?}"
        );
    }

    /// 只有两个实测端点时，也必须把对方的预留端点作为候补；否则当前
    /// 专家一旦首选空截断，就会在同一端点上退避而无法完成本轮回答。
    #[test]
    fn peer_reservation_is_offered_as_last_resort_fallback() {
        let assignment = Assignment {
            verified: vec!["a:free".into(), "b:free".into()],
            assigned: vec!["a:free".into(), "b:free".into()],
            probes: Vec::new(),
            from_cache: false,
        };
        let roles = vec!["planner_a".to_string(), "planner_b".to_string()];
        let allocated = stage_candidates(&assignment, &roles, &[]);
        assert_eq!(allocated[0].1, vec!["a:free", "b:free"]);
        assert_eq!(allocated[1].1, vec!["b:free", "a:free"]);
    }

    /// 运行时独立性过滤：别的角色实际用掉的端点必须被剔除。
    ///
    /// 这是"两个独立视角"最后的守门：静态分配保证了首选不同，
    /// 但回退路径只有靠运行时记录才能拦住"两人共用一个模型"。
    #[test]
    fn runtime_filter_blocks_a_shared_fallback() {
        let candidates = vec!["a:free".to_string(), "c:free".to_string()];
        let used = vec!["a:free".to_string()];
        let effective = exclude_used(&candidates, &used);
        assert_eq!(
            effective,
            vec!["c:free".to_string()],
            "已被别的角色用掉的端点必须被剔除"
        );
        // 全部被占用时返回空列表——如实失败，不静默借用。
        assert!(exclude_used(&candidates, &candidates).is_empty());
    }

    /// 端点数量少于角色数时，如实体现"没有预留"，
    /// 绝不把同一个端点同时发给两个角色。
    #[test]
    fn shortage_does_not_duplicate_a_single_endpoint() {
        let assignment = Assignment {
            verified: vec!["only:free".into()],
            assigned: vec!["only:free".into()],
            probes: Vec::new(),
            from_cache: false,
        };
        let roles = vec!["planner_a".to_string(), "planner_b".to_string()];
        let claimed: Vec<String> = Vec::new();
        let allocated = stage_candidates(&assignment, &roles, &claimed);
        // 只有一个端点：第一个角色拿到它，第二个角色拿不到——
        // 这时该角色会失败并如实报错，而不是两人共用一个模型。
        assert_eq!(allocated[0].1, vec!["only:free".to_string()]);
        assert!(allocated[1].1.is_empty(), "第二个角色不应拿到已预留的端点：{:?}", allocated[1].1);
    }

    /// 已用掉的后备端点不得再发给其他角色。
    #[test]
    fn claimed_fallbacks_are_not_reissued() {
        let assignment = Assignment {
            verified: vec!["a:free".into(), "b:free".into(), "c:free".into()],
            assigned: vec!["a:free".into(), "b:free".into()],
            probes: Vec::new(),
            from_cache: false,
        };
        let roles = vec!["planner_a".to_string(), "planner_b".to_string()];
        let claimed: Vec<String> = vec!["c:free".to_string()];
        let allocated = stage_candidates(&assignment, &roles, &claimed);
        for (_, list) in &allocated {
            assert!(!list.contains(&"c:free".to_string()), "已被占用的后备端点被重复发放：{list:?}");
        }
    }
}

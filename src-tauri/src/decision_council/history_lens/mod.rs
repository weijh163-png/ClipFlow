//! 历史抉择镜鉴（Historical Decision Lens）V6.2 —— 技能模块。
//!
//! 边界（口令 §0 / §5）：
//! - **只做加法**：不改写决策委员会既有阶段机，不新增顶层窗口。
//! - **历史视角不是现代证据**：历史类比只提供规律、盲点与风险提醒，
//!   绝不允许修改 `SOURCE_CHECKED` / `CALC_VERIFIED` 等现代证据核验状态。
//! - **不要求用户提供古籍**：候选由模型生成，原文由真实网页检索核验。
//! - **无联网能力时如实降级**：降级态只能标"待核验"，不得伪造引文/篇卷/链接。
//!
//! 模块划分：
//! - `intent`   历史视角意图判别（自动 / 开启 / 关闭）
//! - `schema`   历史案例卡结构化字段与落库
//! - `candidate`候选案例生成（模型）—— 产出即为"待核验"
//! - `sources`  真实网页检索与原文抓取适配器（含 robots / 限速 / 缓存）
//! - `verify`   原文逐字核验（片段哈希 / 繁简归一 / 双源冲突）
//! - `prompt`   历史决策研究员系统提示词
//! - `store`    `dc_hist_*` 表幂等迁移与读写

pub mod candidate;
pub mod intent;
pub mod library;
pub mod prompt;
pub mod report;
pub mod runtime;
pub mod schema;
pub mod sources;
pub mod store;
pub mod verify;

use serde_json::{json, Value};

/// 技能模式：自动 / 开启 / 关闭（口令 §2）。
pub const MODE_AUTO: &str = "auto";
pub const MODE_ON: &str = "on";
pub const MODE_OFF: &str = "off";

pub fn valid_mode(mode: &str) -> bool {
    matches!(mode, MODE_AUTO | MODE_ON | MODE_OFF)
}

/// 引文核验状态（口令 §3C / §4）。
///
/// 关键约束：`Verified` **只能**由真实抓取 + 逐字比对成功后写入，
/// 模型自己声称"已核验"不产生任何效果。
pub const VERIFY_VERIFIED: &str = "VERIFIED";
pub const VERIFY_PENDING: &str = "PENDING";
pub const VERIFY_NOT_FOUND: &str = "NOT_FOUND";
pub const VERIFY_DEGRADED: &str = "DEGRADED";

/// 技能在议题上的启用状态。
pub fn lens_state(session_id: &str) -> Result<Value, String> {
    let conn = store::open()?;
    intent::session_state(&conn, session_id)
}

/// 一键切换模式并返回新状态。
pub fn set_lens_mode(session_id: &str, mode: &str) -> Result<Value, String> {
    if !valid_mode(mode) {
        return Err(format!("历史镜鉴模式只能是 auto / on / off，收到：{mode}"));
    }
    let conn = store::open()?;
    intent::set_mode(&conn, session_id, mode)?;
    intent::session_state(&conn, session_id)
}

/// 列出该会话的历史案例卡。
pub fn list_cases(session_id: &str) -> Result<Value, String> {
    let conn = store::open()?;
    Ok(json!({ "cases": schema::list_for_session(&conn, session_id)? }))
}

/// 清除某会话的检索缓存（口径 §6「可清除能力」）。
pub fn clear_cache(session_id: Option<&str>) -> Result<Value, String> {
    let conn = store::open()?;
    let removed = store::clear_fetch_cache(&conn, session_id)?;
    Ok(json!({ "removed": removed }))
}

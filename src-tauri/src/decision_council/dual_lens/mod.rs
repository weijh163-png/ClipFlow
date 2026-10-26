//! 双镜鉴：毛选方法论镜鉴 + 历史抉择镜鉴，以及三种决策模式。
//!
//! 两个角色共用一套四轮审议流程，但**内部方法完全不同**：
//! - 毛选角色由 25 个开源方法论 Skill 驱动（按议题选 2—4 个）；
//! - 历史角色由史鉴核验 Skill + 局面分类沙盘推演 Skill 驱动。
//!
//! 二者必须真正独立、真正互相质疑，而不是各写一篇互不相干的文章。

pub mod modes;
pub mod orchestrator;
pub mod store;

pub use orchestrator::{run_dual_lens, DualLensResult, LensOutput};
pub use store::migrate_v4;

/// 供 `decision_council::store::migrate` 调用的入口。
pub fn migrate(conn: &rusqlite::Connection) -> Result<(), String> {
    migrate_v4(conn)?;
    // 同步一次 Skill 注册表，保证库里能看到实际启用了哪些 Skill。
    let _ = store::sync_skill_registry(conn);
    Ok(())
}

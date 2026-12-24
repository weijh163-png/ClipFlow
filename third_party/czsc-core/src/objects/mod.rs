//! Core data objects (FX / BI / ZS / RawBar / Freq / Mark / ...).
//!
//! 精简副本：仅保留价格结构核心对象，移除 Position / Event / Signal / Operate / State。

pub mod bar;
pub mod bi;
pub mod direction;
pub mod errors;
pub mod fake_bi;
pub mod freq;
pub mod fx;
pub mod mark;
pub mod zs;

#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

//! 格城模拟内核（零 IO 确定性状态机，tech-architecture §6）。
//!
//! 输入当前状态与本 Tick 的指令，输出新状态与变化集。全部规则在 `docs/sim-rules.md`，
//! 本 crate 只实现约束：唯一随机源 ChaCha8Rng、禁用 HashMap、整数分制货币、
//! 稳定遍历顺序、`compute_state_hash()`、内存序列化往返。任何 IO 都在壳层。

pub mod advisor;
pub mod alerts;
pub mod clock;
pub mod command;
pub mod demand;
pub mod finance;
pub mod game_data;
pub mod growth;
pub mod hash;
mod land_value;
pub mod map;
mod network;
pub mod pollution;
pub mod power;
pub mod preset_maps;
pub mod rng;
pub mod save;
pub mod state;
pub mod water;

pub use advisor::validate_advisor_highlight;
pub use alerts::{ConditionAlert, ConditionAlertKind};
pub use command::ROAD_BASIC_DEF_ID;
// 保持 0.0.0.1 冻结接口：骨架期坐标换算从 crate 根导出，拆分模块后在此重导出
pub use map::{coord_to_index, index_to_coord};
pub use state::*;

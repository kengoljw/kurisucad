//! kurisucad-core：数据模型与几何。
//!
//! 定义 Scene / Layer / Entity / Text / Sheet / Meta / Stats 内存模型，
//! 单位换算与坐标变换。v1 首轮仅骨架，字段随 kurisucad-scene 的 NDJSON 协议补齐。

pub mod model;
pub mod units;

pub use model::*;

//! `kurisucad-skp`：SketchUp `.skp` → `kurisucad_core::Scene` 二维线稿转换。
//!
//! 直接遍历 `SkpModel` 实例树（不走 openskp 的 `build_scene` 三角化），
//! 把边/圆弧/文字变换到世界坐标、转毫米、投影成二维。
//!
//! P0 阶段定位：线稿预览（不含材质/纹理/面填充），供 kurisucad 复用
//! 现有二维渲染/测量/图层/查找能力。

pub mod arc;
pub mod convert;
pub mod edge;
pub mod layer;
pub mod transform;
pub mod unit;

#[cfg(test)]
mod lib_tests;

pub use convert::{model_to_scene, skp_to_scene, SkpError, SkpOptions};
pub use unit::{Projection, INCH_TO_MM};

//! `kurisucad-mesh`：三维网格场景中间格式（MeshScene）与网格解析器入口。
//!
//! kurisucad-core::Scene 是二维 CAD 图纸模型，MeshScene 承担“三维模型 → 统一
//! 中间表示”的角色，与之并行存在，互不污染。
//!
//! 默认只编译数据定义（无解析器依赖）。启用 feature `gltf`/`obj`/`stl`/
//! `ply` 接入对应解析器；`all` 全开启。

pub mod scene;

pub use scene::{
    Bounds3, Material, Mesh, MeshError, MeshLayer, MeshMeta, MeshScene, Node, Primitive,
    PrimitiveMode, IDENTITY_MAT4,
};

pub use scene::{
    compute_world_bounds, layer_index, multiply_mat4, scale_mat4, transform_point, translation_mat4,
};
pub mod import;
pub use import::{import, FeaturesHint};

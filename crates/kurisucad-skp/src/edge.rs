//! 边 → `kurisucad_core` Line 实体。

use crate::convert::Ctx;
use crate::layer::resolve_layer_name;
use kurisucad_core::{Entity, EntityKind};
use openskp::{Definition, Edge};
use std::collections::HashMap;

/// 把一条边转换为 Line 实体并推入 `ctx`。
///
/// `edge_face_layer`：edge_id → 面图层名（由 convert 预建）。
pub(crate) fn emit_edge(
    e: &Edge,
    def: &Definition,
    matrix: &[f64; 13],
    inherited_layer: &str,
    edge_face_layer: &HashMap<openskp::EntityId, String>,
    ctx: &mut Ctx,
) {
    let model = ctx.model;
    let Some(v1) = def.vertices.get(&e.v1_id) else {
        return;
    };
    let Some(v2) = def.vertices.get(&e.v2_id) else {
        return;
    };
    // 端点重合（圆弧曲线的退化边等）跳过。
    if (v1.x - v2.x).abs() < 1e-12 && (v1.y - v2.y).abs() < 1e-12 && (v1.z - v2.z).abs() < 1e-12 {
        return;
    }

    // 图层解析：显式 → 面图层 → layer_id → 继承 → 默认。
    let face_layer = edge_face_layer.get(&e.id).map(|s| s.as_str()).unwrap_or("");
    let name = if !e.layer.is_empty() {
        e.layer.clone()
    } else if !face_layer.is_empty() {
        face_layer.to_string()
    } else {
        resolve_layer_name("", e.layer_id, inherited_layer, model)
    };
    let (idx, hidden) = ctx.layer_idx(&name);
    if ctx.opts.drop_hidden && hidden {
        return;
    }

    let p1 = ctx.to_2d([v1.x, v1.y, v1.z], matrix);
    let p2 = ctx.to_2d([v2.x, v2.y, v2.z], matrix);
    ctx.extend_bbox(p1);
    ctx.extend_bbox(p2);

    let handle = ctx.next_handle();
    ctx.entities.push(Entity {
        handle,
        layer: idx,
        color: None,
        linetype: None,
        lineweight: None,
        kind: EntityKind::Line { p1, p2 },
    });
}

//! 圆弧 → `kurisucad_core` Polyline（采样）。
//!
//! P0 线稿阶段统一把圆弧采样成折线：对任意朝向/非均匀缩放都正确，
//! 后续可升级为"平面平行投影面时发真正的 Arc/Circle"。

use crate::convert::Ctx;
use crate::layer::resolve_layer_name;
use kurisucad_core::{Entity, EntityKind};
use openskp::ArcCurve;
use std::f64::consts::PI;

/// 圆弧采样点数（整圆），部分弧按圆心角比例。
const FULL_CIRCLE_STEPS: usize = 72;

/// 把一条圆弧转换为 Polyline 实体并推入 `ctx`。
/// 圆弧本身无独立图层字段，继承当前容器图层 `inherited_layer`。
pub(crate) fn emit_arc(arc: &ArcCurve, matrix: &[f64; 13], inherited_layer: &str, ctx: &mut Ctx) {
    let r = arc.radius();
    if r <= 0.0 {
        return;
    }
    let two_pi = 2.0 * PI;
    let full = arc.is_full_circle();
    let sweep = if full {
        two_pi
    } else {
        let mut s = arc.end_angle - arc.start_angle;
        // 归一化到 (-2π, 2π)，保持方向。
        while s > two_pi {
            s -= two_pi;
        }
        while s < -two_pi {
            s += two_pi;
        }
        if s.abs() < 1e-12 {
            return;
        }
        s
    };

    let steps = if full {
        FULL_CIRCLE_STEPS
    } else {
        let deg = sweep.abs() * 180.0 / PI;
        (deg / 5.0).ceil().clamp(4.0, FULL_CIRCLE_STEPS as f64) as usize
    };

    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = if full {
            arc.start_angle + two_pi * (i as f64) / (steps as f64)
        } else {
            arc.start_angle + sweep * (i as f64) / (steps as f64)
        };
        let (c, s) = (t.cos(), t.sin());
        let local = [
            arc.center[0] + r * (arc.x_axis[0] * c + arc.y_axis[0] * s),
            arc.center[1] + r * (arc.x_axis[1] * c + arc.y_axis[1] * s),
            arc.center[2] + r * (arc.x_axis[2] * c + arc.y_axis[2] * s),
        ];
        pts.push(ctx.to_2d(local, matrix));
    }
    if pts.len() < 2 {
        return;
    }
    for p in &pts {
        ctx.extend_bbox(*p);
    }

    let model = ctx.model;
    // 圆弧图层：继承当前容器图层。
    let name = resolve_layer_name("", None, inherited_layer, model);
    let (idx, hidden) = ctx.layer_idx(&name);
    if ctx.opts.drop_hidden && hidden {
        return;
    }

    let handle = ctx.next_handle();
    ctx.entities.push(Entity {
        handle,
        layer: idx,
        color: None,
        linetype: None,
        lineweight: None,
        kind: EntityKind::Polyline {
            closed: full,
            pts,
            bulges: Vec::new(),
        },
    });
}

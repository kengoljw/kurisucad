//! 加载时展平：把块引用/属性/文字统一转成世界坐标的绘制项。
//!
//! 每帧只做视口投影与剔除，不再重复离散化（大图性能），同时为测量
//! 提供端点吸附候选集。

use cv_core::{Entity, EntityKind, Scene, Text};
use cv_render::Xform;

/// 一条已展开到世界坐标的折线。
pub struct FlatPolyline {
    pub layer: u16,
    pub color: Option<[u8; 3]>,
    pub linetype: Option<String>,
    pub lineweight: Option<f32>,
    /// 世界坐标包围盒 [minx,miny,maxx,maxy]（视口剔除用）。
    pub bbox: [f64; 4],
    pub pts: Vec<[f64; 2]>,
}

/// 点实体。
pub struct FlatPoint {
    pub layer: u16,
    pub color: Option<[u8; 3]>,
    pub at: [f64; 2],
}

/// 文字实体（已应用块变换）。
pub struct FlatText {
    pub layer: u16,
    pub color: Option<[u8; 3]>,
    pub text: Text,
}

/// 实心填充：一组闭合边界环（世界坐标）。
pub struct FlatFill {
    pub layer: u16,
    pub color: Option<[u8; 3]>,
    pub loops: Vec<Vec<[f64; 2]>>,
}

/// 展平后的整张图纸。
#[derive(Default)]
pub struct FlatScene {
    pub polylines: Vec<FlatPolyline>,
    pub points: Vec<FlatPoint>,
    pub texts: Vec<FlatText>,
    /// 实心填充（HATCH solid）。
    pub fills: Vec<FlatFill>,
    /// 测量吸附候选点（实体端点等）。
    pub snap: Vec<[f64; 2]>,
    /// 因嵌套块深度超限被截断的块引用数量。
    pub truncated: usize,
    /// 块句柄无效而被跳过的 INSERT 数量。
    pub bad_inserts: usize,
}

/// 把场景展平（块引用递归展开，深度上限 16，自引用环短路）。
pub fn flatten(scene: &Scene) -> FlatScene {
    let mut out = FlatScene::default();
    let mut guard: Vec<u64> = Vec::new();
    for e in &scene.entities {
        flatten_entity(scene, e, Xform::identity(), 0, &mut guard, &mut out);
    }
    out
}

fn flatten_entity(
    scene: &Scene,
    e: &Entity,
    xf: Xform,
    depth: usize,
    guard: &mut Vec<u64>,
    out: &mut FlatScene,
) {
    if depth > 16 {
        out.truncated += 1;
        return;
    }
    match &e.kind {
        EntityKind::Text(t) => {
            let at = xf.apply(t.at);
            let mut t2 = t.clone();
            t2.at = at;
            t2.height = t.height * xf.scale_mag();
            t2.rotation = t.rotation + xf.rotation();
            out.snap.push(at);
            out.texts.push(FlatText {
                layer: e.layer,
                color: e.color,
                text: t2,
            });
        }
        EntityKind::MText { text, at, h, rot, attach } => {
            let at = xf.apply(*at);
            let (halign, valign) = cv_scene::mtext_align(*attach);
            let t2 = Text {
                handle: e.handle,
                layer: e.layer,
                text: text.clone(),
                at,
                height: h * xf.scale_mag(),
                rotation: rot + xf.rotation(),
                halign,
                valign,
                style: String::new(),
            };
            out.snap.push(at);
            out.texts.push(FlatText {
                layer: e.layer,
                color: e.color,
                text: t2,
            });
        }
        EntityKind::Point { at } => {
            let p = xf.apply(*at);
            out.snap.push(p);
            out.points.push(FlatPoint {
                layer: e.layer,
                color: e.color,
                at: p,
            });
        }
        EntityKind::Insert {
            block,
            at,
            scale,
            rot,
            attribs,
        } => {
            let handle = match u64::from_str_radix(block.trim(), 16) {
                Ok(h) => h,
                Err(_) => {
                    out.bad_inserts += 1;
                    return;
                }
            };
            if guard.contains(&handle) || !scene.blocks.contains_key(&handle) {
                return;
            }
            out.snap.push(xf.apply(*at));
            let child_xf = xf.compose(&Xform::from_insert(*at, *scale, *rot));
            guard.push(handle);
            if let Some(children) = scene.blocks.get(&handle) {
                for c in children {
                    flatten_entity(scene, c, child_xf, depth + 1, guard, out);
                }
            }
            for a in attribs {
                flatten_entity(scene, a, child_xf, depth + 1, guard, out);
            }
            guard.pop();
        }
        EntityKind::Hatch {
            solid,
            loops,
            pattern,
            angle,
            scale,
        } => {
            let world_loops: Vec<Vec<[f64; 2]>> = loops
                .iter()
                .filter(|l| l.len() >= 3)
                .map(|l| cv_render::transform_polyline(l, &xf))
                .collect();
            if world_loops.is_empty() {
                return;
            }
            if *solid {
                for l in &world_loops {
                    if let Some(first) = l.first() {
                        out.snap.push(*first);
                    }
                }
                out.fills.push(FlatFill {
                    layer: e.layer,
                    color: e.color,
                    loops: world_loops,
                });
            } else {
                // 图案填充近似：按 pattern 角度/间距生成斜线（偶奇规则裁到边界内）
                let ang = if angle.abs() < 1e-9 {
                    // AN 系列常见 45° 斜线；其它默认水平线
                    if pattern.to_ascii_uppercase().starts_with("AN") {
                        std::f64::consts::FRAC_PI_4
                    } else {
                        0.0
                    }
                } else {
                    *angle
                };
                let spacing = (3.175 * scale.abs().max(0.05)).max(0.05);
                let segs = hatch_segments(&world_loops, ang, spacing);
                out.snap.push(world_loops[0][0]);
                for (a, b) in segs {
                    out.polylines.push(FlatPolyline {
                        layer: e.layer,
                        color: e.color,
                        linetype: e.linetype.clone(),
                        lineweight: e.lineweight,
                        bbox: [
                            a[0].min(b[0]),
                            a[1].min(b[1]),
                            a[0].max(b[0]),
                            a[1].max(b[1]),
                        ],
                        pts: vec![a, b],
                    });
                }
            }
        }
        _ => {
            for poly in cv_render::entity_polylines_fixed(e) {
                if poly.len() < 2 {
                    continue;
                }
                let world = cv_render::transform_polyline(&poly, &xf);
                if world.len() >= 2 {
                    out.snap.push(world[0]);
                    out.snap.push(world[world.len() - 1]);
                    let mut bbox = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
                    for p in &world {
                        bbox[0] = bbox[0].min(p[0]);
                        bbox[1] = bbox[1].min(p[1]);
                        bbox[2] = bbox[2].max(p[0]);
                        bbox[3] = bbox[3].max(p[1]);
                    }
                    out.polylines.push(FlatPolyline {
                        layer: e.layer,
                        color: e.color,
                        linetype: e.linetype.clone(),
                        lineweight: e.lineweight,
                        bbox,
                        pts: world,
                    });
                }
            }
        }
    }
}


/// 在一组闭合边界环内生成等距平行斜线（偶奇规则，支持凹多边形与孔洞）。
/// 返回世界坐标线段列表；线段总数上限 50000，防止超大填充卡死。
fn hatch_segments(loops: &[Vec<[f64; 2]>], angle: f64, spacing: f64) -> Vec<([f64; 2], [f64; 2])> {
    const MAX_SEGS: usize = 50_000;
    let (sa, ca) = angle.sin_cos();
    // 旋转到扫描坐标系：u 沿斜线方向，v 垂直方向
    let to_uv = |p: [f64; 2]| -> [f64; 2] { [p[0] * ca + p[1] * sa, -p[0] * sa + p[1] * ca] };
    let from_uv = |u: f64, v: f64| -> [f64; 2] { [u * ca - v * sa, u * sa + v * ca] };
    let mut vmin = f64::INFINITY;
    let mut vmax = f64::NEG_INFINITY;
    let mut uv_loops: Vec<Vec<[f64; 2]>> = Vec::with_capacity(loops.len());
    for l in loops {
        let uv: Vec<[f64; 2]> = l.iter().map(|p| to_uv(*p)).collect();
        for p in &uv {
            vmin = vmin.min(p[1]);
            vmax = vmax.max(p[1]);
        }
        uv_loops.push(uv);
    }
    if !vmin.is_finite() || !vmax.is_finite() || spacing <= 0.0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut v = vmin + spacing * 0.5;
    while v < vmax {
        let mut xs: Vec<f64> = Vec::new();
        for l in &uv_loops {
            for i in 0..l.len() {
                let a = l[i];
                let b = l[(i + 1) % l.len()];
                // 半开区间判定避免顶点重复计数
                if (a[1] <= v && b[1] > v) || (b[1] <= v && a[1] > v) {
                    let t = (v - a[1]) / (b[1] - a[1]);
                    xs.push(a[0] + t * (b[0] - a[0]));
                }
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        for pair in xs.chunks_exact(2) {
            if pair[1] - pair[0] <= 1e-9 {
                continue;
            }
            out.push((from_uv(pair[0], v), from_uv(pair[1], v)));
            if out.len() >= MAX_SEGS {
                return out;
            }
        }
        v += spacing;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cv_core::{EntityKind, Scene};
    use std::collections::BTreeMap;

    #[test]
    fn hatch_pattern_generates_lines_inside_boundary() {
        let mut scene = Scene::default();
        scene.entities.push(Entity {
            handle: 1,
            layer: 0,
            color: None,
            linetype: None,
            lineweight: None,
            kind: EntityKind::Hatch {
                solid: false,
                pattern: "ANSI31".into(),
                angle: 0.0,
                scale: 1.0,
                loops: vec![vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]]],
            },
        });
        let flat = flatten(&scene);
        assert!(!flat.polylines.is_empty(), "图案填充应生成斜线");
        for pl in &flat.polylines {
            for p in &pl.pts {
                assert!(p[0] >= -1e-6 && p[0] <= 20.0 + 1e-6, "x={}", p[0]);
                assert!(p[1] >= -1e-6 && p[1] <= 20.0 + 1e-6, "y={}", p[1]);
            }
        }
    }

    #[test]
    fn expands_insert_and_collects_snap_points() {
        let mut scene = Scene::default();
        let mut blocks = BTreeMap::new();
        blocks.insert(
            0x74u64,
            vec![Entity {
                handle: 1,
                layer: 0,
                color: None,
                linetype: None,
                lineweight: None,
                kind: EntityKind::Line {
                    p1: [0.0, 0.0],
                    p2: [10.0, 0.0],
                },
            }],
        );
        scene.blocks = blocks;
        scene.entities.push(Entity {
            handle: 2,
            layer: 0,
            color: None,
            linetype: None,
            lineweight: None,
            kind: EntityKind::Insert {
                block: "74".into(),
                at: [100.0, 200.0],
                scale: [1.0, 1.0],
                rot: 0.0,
                attribs: vec![],
            },
        });
        let flat = flatten(&scene);
        assert_eq!(flat.polylines.len(), 1);
        assert_eq!(flat.polylines[0].pts[0], [100.0, 200.0]);
        assert_eq!(flat.polylines[0].pts[1], [110.0, 200.0]);
        assert!(flat.snap.contains(&[110.0, 200.0]));
    }
}

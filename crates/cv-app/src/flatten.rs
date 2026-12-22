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
        EntityKind::MText { text, at, h, rot } => {
            let at = xf.apply(*at);
            let t2 = Text {
                handle: e.handle,
                layer: e.layer,
                text: text.clone(),
                at,
                height: h * xf.scale_mag(),
                rotation: rot + xf.rotation(),
                halign: 0,
                valign: 0,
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
            let handle = u64::from_str_radix(block.trim(), 16).unwrap_or(0);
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
        EntityKind::Hatch { solid: true, loops } => {
            let loops: Vec<Vec<[f64; 2]>> = loops
                .iter()
                .filter(|l| l.len() >= 3)
                .map(|l| cv_render::transform_polyline(l, &xf))
                .collect();
            if !loops.is_empty() {
                for l in &loops {
                    if let Some(first) = l.first() {
                        out.snap.push(*first);
                    }
                }
                out.fills.push(FlatFill {
                    layer: e.layer,
                    color: e.color,
                    loops,
                });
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
                        bbox,
                        pts: world,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cv_core::{EntityKind, Scene};
    use std::collections::BTreeMap;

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

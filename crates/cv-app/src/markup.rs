//! 拾取、吸附、测量标注与文字标注：画布交互的纯计算与绘制辅助。

use cv_core::{Scene, View};
use cv_flatten as flatten;
use eframe::egui::{self, Color32, FontId, Painter, Pos2, Rect, Stroke, Vec2};
use std::f64::consts::TAU;

/// 画布中选中的单个对象（按平展后的索引定位）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Selection {
    pub layer: u16,
    /// 0=折线/线/圆弧，1=文字，2=点，3=填充。
    pub kind: u8,
    pub index: usize,
    pub handle: u64,
    /// 惰性块几何：Some 时 index 指块定义本地缓存内的下标，
    /// 世界坐标需经 LazyKey.xf 变换；None 时 index 指 flat.* 全局数组。
    pub lazy: Option<flatten::LazyKey>,
}

impl Selection {
    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            0 => "图元",
            1 => "文字",
            2 => "点",
            3 => "填充",
            _ => "对象",
        }
    }
}

#[derive(Clone, Debug)]
pub enum AnnotationKind {
    Distance,
    Polyline,
    Area,
    Angle,
    Radius { center: [f64; 2], radius: f64 },
    Text,
}

#[derive(Clone, Debug)]
pub struct Annotation {
    pub kind: AnnotationKind,
    pub pts: Vec<[f64; 2]>,
    pub text: String,
    pub label_at: [f64; 2],
}

/// 测量提交（距离/折线长/面积/角度/半径）：生成永久标注记录。
pub fn make_measurement(kind: u8, pts: &[[f64; 2]]) -> Option<Annotation> {
    match kind {
        1 if pts.len() >= 2 => {
            let a = pts[0];
            let b = pts[1];
            let d = cv_measure::distance(a, b);
            let (delta, ang) = cv_measure::delta_and_angle(a, b);
            Some(Annotation {
                kind: AnnotationKind::Distance,
                pts: vec![a, b],
                text: format!(
                    "{d:.3}  ∠{:.2}°\nΔX {:.3}  ΔY {:.3}",
                    ang.to_degrees(),
                    delta[0],
                    delta[1]
                ),
                label_at: [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5],
            })
        }
        2 if pts.len() >= 3 => {
            let len = cv_measure::polyline_length(pts, true);
            let area = cv_measure::polygon_area(pts);
            let c = cv_measure::polygon_centroid(pts);
            Some(Annotation {
                kind: AnnotationKind::Area,
                pts: pts.to_vec(),
                text: format!("周长 {len:.3}\n面积 {area:.3}"),
                label_at: c,
            })
        }
        3 if pts.len() >= 3 => {
            let p0 = pts[0];
            let vertex = pts[1];
            let p2 = pts[2];
            let deg = cv_measure::angle_deg(p0, vertex, p2);
            let v1 = unit([p0[0] - vertex[0], p0[1] - vertex[1]]);
            let v2 = unit([p2[0] - vertex[0], p2[1] - vertex[1]]);
            let bis = unit([v1[0] + v2[0], v1[1] + v2[1]]);
            let l1 = cv_measure::distance(p0, vertex);
            let l2 = cv_measure::distance(p2, vertex);
            let off = (l1.min(l2) * 0.28).max(1e-9);
            Some(Annotation {
                kind: AnnotationKind::Angle,
                pts: vec![p0, vertex, p2],
                text: format!("{deg:.2}°"),
                label_at: [vertex[0] + bis[0] * off, vertex[1] + bis[1] * off],
            })
        }
        4 if pts.len() >= 3 => {
            let (center, r) = cv_measure::circumcircle(pts[0], pts[1], pts[2])?;
            let diam = r * 2.0;
            let circ = TAU * r;
            let area = std::f64::consts::PI * r * r;
            Some(Annotation {
                kind: AnnotationKind::Radius { center, radius: r },
                pts: pts.to_vec(),
                text: format!("R {r:.3}  Ø {diam:.3}\n周长 {circ:.3}  面积 {area:.3}"),
                label_at: center,
            })
        }
        5 if pts.len() >= 2 => {
            let len = cv_measure::polyline_length(pts, false);
            let mid = pts[pts.len() / 2];
            Some(Annotation {
                kind: AnnotationKind::Polyline,
                pts: pts.to_vec(),
                text: format!("总长 {len:.3}"),
                label_at: mid,
            })
        }
        _ => None,
    }
}

fn unit(v: [f64; 2]) -> [f64; 2] {
    let l = (v[0] * v[0] + v[1] * v[1]).sqrt();
    if l < 1e-12 {
        [1.0, 0.0]
    } else {
        [v[0] / l, v[1] / l]
    }
}

fn dist2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

/// 增强吸附：端点 / 线段中点 / 最近点 / 文字插入点 / 点实体。
pub fn find_snap(flat: &flatten::FlatScene, w: [f64; 2], tol: f64) -> Option<[f64; 2]> {
    if !(tol > 0.0 && tol.is_finite()) {
        return None;
    }
    let tol2 = tol * tol;
    let mut best: Option<([f64; 2], f64, u8)> = None;
    let mut consider = |p: [f64; 2], d2: f64, prio: u8| {
        if d2 <= tol2
            && best.map_or(true, |(_, bd, bp)| {
                d2 < bd - 1e-18 || ((d2 - bd).abs() <= 1e-18 && prio < bp)
            })
        {
            best = Some((p, d2, prio));
        }
    };
    let q = [w[0] - tol, w[1] - tol, w[0] + tol, w[1] + tol];
    let mut scanned = 0usize;
    flat.poly_bvh.for_each_in(q, |idx| {
        if scanned >= 512 {
            return;
        }
        scanned += 1;
        let pts = &flat.polylines[idx].pts;
        if pts.is_empty() {
            return;
        }
        if pts.len() == 1 {
            consider(pts[0], dist2(pts[0], w), 0);
            return;
        }
        // 顶点 / 中点 / 垂足最近点
        let mut prev = pts[0];
        for &p in &pts[1..] {
            let vd = dist2(p, w);
            if vd <= tol2 {
                consider(p, vd, 0);
            }
            let mid = [(prev[0] + p[0]) * 0.5, (prev[1] + p[1]) * 0.5];
            let md = dist2(mid, w);
            if md <= tol2 {
                consider(mid, md, 1);
            }
            let (d2, qpt) = cv_measure::point_to_segment(w, prev, p);
            if d2 <= tol2 {
                consider(qpt, d2, 2);
            }
            prev = p;
        }
    });
    flat.text_bvh.for_each_in(q, |idx| {
        let p = flat.texts[idx].text.at;
        consider(p, dist2(p, w), 3);
    });
    flat.point_bvh.for_each_in(q, |idx| {
        let p = flat.points[idx].at;
        consider(p, dist2(p, w), 3);
    });
    best.map(|(p, _, _)| p)
}

fn point_in_polygon(p: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let a = poly[i];
        let b = poly[j];
        if ((a[1] > p[1]) != (b[1] > p[1]))
            && (p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1] + 1e-30) + a[0])
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// 拾取候选：同一位置可能压着多个对象，供重叠选择菜单让用户点选。
#[derive(Clone, Copy, Debug)]
pub struct PickCandidate {
    pub sel: Selection,
    pub d2: f64,
    pub prio: u8,
}

/// 画布拾取候选：线/圆弧/文字/点在前，实心填充在后；按距离与类型排序。
/// `scene` 仅用于惰性块几何：点击命中块实例时按需展开该块定义并在本地坐标系内命中测试。
pub fn pick_candidates(
    flat: &flatten::FlatScene,
    scene: &Scene,
    w: [f64; 2],
    tol: f64,
    visible: &dyn Fn(u16) -> bool,
) -> Vec<PickCandidate> {
    if !(tol > 0.0 && tol.is_finite()) {
        return Vec::new();
    }
    let tol2 = tol * tol;
    let q = [w[0] - tol, w[1] - tol, w[0] + tol, w[1] + tol];
    let mut out: Vec<PickCandidate> = Vec::new();
    fn push_unique(out: &mut Vec<PickCandidate>, tol2: f64, sel: Selection, d2: f64, prio: u8) {
        if d2 > tol2 {
            return;
        }
        if let Some(existing) = out
            .iter_mut()
            .find(|c| c.sel.kind == sel.kind && c.sel.index == sel.index && c.sel.lazy == sel.lazy)
        {
            if d2 < existing.d2 {
                existing.d2 = d2;
            }
            return;
        }
        out.push(PickCandidate { sel, d2, prio });
    }

    flat.poly_bvh.for_each_in(q, |idx| {
        let pl = &flat.polylines[idx];
        if !visible(pl.layer) || pl.pts.len() < 2 {
            return;
        }
        let mut min_d2 = f64::INFINITY;
        for seg in pl.pts.windows(2) {
            let (d2, _) = cv_measure::point_to_segment(w, seg[0], seg[1]);
            if d2 < min_d2 {
                min_d2 = d2;
            }
        }
        push_unique(
            &mut out,
            tol2,
            Selection {
                layer: pl.layer,
                kind: 0,
                index: idx,
                handle: pl.handle,
                lazy: None,
            },
            min_d2,
            0,
        );
    });
    flat.text_bvh.for_each_in(q, |idx| {
        let ft = &flat.texts[idx];
        if !visible(ft.layer) {
            return;
        }
        let b = ft.bbox;
        let dx = if w[0] < b[0] {
            b[0] - w[0]
        } else if w[0] > b[2] {
            w[0] - b[2]
        } else {
            0.0
        };
        let dy = if w[1] < b[1] {
            b[1] - w[1]
        } else if w[1] > b[3] {
            w[1] - b[3]
        } else {
            0.0
        };
        push_unique(
            &mut out,
            tol2,
            Selection {
                layer: ft.layer,
                kind: 1,
                index: idx,
                handle: ft.handle,
                lazy: None,
            },
            dx * dx + dy * dy,
            1,
        );
    });
    flat.point_bvh.for_each_in(q, |idx| {
        let pt = &flat.points[idx];
        if !visible(pt.layer) {
            return;
        }
        push_unique(
            &mut out,
            tol2,
            Selection {
                layer: pt.layer,
                kind: 2,
                index: idx,
                handle: pt.handle,
                lazy: None,
            },
            dist2(pt.at, w),
            1,
        );
    });
    flat.fill_bvh.for_each_in(q, |idx| {
        let fill = &flat.fills[idx];
        if !visible(fill.layer) {
            return;
        }
        if fill.loops.iter().any(|lp| point_in_polygon(w, lp)) {
            // 填充内部命中距离按容差上界记，保证压在填充上的线/文字优先。
            push_unique(
                &mut out,
                tol2,
                Selection {
                    layer: fill.layer,
                    kind: 3,
                    index: idx,
                    handle: fill.handle,
                    lazy: None,
                },
                tol2,
                2,
            );
        }
    });
    // 惰性块几何（大图按需展开）：把点击点逆变换到块本地坐标系，在本地缓存里做同样的命中测试。
    // 本地距离按实例最小缩放折算回世界距离，保证与全量几何的排序口径一致。
    if let Some(lazy) = &flat.lazy {
        let margin = (tol * 4.0).max(1e-6);
        let lq = [w[0] - margin, w[1] - margin, w[0] + margin, w[1] + margin];
        let items = lazy.collect_visible(scene, lq, 1.0, 0.0, 512);
        for item in items {
            let key = item.key;
            lazy.ensure_local(scene, &key);
            let cache = lazy.local_cache.borrow();
            let Some(prims) = cache.get(&key.cache_key()) else {
                continue;
            };
            let xf = flatten::xf_from_bits(&key.xf);
            let Some(local_w) = xf_inverse_apply(&xf, w) else {
                continue;
            };
            let smin = xf.sx.abs().min(xf.sy.abs()).max(1e-9);
            // 本地距离按实例最小缩放折算回世界距离，保证与全量几何的排序口径一致。
            let d2_scale = smin * smin;
            for (i, pl) in prims.polylines.iter().enumerate() {
                if !visible(pl.layer) || pl.pts.len() < 2 {
                    continue;
                }
                let mut min_d2 = f64::INFINITY;
                for seg in pl.pts.windows(2) {
                    let (d2, _) = cv_measure::point_to_segment(local_w, seg[0], seg[1]);
                    if d2 < min_d2 {
                        min_d2 = d2;
                    }
                }
                push_unique(
                    &mut out,
                    tol2,
                    Selection {
                        layer: pl.layer,
                        kind: 0,
                        index: i,
                        handle: pl.handle,
                        lazy: Some(key),
                    },
                    min_d2 * d2_scale,
                    0,
                );
            }
            for (i, pt) in prims.points.iter().enumerate() {
                if !visible(pt.layer) {
                    continue;
                }
                let d2 = dist2(pt.at, local_w) * d2_scale;
                if d2 > tol2 {
                    continue;
                }
                push_unique(
                    &mut out,
                    tol2,
                    Selection {
                        layer: pt.layer,
                        kind: 2,
                        index: i,
                        handle: pt.handle,
                        lazy: Some(key),
                    },
                    d2,
                    1,
                );
            }
            for (i, fill) in prims.fills.iter().enumerate() {
                if !visible(fill.layer) {
                    continue;
                }
                if fill.loops.iter().any(|lp| point_in_polygon(local_w, lp)) {
                    push_unique(
                        &mut out,
                        tol2,
                        Selection {
                            layer: fill.layer,
                            kind: 3,
                            index: i,
                            handle: fill.handle,
                            lazy: Some(key),
                        },
                        tol2,
                        2,
                    );
                }
            }
        }
    }
    out.sort_by(|a, b| {
        a.d2.total_cmp(&b.d2)
            .then_with(|| a.prio.cmp(&b.prio))
            .then_with(|| a.sel.kind.cmp(&b.sel.kind))
            .then_with(|| a.sel.index.cmp(&b.sel.index))
    });
    out
}

/// 世界坐标点逆变换到块本地坐标（Xform = 先缩放再旋转再平移）。
/// sx/sy 为 0（退化变换）时返回 None。
fn xf_inverse_apply(xf: &cv_render::Xform, w: [f64; 2]) -> Option<[f64; 2]> {
    if xf.sx.abs() < 1e-12 || xf.sy.abs() < 1e-12 {
        return None;
    }
    let dx = w[0] - xf.tx;
    let dy = w[1] - xf.ty;
    Some([
        (xf.cos * dx + xf.sin * dy) / xf.sx,
        (-xf.sin * dx + xf.cos * dy) / xf.sy,
    ])
}

/// 本地包围盒经仿射变换后的世界包围盒（旋转后取四角最小外接）。
fn xf_bbox(xf: &cv_render::Xform, b: [f64; 4]) -> [f64; 4] {
    let pts = [[b[0], b[1]], [b[2], b[1]], [b[0], b[3]], [b[2], b[3]]];
    let mut out = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for p in pts {
        let w = xf.apply(p);
        out[0] = out[0].min(w[0]);
        out[1] = out[1].min(w[1]);
        out[2] = out[2].max(w[0]);
        out[3] = out[3].max(w[1]);
    }
    out
}

fn bbox_intersects(a: [f64; 4], b: [f64; 4]) -> bool {
    !(a[2] < b[0] || a[0] > b[2] || a[3] < b[1] || a[1] > b[3])
}

/// 框选：世界坐标矩形与实体包围盒相交即选中（含惰性块实例，按需展开）。
/// 返回按 (kind, index) 去重后的选择列表，调用方负责截断与排序。
pub fn pick_marquee(
    flat: &flatten::FlatScene,
    scene: &Scene,
    rect_world: [f64; 4],
    visible: &dyn Fn(u16) -> bool,
) -> Vec<Selection> {
    let mut out: Vec<Selection> = Vec::new();
    let mut push = |sel: Selection| {
        if out
            .iter()
            .any(|s| s.kind == sel.kind && s.index == sel.index && s.lazy == sel.lazy)
        {
            return;
        }
        out.push(sel);
    };
    flat.poly_bvh.for_each_in(rect_world, |idx| {
        let pl = &flat.polylines[idx];
        if visible(pl.layer) {
            push(Selection {
                layer: pl.layer,
                kind: 0,
                index: idx,
                handle: pl.handle,
                lazy: None,
            });
        }
    });
    flat.text_bvh.for_each_in(rect_world, |idx| {
        let ft = &flat.texts[idx];
        if visible(ft.layer) {
            push(Selection {
                layer: ft.layer,
                kind: 1,
                index: idx,
                handle: ft.handle,
                lazy: None,
            });
        }
    });
    flat.point_bvh.for_each_in(rect_world, |idx| {
        let pt = &flat.points[idx];
        if visible(pt.layer) {
            push(Selection {
                layer: pt.layer,
                kind: 2,
                index: idx,
                handle: pt.handle,
                lazy: None,
            });
        }
    });
    flat.fill_bvh.for_each_in(rect_world, |idx| {
        let fill = &flat.fills[idx];
        if visible(fill.layer) {
            push(Selection {
                layer: fill.layer,
                kind: 3,
                index: idx,
                handle: fill.handle,
                lazy: None,
            });
        }
    });
    if let Some(lazy) = &flat.lazy {
        let items = lazy.collect_visible(scene, rect_world, 1.0, 0.0, 2048);
        for item in items {
            let key = item.key;
            lazy.ensure_local(scene, &key);
            let cache = lazy.local_cache.borrow();
            let Some(prims) = cache.get(&key.cache_key()) else {
                continue;
            };
            let xf = flatten::xf_from_bits(&key.xf);
            for (i, pl) in prims.polylines.iter().enumerate() {
                if !visible(pl.layer) {
                    continue;
                }
                if bbox_intersects(xf_bbox(&xf, pl.bbox), rect_world) {
                    push(Selection {
                        layer: pl.layer,
                        kind: 0,
                        index: i,
                        handle: pl.handle,
                        lazy: Some(key),
                    });
                }
            }
            for (i, pt) in prims.points.iter().enumerate() {
                if !visible(pt.layer) {
                    continue;
                }
                let wpt = xf.apply(pt.at);
                if wpt[0] >= rect_world[0]
                    && wpt[0] <= rect_world[2]
                    && wpt[1] >= rect_world[1]
                    && wpt[1] <= rect_world[3]
                {
                    push(Selection {
                        layer: pt.layer,
                        kind: 2,
                        index: i,
                        handle: pt.handle,
                        lazy: Some(key),
                    });
                }
            }
            for (i, fill) in prims.fills.iter().enumerate() {
                if !visible(fill.layer) {
                    continue;
                }
                if bbox_intersects(xf_bbox(&xf, fill.bbox), rect_world) {
                    push(Selection {
                        layer: fill.layer,
                        kind: 3,
                        index: i,
                        handle: fill.handle,
                        lazy: Some(key),
                    });
                }
            }
        }
    }
    out
}

/// 画布拾取：取最优候选（保留给快捷键/测试使用）。
#[allow(dead_code)]
pub fn pick_entity(
    flat: &flatten::FlatScene,
    scene: &Scene,
    w: [f64; 2],
    tol: f64,
    visible: &dyn Fn(u16) -> bool,
) -> Option<Selection> {
    pick_candidates(flat, scene, w, tol, visible)
        .into_iter()
        .next()
        .map(|c| c.sel)
}

/// 重叠选择菜单里显示的对象描述：类型、图层、句柄、特征摘要。
pub fn describe_selection(flat: &flatten::FlatScene, scene: &Scene, sel: Selection) -> String {
    let layer = scene
        .layers
        .get(sel.layer as usize)
        .map(|l| l.name.as_str())
        .filter(|n| !n.is_empty())
        .map(|n| n.to_string())
        .unwrap_or_else(|| format!("图层 {}", sel.layer));
    let detail = if let Some(key) = sel.lazy {
        // 惰性块几何：从块定义本地缓存取几何做描述（文字在全局 flat.texts 里，惰性选择不会是文字）。
        lazy_prim_detail(flat, scene, key, sel)
    } else {
        flat_prim_detail(flat, sel)
    };
    let kind = match sel.kind {
        0 => "线/折线",
        1 => "文字",
        2 => "点",
        3 => "填充",
        _ => "对象",
    };
    if detail.is_empty() {
        format!("{kind} · {layer} · 句柄 #{:X}", sel.handle)
    } else {
        format!("{kind} · {layer} · {detail} · #{:X}", sel.handle)
    }
}

/// 全量平展几何的对象特征摘要。
fn flat_prim_detail(flat: &flatten::FlatScene, sel: Selection) -> String {
    match sel.kind {
        0 => flat
            .polylines
            .get(sel.index)
            .map(|pl| {
                let closed = pl.pts.len() > 3
                    && dist2(pl.pts[0], *pl.pts.last().unwrap_or(&pl.pts[0])) < 1e-18;
                if closed {
                    format!("闭合 · {} 点", pl.pts.len())
                } else {
                    format!("{} 点", pl.pts.len())
                }
            })
            .unwrap_or_default(),
        1 => flat
            .texts
            .get(sel.index)
            .map(|ft| {
                let clean: String = ft.text.text.chars().filter(|c| !c.is_control()).collect();
                let short: String = clean.chars().take(12).collect();
                if clean.chars().count() > 12 {
                    format!("“{short}…”")
                } else {
                    format!("“{short}”")
                }
            })
            .unwrap_or_default(),
        2 => String::from("点"),
        3 => flat
            .fills
            .get(sel.index)
            .map(|f| format!("{} 条边界", f.loops.len()))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// 惰性块几何的对象特征摘要（本地缓存内下标）。
fn lazy_prim_detail(
    flat: &flatten::FlatScene,
    scene: &Scene,
    key: flatten::LazyKey,
    sel: Selection,
) -> String {
    let Some(lazy) = &flat.lazy else {
        return String::new();
    };
    lazy.ensure_local(scene, &key);
    let cache = lazy.local_cache.borrow();
    let Some(prims) = cache.get(&key.cache_key()) else {
        return String::new();
    };
    match sel.kind {
        0 => prims
            .polylines
            .get(sel.index)
            .map(|pl| format!("块内 · {} 点", pl.pts.len()))
            .unwrap_or_default(),
        2 => String::from("块内点"),
        3 => prims
            .fills
            .get(sel.index)
            .map(|f| format!("块内 · {} 条边界", f.loops.len()))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn world_to_pos(center: Pos2, view: &View, p: [f64; 2]) -> Pos2 {
    let s = view.world_to_screen(p);
    Pos2::new(center.x + s[0], center.y + s[1])
}

/// 选中对象的高亮色：亮橙 + 深色描边，在浅色和深色主题下都醒目。
pub const SELECTION_COLOR: Color32 = Color32::from_rgb(255, 104, 0);

fn bbox_screen(center: Pos2, view: &View, b: [f64; 4]) -> Rect {
    let p1 = world_to_pos(center, view, [b[0], b[1]]);
    let p2 = world_to_pos(center, view, [b[2], b[3]]);
    Rect::from_two_pos(p1, p2)
}

fn draw_highlight_line(painter: &Painter, pts: Vec<Pos2>, closed: bool) {
    if pts.len() < 2 {
        return;
    }
    let mut line = pts.clone();
    if closed && pts.len() > 2 {
        if let (Some(&a), Some(&b)) = (pts.first(), pts.last()) {
            if a.distance(b) > 1.0 {
                line.push(a);
            }
        }
    }
    let accent = SELECTION_COLOR;
    let soft = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 78);
    let casing = Color32::from_black_alpha(185);
    painter.add(egui::Shape::line(line.clone(), Stroke::new(9.0, soft)));
    painter.add(egui::Shape::line(line.clone(), Stroke::new(5.2, casing)));
    painter.add(egui::Shape::line(line.clone(), Stroke::new(2.8, accent)));
    // 顶点小方块（过多时只画首尾，避免圆弧离散点铺满屏幕）。
    let mut marks: Vec<Pos2> = Vec::new();
    if pts.len() <= 96 {
        marks.extend(pts.iter().copied());
    } else {
        marks.push(pts[0]);
        marks.push(*pts.last().unwrap());
    }
    for p in marks {
        let r = Rect::from_center_size(p, Vec2::splat(6.0));
        painter.rect_filled(r.expand(1.5), 0.0, casing);
        painter.rect_filled(r, 0.0, accent);
    }
}

/// 选中对象的屏幕/悬浮工具条定位用世界包围盒（惰性块几何经实例变换到世界坐标）。
pub fn selection_bbox(
    flat: &flatten::FlatScene,
    scene: &Scene,
    sel: Selection,
) -> Option<[f64; 4]> {
    if let Some(key) = sel.lazy {
        let xf = lazy_xf(flat, scene, key)?;
        return lazy_bbox(flat, scene, key, sel.kind, sel.index).map(|b| xf_bbox(&xf, b));
    }
    match sel.kind {
        0 => flat.polylines.get(sel.index).map(|pl| pl.bbox),
        1 => flat.texts.get(sel.index).map(|ft| ft.bbox),
        2 => flat
            .points
            .get(sel.index)
            .map(|pt| [pt.at[0], pt.at[1], pt.at[0], pt.at[1]]),
        3 => flat.fills.get(sel.index).map(|f| f.bbox),
        _ => None,
    }
}

/// 取惰性块实例的变换（确保本地缓存已展开）。
fn lazy_xf(
    flat: &flatten::FlatScene,
    scene: &Scene,
    key: flatten::LazyKey,
) -> Option<cv_render::Xform> {
    let lazy = flat.lazy.as_ref()?;
    lazy.ensure_local(scene, &key);
    Some(flatten::xf_from_bits(&key.xf))
}

/// 惰性块本地缓存内某类图元的本地包围盒。
fn lazy_bbox(
    flat: &flatten::FlatScene,
    scene: &Scene,
    key: flatten::LazyKey,
    kind: u8,
    index: usize,
) -> Option<[f64; 4]> {
    let lazy = flat.lazy.as_ref()?;
    lazy.ensure_local(scene, &key);
    let cache = lazy.local_cache.borrow();
    let prims = cache.get(&key.cache_key())?;
    match kind {
        0 => prims.polylines.get(index).map(|pl| pl.bbox),
        2 => prims
            .points
            .get(index)
            .map(|pt| [pt.at[0], pt.at[1], pt.at[0], pt.at[1]]),
        3 => prims.fills.get(index).map(|f| f.bbox),
        _ => None,
    }
}

/// 取选中对象的世界坐标折线（全量直接取，惰性块经实例变换）。
/// 返回 (世界点列, 是否闭合, 世界包围盒)。
fn selection_world_polylines(
    flat: &flatten::FlatScene,
    scene: &Scene,
    sel: Selection,
) -> Option<(Vec<[f64; 2]>, bool, [f64; 4])> {
    if let Some(key) = sel.lazy {
        let lazy = flat.lazy.as_ref()?;
        lazy.ensure_local(scene, &key);
        let cache = lazy.local_cache.borrow();
        let prims = cache.get(&key.cache_key())?;
        let xf = flatten::xf_from_bits(&key.xf);
        let pl = prims.polylines.get(sel.index)?;
        let pts: Vec<[f64; 2]> = pl.pts.iter().map(|p| xf.apply(*p)).collect();
        let closed = pts.len() > 3 && dist2(pts[0], *pts.last().unwrap_or(&pts[0])) < 1e-18;
        let bbox = xf_bbox(&xf, pl.bbox);
        return Some((pts, closed, bbox));
    }
    let pl = flat.polylines.get(sel.index)?;
    let closed = pl.pts.len() > 3 && dist2(pl.pts[0], *pl.pts.last().unwrap_or(&pl.pts[0])) < 1e-18;
    Some((pl.pts.clone(), closed, pl.bbox))
}

/// 显示选中对象高亮（画在帧缓存形状之后）。
/// 样式：柔和光晕 + 清晰描边 + 圆角外框 + 角标，浅色/深色主题都醒目。
pub fn draw_selection(
    painter: &Painter,
    center: Pos2,
    view: &View,
    flat: &flatten::FlatScene,
    scene: &Scene,
    sel: Selection,
    label: Option<&str>,
) {
    let accent = SELECTION_COLOR;
    let mut sel_bbox: Option<Rect> = None;

    // 统一取世界包围盒（惰性块经变换）。
    let world_bbox = selection_bbox(flat, scene, sel);

    match sel.kind {
        0 => {
            if let Some((pts, closed, _)) = selection_world_polylines(flat, scene, sel) {
                let screen: Vec<Pos2> =
                    pts.iter().map(|p| world_to_pos(center, view, *p)).collect();
                draw_highlight_line(painter, screen, closed);
            }
        }
        1 => {
            // 文字：全量在 flat.texts，惰性选择不会是文字（块内文字已全局展开）。
            if let Some(ft) = flat.texts.get(sel.index) {
                let r = bbox_screen(center, view, ft.bbox);
                draw_selection_frame(painter, r, accent);
                sel_bbox = Some(r);
            }
        }
        2 => {
            let at_world = if let Some(key) = sel.lazy {
                let Some(lazy) = flat.lazy.as_ref() else {
                    return;
                };
                lazy.ensure_local(scene, &key);
                let cache = lazy.local_cache.borrow();
                let Some(prims) = cache.get(&key.cache_key()) else {
                    return;
                };
                let xf = flatten::xf_from_bits(&key.xf);
                prims.points.get(sel.index).map(|pt| xf.apply(pt.at))
            } else {
                flat.points.get(sel.index).map(|pt| pt.at)
            };
            if let Some(at) = at_world {
                let p = world_to_pos(center, view, at);
                draw_point_highlight(painter, p, accent);
                sel_bbox = Some(Rect::from_center_size(p, Vec2::splat(18.0)));
            }
        }
        3 => {
            // 填充：全量取 loops；惰性块取本地 loops 经变换。
            let loops_world: Vec<Vec<[f64; 2]>> = if let Some(key) = sel.lazy {
                let Some(lazy) = flat.lazy.as_ref() else {
                    return;
                };
                lazy.ensure_local(scene, &key);
                let cache = lazy.local_cache.borrow();
                let Some(prims) = cache.get(&key.cache_key()) else {
                    return;
                };
                let xf = flatten::xf_from_bits(&key.xf);
                match prims.fills.get(sel.index) {
                    Some(f) => f
                        .loops
                        .iter()
                        .map(|lp| lp.iter().map(|p| xf.apply(*p)).collect())
                        .collect(),
                    None => return,
                }
            } else {
                match flat.fills.get(sel.index) {
                    Some(f) => f.loops.clone(),
                    None => return,
                }
            };
            if let Some(b) = world_bbox {
                let r = bbox_screen(center, view, b);
                let clip = painter.clip_rect();
                if r.width() * r.height() < clip.width() * clip.height() * 0.45 {
                    let wash =
                        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 30);
                    painter.rect_filled(r, 2.0, wash);
                }
                for lp in &loops_world {
                    let pts: Vec<Pos2> =
                        lp.iter().map(|p| world_to_pos(center, view, *p)).collect();
                    draw_highlight_line(painter, pts, true);
                }
                sel_bbox = Some(r);
            }
        }
        _ => {}
    }

    // 外框 + 标签（所有类型统一）。
    if let Some(rect) = sel_bbox {
        draw_selection_frame(painter, rect, accent);
        if let Some(text) = label {
            if !text.is_empty() {
                draw_selection_label(painter, rect, text, accent);
            }
        }
    }
}

/// 选中外框：圆角细描边 + 四角小方块，替代原来的生硬矩形。
fn draw_selection_frame(painter: &Painter, rect: Rect, accent: Color32) {
    let r = rect.expand(3.0);
    let casing = Color32::from_black_alpha(170);
    painter.rect_stroke(r, 3.0, Stroke::new(4.5, casing), egui::StrokeKind::Middle);
    painter.rect_stroke(r, 3.0, Stroke::new(1.4, accent), egui::StrokeKind::Middle);
    // 四角小方块标记。
    let s = 3.0;
    for c in [
        r.left_top(),
        Pos2::new(r.right(), r.top()),
        r.right_bottom(),
        Pos2::new(r.left(), r.bottom()),
    ] {
        painter.rect_filled(Rect::from_center_size(c, Vec2::splat(s * 2.0)), 1.0, accent);
    }
}

/// 点对象高亮：圆环 + 十字。
fn draw_point_highlight(painter: &Painter, p: Pos2, accent: Color32) {
    let casing = Color32::from_black_alpha(170);
    painter.circle_stroke(p, 7.0, Stroke::new(4.5, casing));
    painter.circle_stroke(p, 7.0, Stroke::new(1.4, accent));
    for seg in [
        [p - Vec2::new(10.0, 0.0), p + Vec2::new(10.0, 0.0)],
        [p - Vec2::new(0.0, 10.0), p + Vec2::new(0.0, 10.0)],
    ] {
        painter.line_segment(seg, Stroke::new(4.0, casing));
        painter.line_segment(seg, Stroke::new(1.2, accent));
    }
}

/// 选中标签：深色半透明圆角底 + 亮色文字，放在包围盒上方（放不下则放下方）。
fn draw_selection_label(painter: &Painter, rect: Rect, text: &str, accent: Color32) {
    let galley =
        painter.layout_no_wrap(text.to_string(), FontId::proportional(11.5), Color32::WHITE);
    let size = galley.size() + Vec2::new(12.0, 5.0);
    let clip = painter.clip_rect();
    let mut pos = Pos2::new(rect.min.x - 4.0, rect.min.y - size.y - 7.0);
    if pos.y < clip.top() + 2.0 {
        pos.y = rect.max.y + 7.0;
    }
    if pos.x < clip.left() + 2.0 {
        pos.x = clip.left() + 2.0;
    }
    if pos.x + size.x > clip.right() - 2.0 {
        pos.x = (clip.right() - size.x - 2.0).max(clip.left() + 2.0);
    }
    let chip = Rect::from_min_size(pos, size);
    painter.rect_filled(chip, 3.0, Color32::from_black_alpha(190));
    painter.rect_stroke(
        chip,
        3.0,
        Stroke::new(1.0, accent.gamma_multiply(0.7)),
        egui::StrokeKind::Middle,
    );
    painter.galley(chip.min + Vec2::new(6.0, 2.5), galley, Color32::WHITE);
}

/// 绘制已提交的标注（测量结果与文字标注）。
pub fn draw_annotations(
    painter: &Painter,
    center: Pos2,
    view: &View,
    rect: Rect,
    annotations: &[Annotation],
    color: Color32,
) {
    let line_stroke = Stroke::new(1.4, color);
    let thin = Stroke::new(1.0, color);
    let font = FontId::proportional(12.5);
    for ann in annotations {
        let pts: Vec<Pos2> = ann
            .pts
            .iter()
            .map(|p| world_to_pos(center, view, *p))
            .collect();
        match &ann.kind {
            AnnotationKind::Distance | AnnotationKind::Polyline => {
                if pts.len() >= 2 {
                    painter.add(egui::Shape::line(pts.clone(), line_stroke));
                }
                for p in &pts {
                    painter.circle_filled(*p, 2.6, color);
                }
            }
            AnnotationKind::Area => {
                if pts.len() >= 2 {
                    painter.add(egui::Shape::line(pts.clone(), line_stroke));
                    if pts.len() >= 3 {
                        painter.line_segment([*pts.last().unwrap(), pts[0]], thin);
                    }
                }
                for p in &pts {
                    painter.circle_filled(*p, 2.4, color);
                }
            }
            AnnotationKind::Angle => {
                if pts.len() >= 3 {
                    painter.line_segment([pts[0], pts[1]], line_stroke);
                    painter.line_segment([pts[1], pts[2]], line_stroke);
                    for p in &pts {
                        painter.circle_filled(*p, 2.6, color);
                    }
                    // 小圆弧示意夹角
                    let r = 28.0f32;
                    let a0 = (pts[0].y - pts[1].y).atan2(pts[0].x - pts[1].x);
                    let a1 = (pts[2].y - pts[1].y).atan2(pts[2].x - pts[1].x);
                    let mut sweep = a1 - a0;
                    while sweep > std::f32::consts::PI {
                        sweep -= TAU as f32;
                    }
                    while sweep < -std::f32::consts::PI {
                        sweep += TAU as f32;
                    }
                    let steps = 18;
                    let mut arc = Vec::with_capacity(steps + 1);
                    for i in 0..=steps {
                        let a = a0 + sweep * (i as f32 / steps as f32);
                        arc.push(pts[1] + Vec2::new(a.cos() * r, a.sin() * r));
                    }
                    painter.add(egui::Shape::line(arc, thin));
                }
            }
            AnnotationKind::Radius { center: c, radius } => {
                let cpos = world_to_pos(center, view, *c);
                let rpx = (*radius * view.scale) as f32;
                if rpx.is_finite() && rpx > 0.5 && rpx < 100_000.0 {
                    let n = 64;
                    let mut ring = Vec::with_capacity(n + 1);
                    for i in 0..=n {
                        let a = TAU * i as f64 / n as f64;
                        let wp = [c[0] + radius * a.cos(), c[1] + radius * a.sin()];
                        ring.push(world_to_pos(center, view, wp));
                    }
                    painter.add(egui::Shape::line(ring, line_stroke));
                }
                let k = 6.0;
                painter.line_segment([cpos - Vec2::new(k, 0.0), cpos + Vec2::new(k, 0.0)], thin);
                painter.line_segment([cpos - Vec2::new(0.0, k), cpos + Vec2::new(0.0, k)], thin);
                for p in &pts {
                    painter.circle_filled(*p, 2.2, color);
                }
            }
            AnnotationKind::Text => {
                if let Some(p) = pts.first() {
                    painter.circle_filled(*p, 3.0, color);
                }
            }
        }
        let lp = world_to_pos(center, view, ann.label_at);
        if rect.expand(200.0).contains(lp) {
            let text_pos = if matches!(ann.kind, AnnotationKind::Text) {
                lp + Vec2::new(6.0, -6.0)
            } else {
                lp + Vec2::new(8.0, -8.0)
            };
            painter.text(
                text_pos,
                egui::Align2::LEFT_BOTTOM,
                &ann.text,
                font.clone(),
                color,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cv_flatten::{Bvh, FlatPoint, FlatPolyline, FlatScene};

    fn flat_one_line() -> FlatScene {
        let mut flat = FlatScene::default();
        flat.polylines.push(FlatPolyline {
            handle: 0x10,
            layer: 3,
            color: None,
            linetype: None,
            lineweight: None,
            bbox: [0.0, 0.0, 100.0, 0.0],
            pts: vec![[0.0, 0.0], [100.0, 0.0]],
        });
        flat.poly_bvh = Bvh::build(1, |i| flat.polylines[i].bbox);
        flat.points.push(FlatPoint {
            handle: 0x11,
            layer: 4,
            color: None,
            at: [50.0, 10.0],
        });
        flat.point_bvh = Bvh::build(1, |i| {
            let p = flat.points[i].at;
            [p[0], p[1], p[0], p[1]]
        });
        flat
    }

    #[test]
    fn picks_line_and_snaps_midpoint() {
        let flat = flat_one_line();
        let scene = Scene::default();
        let sel = pick_entity(&flat, &scene, [50.0, 0.05], 0.5, &|_| true).unwrap();
        assert_eq!(sel.kind, 0);
        assert_eq!(sel.layer, 3);
        assert_eq!(sel.handle, 0x10);
        // 中点优先级高于最近点
        assert_eq!(find_snap(&flat, [50.0, 0.1], 0.5), Some([50.0, 0.0]));
        // 隐藏图层不可拾取
        assert!(pick_entity(&flat, &scene, [50.0, 0.05], 0.5, &|l| l != 3).is_none());
    }

    #[test]
    fn pick_candidates_lists_overlapping_objects() {
        let mut flat = flat_one_line();
        flat.points.push(FlatPoint {
            handle: 0x12,
            layer: 4,
            color: None,
            at: [50.0, 0.01],
        });
        flat.point_bvh = Bvh::build(flat.points.len(), |i| {
            let p = flat.points[i].at;
            [p[0], p[1], p[0], p[1]]
        });
        let scene = Scene::default();
        let cands = pick_candidates(&flat, &scene, [50.0, 0.02], 0.5, &|_| true);
        assert!(cands.len() >= 2);
        // 最近的是点，其次是线，但都出现在重叠菜单里
        assert!(cands
            .iter()
            .any(|c| c.sel.kind == 0 && c.sel.handle == 0x10));
        assert!(cands
            .iter()
            .any(|c| c.sel.kind == 2 && c.sel.handle == 0x12));
        // 隐藏图层排除
        let hidden = pick_candidates(&flat, &scene, [50.0, 0.02], 0.5, &|l| l != 3);
        assert!(!hidden.iter().any(|c| c.sel.kind == 0));
    }

    #[test]
    fn builds_measurement_annotations() {
        let dist = make_measurement(1, &[[0.0, 0.0], [3.0, 4.0]]).unwrap();
        assert!(dist.text.contains("5.000"));
        let area = make_measurement(2, &[[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]]).unwrap();
        assert!(area.text.contains("面积 4.000"));
        let angle = make_measurement(3, &[[1.0, 0.0], [0.0, 0.0], [0.0, 1.0]]).unwrap();
        assert!(angle.text.contains("90.00"));
        let circle = make_measurement(4, &[[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]]).unwrap();
        assert!(circle.text.contains("R 1.000"));
        let poly = make_measurement(5, &[[0.0, 0.0], [3.0, 0.0], [3.0, 4.0]]).unwrap();
        assert!(poly.text.contains("总长 7.000"));
    }

    /// 惰性块几何拾取回归：用真实大样本（T3_NDJSON 指向 cv-cli scene 导出的 ndjson）验证
    /// pick_candidates 能命中按需展开的块内容。未设置环境变量时跳过。
    #[test]
    fn picks_lazy_block_geometry() {
        let Ok(path) = std::env::var("T3_NDJSON") else {
            eprintln!("skip: T3_NDJSON not set");
            return;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            eprintln!("skip: cannot read {path}");
            return;
        };
        let scene = cv_scene::parse_scene(&text).expect("parse scene");
        let flat = cv_flatten::flatten(&scene);
        let Some(lazy) = flat.lazy.as_ref() else {
            panic!("expected lazy geometry for {path}");
        };
        // 取全图包围盒，收集第一个可见惰性实例，确保其本地几何已展开。
        let b = flatten::flat_bounds(&flat).expect("bounds");
        let items = lazy.collect_visible(&scene, b, 1.0, 0.0, 64);
        assert!(!items.is_empty(), "no lazy items visible");
        let key = items[0].key;
        lazy.ensure_local(&scene, &key);
        // 提取第一条折线的世界端点后释放缓存借用，避免与后续 pick 的借用冲突。
        let (wa, wb) = {
            let cache = lazy.local_cache.borrow();
            let prims = cache.get(&key.cache_key()).expect("lazy prims");
            let pl = prims
                .polylines
                .iter()
                .find(|p| p.pts.len() >= 2)
                .expect("polyline");
            let xf = cv_flatten::xf_from_bits(&key.xf);
            (xf.apply(pl.pts[0]), xf.apply(pl.pts[1]))
        };
        let w = [(wa[0] + wb[0]) / 2.0, (wa[1] + wb[1]) / 2.0];
        let tol = 4.0f64.max(4.0 / 100.0);
        let cands = pick_candidates(&flat, &scene, w, tol, &|_| true);
        assert!(
            cands.iter().any(|c| c.sel.lazy == Some(key)),
            "expected lazy candidate near {:?}, got {} candidates",
            w,
            cands.len()
        );
        // 框选：包住整条折线的世界包围盒，必须选中该惰性折线。
        let wb = {
            let cache = lazy.local_cache.borrow();
            let prims = cache.get(&key.cache_key()).expect("lazy prims");
            let pl = prims
                .polylines
                .iter()
                .find(|p| p.pts.len() >= 2)
                .expect("polyline");
            let xf = cv_flatten::xf_from_bits(&key.xf);
            xf_bbox_local(&xf, pl.bbox)
        };
        let sel = pick_marquee(&flat, &scene, wb, &|_| true);
        assert!(
            sel.iter().any(|s| s.lazy == Some(key) && s.kind == 0),
            "marquee should select lazy polyline"
        );
    }

    /// 本地包围盒经实例变换后的世界包围盒（测试用，与 markup 内部 xf_bbox 等价）。
    fn xf_bbox_local(xf: &cv_render::Xform, b: [f64; 4]) -> [f64; 4] {
        let pts = [[b[0], b[1]], [b[2], b[1]], [b[0], b[3]], [b[2], b[3]]];
        let mut out = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for p in pts {
            let w = xf.apply(p);
            out[0] = out[0].min(w[0]);
            out[1] = out[1].min(w[1]);
            out[2] = out[2].max(w[0]);
            out[3] = out[3].max(w[1]);
        }
        out
    }
}

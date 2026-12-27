//! kurisucad-render：几何离散化、绘制批次、LOD、视口适配（DEV-DESIGN §5.6）。
//!
//! 只产出世界坐标折线，具体绘制由 kurisucad-app 的 egui 画布完成（CPU 路径，
//! 不依赖 GPU 特性，兼容 T450 等老机）。

use kurisucad_core::{Entity, EntityKind, Scene, View};
use std::f64::consts::TAU;

/// 2D 仿射变换（对齐 go-cad 的 Xform 语义）：先缩放，再旋转，再平移。
#[derive(Debug, Clone, Copy)]
pub struct Xform {
    pub sx: f64,
    pub sy: f64,
    pub cos: f64,
    pub sin: f64,
    pub tx: f64,
    pub ty: f64,
}

impl Xform {
    pub fn identity() -> Self {
        Xform {
            sx: 1.0,
            sy: 1.0,
            cos: 1.0,
            sin: 0.0,
            tx: 0.0,
            ty: 0.0,
        }
    }

    pub fn from_insert(at: [f64; 2], scale: [f64; 2], rot: f64) -> Self {
        Xform {
            sx: scale[0],
            sy: scale[1],
            cos: rot.cos(),
            sin: rot.sin(),
            tx: at[0],
            ty: at[1],
        }
    }

    pub fn apply(&self, p: [f64; 2]) -> [f64; 2] {
        [
            p[0] * self.sx * self.cos - p[1] * self.sy * self.sin + self.tx,
            p[0] * self.sx * self.sin + p[1] * self.sy * self.cos + self.ty,
        ]
    }

    /// 复合：结果 = self ∘ child（先 child，再 self）。
    pub fn compose(&self, child: &Xform) -> Xform {
        let cos = self.cos * child.cos - self.sin * child.sin;
        let sin = self.sin * child.cos + self.cos * child.sin;
        Xform {
            sx: self.sx * child.sx,
            sy: self.sy * child.sy,
            cos,
            sin,
            tx: self.tx + self.cos * self.sx * child.tx - self.sin * self.sy * child.ty,
            ty: self.ty + self.sin * self.sx * child.tx + self.cos * self.sy * child.ty,
        }
    }

    /// 缩放幅度（用于字号、线宽等标量随块缩放）。
    pub fn scale_mag(&self) -> f64 {
        (self.sx * self.sx + self.sy * self.sy).sqrt() / std::f64::consts::SQRT_2
    }

    /// 变换后的总旋转角。
    pub fn rotation(&self) -> f64 {
        self.sin.atan2(self.cos)
    }
}

/// 场景世界坐标包围盒（使用 meta.extmin/extmax；侧车已含块展开）。
pub fn scene_bounds(scene: &Scene) -> ([f64; 2], [f64; 2]) {
    let (min, max) = (scene.meta.extmin, scene.meta.extmax);
    let invalid =
        !(min[0].is_finite() && min[1].is_finite() && max[0].is_finite() && max[1].is_finite())
            || max[0] <= min[0]
            || max[1] <= min[1];
    if invalid {
        return ([0.0, 0.0], [1.0, 1.0]);
    }
    (min, max)
}

/// 让视口自适应全图：center 取包围盒中心，scale 使整图落入视口尺寸。
pub fn fit_view(scene: &Scene, viewport: [f64; 2]) -> View {
    let (min, max) = scene_bounds(scene);
    fit_bbox([min[0], min[1], max[0], max[1]], viewport)
}

/// 按世界坐标包围盒 [minx,miny,maxx,maxy] 自适应视口（用于跳转图框）。
/// 非有限值回退为 1×1 小区域，避免 NaN；逆序 min/max 自动交换。
pub fn fit_bbox(bbox: [f64; 4], viewport: [f64; 2]) -> View {
    let mut min = [bbox[0], bbox[1]];
    let mut max = [bbox[2], bbox[3]];
    for v in min.iter().chain(max.iter()) {
        if !v.is_finite() {
            min = [0.0, 0.0];
            max = [1.0, 1.0];
            break;
        }
    }
    if max[0] < min[0] {
        std::mem::swap(&mut min[0], &mut max[0]);
    }
    if max[1] < min[1] {
        std::mem::swap(&mut min[1], &mut max[1]);
    }
    let cx = (min[0] + max[0]) / 2.0;
    let cy = (min[1] + max[1]) / 2.0;
    let w = (max[0] - min[0]).max(1e-9);
    let h = (max[1] - min[1]).max(1e-9);
    let vw = viewport[0].max(1.0);
    let vh = viewport[1].max(1.0);
    View {
        center: [cx, cy],
        scale: ((vw / w).min(vh / h) * 0.92).clamp(1e-3, 1e5),
    }
}

/// 线段投影后的屏幕长度（像素）。
pub fn screen_length(a: [f64; 2], b: [f64; 2], view: &View) -> f32 {
    let pa = view.world_to_screen(a);
    let pb = view.world_to_screen(b);
    let dx = (pa[0] - pb[0]) as f64;
    let dy = (pa[1] - pb[1]) as f64;
    (dx * dx + dy * dy).sqrt() as f32
}

/// 按屏幕半径与扫角算圆弧离散段数（弦高误差约 0.5 px）。
pub fn arc_segments(radius_px: f64, sweep: f64) -> u32 {
    let sweep = sweep.abs().clamp(1e-6, TAU);
    let step = if radius_px > 1.0 {
        let c = (1.0 - 0.5 / radius_px).clamp(-1.0, 1.0);
        2.0 * c.acos()
    } else {
        sweep / 8.0
    };
    let n = (sweep / step.max(1e-3)).ceil();
    (n as u32).clamp(6, 720)
}

/// 圆弧离散点（世界坐标），含首尾端点。角度为弧度，从 +X 逆时针，
/// 若 `a1 <= a0` 自动补一圈（CAD 习惯）。
pub fn arc_points(center: [f64; 2], r: f64, a0: f64, a1: f64, radius_px: f64) -> Vec<[f64; 2]> {
    let mut sweep = a1 - a0;
    if sweep <= 0.0 {
        sweep += TAU;
    }
    let n = arc_segments(radius_px, sweep);
    let mut pts = Vec::with_capacity(n as usize + 1);
    for i in 0..=n {
        let t = a0 + sweep * (i as f64 / n as f64);
        pts.push([center[0] + r * t.cos(), center[1] + r * t.sin()]);
    }
    pts
}

/// 椭圆离散点（世界坐标）。`major` 为主轴向量（长度即长半轴），`ratio` 为短/长比。
pub fn ellipse_points(
    center: [f64; 2],
    major: [f64; 2],
    ratio: f64,
    a0: f64,
    a1: f64,
    radius_px: f64,
) -> Vec<[f64; 2]> {
    let mut sweep = a1 - a0;
    if sweep <= 0.0 {
        sweep += TAU;
    }
    let n = arc_segments(radius_px, sweep);
    let minor = [major[0] * ratio, major[1] * ratio];
    let mut pts = Vec::with_capacity(n as usize + 1);
    for i in 0..=n {
        let t = a0 + sweep * (i as f64 / n as f64);
        let (s, c) = (t.sin(), t.cos());
        // P = C + major*cos(t) + minor*sin(t)；minor 是 major 旋转 90° 再缩 ratio。
        let rot_minor = [-major[1] * ratio, major[0] * ratio];
        let _ = minor;
        pts.push([
            center[0] + major[0] * c + rot_minor[0] * s,
            center[1] + major[1] * c + rot_minor[1] * s,
        ]);
    }
    pts
}

/// 凸度段（p1→p2，bulge=tan(θ/4)）的离散点，含 p1 不含 p2。
pub fn bulge_points(p1: [f64; 2], p2: [f64; 2], bulge: f64, radius_px: f64) -> Vec<[f64; 2]> {
    if bulge.abs() < 1e-12 {
        return vec![p1];
    }
    let chord = ((p2[0] - p1[0]).powi(2) + (p2[1] - p1[1]).powi(2)).sqrt();
    if chord < 1e-12 {
        return vec![p1];
    }
    let theta = 4.0 * bulge.atan();
    let mid = [(p1[0] + p2[0]) / 2.0, (p1[1] + p2[1]) / 2.0];
    // 弦的单位法向（左转 90°）。
    let n = [-(p2[1] - p1[1]) / chord, (p2[0] - p1[0]) / chord];
    let offset = (chord / 2.0) * (1.0 - bulge * bulge) / (2.0 * bulge);
    let center = [mid[0] + n[0] * offset, mid[1] + n[1] * offset];
    let r = ((p1[0] - center[0]).powi(2) + (p1[1] - center[1]).powi(2)).sqrt();
    let a0 = (p1[1] - center[1]).atan2(p1[0] - center[0]);
    let nseg = arc_segments(radius_px, theta.abs());
    let mut out = Vec::with_capacity(nseg as usize);
    for i in 0..nseg {
        let t = a0 + theta * (i as f64 / nseg as f64);
        out.push([center[0] + r * t.cos(), center[1] + r * t.sin()]);
    }
    out
}

/// 多段线离散（含凸度、闭合），返回世界坐标折线。
pub fn polyline_points(
    closed: bool,
    pts: &[[f64; 2]],
    bulges: &[f64],
    radius_px: f64,
) -> Vec<[f64; 2]> {
    if pts.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(pts.len() * 2);
    out.push(pts[0]);
    let n = pts.len();
    let seg_count = if closed { n } else { n.saturating_sub(1) };
    for i in 0..seg_count {
        let p1 = pts[i];
        let p2 = pts[(i + 1) % n];
        let bulge = bulges.get(i).copied().unwrap_or(0.0);
        if bulge.abs() < 1e-12 {
            out.push(p2);
        } else {
            let fin = bulge_points(p1, p2, bulge, radius_px);
            out.extend(fin.into_iter().skip(1));
            out.push(p2);
        }
    }
    out
}

/// 单实体局部（未经 INSERT 变换）几何 → 若干条世界坐标折线。
/// 文本、点、块引用不在此函数返回折线（由绘制层单独处理）。
pub fn entity_polylines(e: &Entity, view_scale: f64) -> Vec<Vec<[f64; 2]>> {
    let mut out = Vec::new();
    entity_polylines_into(e, view_scale, &mut out);
    out
}

/// 同 [`entity_polylines`]，但写入调用方缓冲；`out` 里已有的外层 Vec 容量
/// 被保留（逐条实体复用，省掉每实体一次外层 `Vec` 分配）。
pub fn entity_polylines_into(e: &Entity, view_scale: f64, out: &mut Vec<Vec<[f64; 2]>>) {
    out.clear();
    match &e.kind {
        EntityKind::Line { p1, p2 } => out.push(vec![*p1, *p2]),
        EntityKind::Polyline {
            closed,
            pts,
            bulges,
        } => {
            let pts = polyline_points(*closed, pts, bulges, 0.0);
            if pts.len() >= 2 {
                out.push(pts);
            }
        }
        EntityKind::Arc { center, r, a0, a1 } => {
            let rpx = r * view_scale;
            out.push(arc_points(*center, *r, *a0, *a1, rpx));
        }
        EntityKind::Circle { center, r } => {
            let rpx = r * view_scale;
            out.push(arc_points(*center, *r, 0.0, TAU, rpx));
        }
        EntityKind::Ellipse {
            center,
            major,
            ratio,
            a0,
            a1,
        } => {
            let r = (major[0] * major[0] + major[1] * major[1]).sqrt();
            out.push(ellipse_points(
                *center,
                *major,
                *ratio,
                *a0,
                *a1,
                r * view_scale,
            ));
        }
        EntityKind::Spline { closed, pts } => {
            if pts.len() < 2 {
                return;
            }
            let mut v = pts.clone();
            if *closed {
                v.push(pts[0]);
            }
            out.push(v);
        }
        EntityKind::Solid { pts } => {
            if pts.len() < 2 {
                return;
            }
            let mut v = pts.clone();
            v.push(pts[0]);
            out.push(v);
        }
        EntityKind::Hatch { loops, .. } => {
            out.extend(loops.iter().filter(|l| l.len() >= 2).cloned());
        }
        EntityKind::Point { .. }
        | EntityKind::Text(_)
        | EntityKind::MText { .. }
        | EntityKind::Insert { .. }
        | EntityKind::Viewport { .. } => {}
    }
}

/// 固定分辨率的实体折线（加载时展平缓存用）：圆/椭圆整圈约 64 段，
/// 之后每帧只做视口变换，不再重复离散化。
pub fn entity_polylines_fixed(e: &Entity) -> Vec<Vec<[f64; 2]>> {
    let mut out = Vec::new();
    entity_polylines_fixed_into(e, &mut out);
    out
}

/// 同 [`entity_polylines_fixed`]，写入调用方缓冲（外层 `Vec` 容量复用）。
pub fn entity_polylines_fixed_into(e: &Entity, out: &mut Vec<Vec<[f64; 2]>>) {
    const R_PX: f64 = 103.7; // arc_segments 中整圈约 64 段
    match &e.kind {
        EntityKind::Polyline {
            closed,
            pts,
            bulges,
        } => {
            out.clear();
            let pts = polyline_points(*closed, pts, bulges, R_PX);
            if pts.len() >= 2 {
                out.push(pts);
            }
        }
        EntityKind::Arc { center, r, a0, a1 } => {
            out.clear();
            out.push(arc_points(*center, *r, *a0, *a1, R_PX));
        }
        EntityKind::Circle { center, r } => {
            out.clear();
            out.push(arc_points(*center, *r, 0.0, TAU, R_PX));
        }
        EntityKind::Ellipse {
            center,
            major,
            ratio,
            a0,
            a1,
        } => {
            out.clear();
            out.push(ellipse_points(*center, *major, *ratio, *a0, *a1, R_PX));
        }
        _ => entity_polylines_into(e, R_PX, out),
    }
}

/// 把整条折线变换到世界坐标（INSERT 展开用）。
pub fn transform_polyline(pts: &[[f64; 2]], xf: &Xform) -> Vec<[f64; 2]> {
    let mut out = Vec::with_capacity(pts.len());
    transform_polyline_into(pts, xf, &mut out);
    out
}

/// 同 [`transform_polyline`]，结果写入已有缓冲（复用容量，不新分配）。
pub fn transform_polyline_into(pts: &[[f64; 2]], xf: &Xform, out: &mut Vec<[f64; 2]>) {
    out.clear();
    out.extend(pts.iter().map(|p| xf.apply(*p)));
}

/// 原地变换：把点阵列就地换成世界坐标（逐点调用 `Xform::apply`，数值与
/// [`transform_polyline`] 完全一致，代价是省一次分配与拷贝）。
pub fn transform_polyline_in_place(pts: &mut [[f64; 2]], xf: &Xform) {
    for p in pts.iter_mut() {
        *p = xf.apply(*p);
    }
}

/// 线宽（1/100 mm）→ 屏幕像素档位：默认/细线 1px，中等（0.35–0.60 mm）2px，粗线 3px。
pub fn lineweight_px(lw_hundredths_mm: f32) -> f32 {
    if lw_hundredths_mm <= 35.0 {
        1.0
    } else if lw_hundredths_mm <= 60.0 {
        2.0
    } else {
        3.0
    }
}

/// 按线型名返回标准虚线 pattern（acadiso，单位 mm：正=实线，负=空白）。
/// CONTINUOUS / 空名返回 None（实线）；未识别的自定义线型按 DASHED 处理。
pub fn linetype_pattern(name: &str) -> Option<Vec<f32>> {
    linetype_pattern_static(name).map(|p| p.to_vec())
}

/// 同 [`linetype_pattern`]，但返回静态表切片，不分配内存。
/// 逐帧绘制路径对每条折线都要查一次线型，这里不改动匹配规则：
/// 只把「大写化 + 分配 Vec」换成无分配的 ASCII 大小写无关比较。
pub fn linetype_pattern_static(name: &str) -> Option<&'static [f32]> {
    let trimmed = name.trim().as_bytes();
    if trimmed.is_empty() {
        return None;
    }
    if eq_ascii_ci(trimmed, b"BYLAYER") || eq_ascii_ci(trimmed, b"BYBLOCK") {
        return None;
    }
    // 去掉尾部的比例数字（如 DASHED2 / HIDDEN2）后再匹配。
    let mut end = trimmed.len();
    while end > 0 && trimmed[end - 1].is_ascii_digit() {
        end -= 1;
    }
    let base = &trimmed[..end];
    if eq_ascii_ci(base, b"CONTINUOUS")
        || eq_ascii_ci(base, b"CONTINOUS")
        || eq_ascii_ci(base, b"SOLID")
    {
        return None;
    }
    let pat: &'static [f32] = if eq_ascii_ci(base, b"HIDDEN") {
        &[6.35, -3.175]
    } else if eq_ascii_ci(base, b"CENTER") {
        &[50.8, -12.7, 12.7, -12.7]
    } else if eq_ascii_ci(base, b"DASHDOT") {
        &[12.7, -6.35, 0.0, -6.35]
    } else if eq_ascii_ci(base, b"DOT") {
        &[0.0, -6.35]
    } else if eq_ascii_ci(base, b"PHANTOM") {
        &[63.5, -12.7, 12.7, -12.7, 12.7, -12.7]
    } else if eq_ascii_ci(base, b"DIVIDE") {
        &[12.7, -6.35, 0.0, -6.35, 0.0, -6.35]
    } else if eq_ascii_ci(base, b"BORDER") {
        &[12.7, -6.35, 12.7, -6.35]
    } else if eq_ascii_ci(base, b"DASHED") {
        &[12.7, -6.35]
    } else {
        // 未知自定义线型：显式实线名（含 CONTINUOUS/SOLID）按实线，其余按虚线兜底。
        if contains_ascii_ci(trimmed, b"CONTINUOUS")
            || contains_ascii_ci(trimmed, b"CONTINOUS")
            || contains_ascii_ci(trimmed, b"SOLID")
        {
            return None;
        }
        &[12.7, -6.35]
    };
    Some(pat)
}

fn eq_ascii_ci(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.eq_ignore_ascii_case(y))
}

fn contains_ascii_ci(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len().max(1))
        .any(|w| w.len() == needle.len() && eq_ascii_ci(w, needle))
}

/// 把世界单位（mm）的 pattern 换算为屏幕像素：随缩放缩放，并做可见性钳制——
/// 周期小于 6px 时整体放大到 6px（否则远看会糊成灰线/实线），单段上限 80px。
pub fn dash_px(pattern: &[f32], scale: f64) -> Vec<f32> {
    let mut px: Vec<f32> = Vec::with_capacity(pattern.len());
    dash_px_into(pattern, scale, &mut px);
    px
}

/// 同 [`dash_px`]，结果写入已有缓冲（逐帧绘制时复用同一条缓冲，不新分配）。
pub fn dash_px_into(pattern: &[f32], scale: f64, px: &mut Vec<f32>) {
    px.clear();
    let s = scale.max(0.0) as f32;
    for v in pattern {
        let a = v.abs() * s;
        let signed = if *v < 0.0 { -a } else { a };
        px.push(signed.clamp(-80.0, 80.0));
    }
    let period: f32 = px.iter().map(|v| v.abs()).sum();
    if period > 1e-6 && period < 6.0 {
        let k = 6.0 / period;
        for v in px.iter_mut() {
            *v = (*v * k).clamp(-80.0, 80.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurisucad_core::EntityKind;

    #[test]
    fn fits_view_to_scene() {
        let mut scene = Scene::default();
        scene.meta.extmin = [0.0, 0.0];
        scene.meta.extmax = [1000.0, 1000.0];
        let view = fit_view(&scene, [1000.0, 1000.0]);
        assert_eq!(view.center, [500.0, 500.0]);
        assert!(view.scale > 0.0);
    }

    #[test]
    fn fit_bbox_handles_invalid_and_reversed_input() {
        // 非有限值回退为 1×1 小区域，不产生 NaN。
        let v = fit_bbox([f64::NAN, 0.0, 10.0, 10.0], [800.0, 600.0]);
        assert!(v.center.iter().all(|c| c.is_finite()));
        assert!(v.scale.is_finite() && v.scale > 0.0);

        // 逆序 min/max 自动交换。
        let r = fit_bbox([10.0, 10.0, 0.0, 0.0], [800.0, 600.0]);
        assert_eq!(r.center, [5.0, 5.0]);
        assert!(r.scale.is_finite() && r.scale > 0.0);
    }

    #[test]
    fn composes_insert_transform() {
        let parent = Xform::from_insert([10.0, 20.0], [2.0, 2.0], 0.0);
        let child = Xform::from_insert([1.0, 1.0], [1.0, 1.0], 0.0);
        let c = parent.compose(&child);
        let p = c.apply([0.0, 0.0]);
        // child 把原点平移到 (1,1)，parent 再缩放 2 平移 (10,20) → (12,22)
        assert!((p[0] - 12.0).abs() < 1e-9 && (p[1] - 22.0).abs() < 1e-9);
    }

    #[test]
    fn arc_points_endpoints_match() {
        let pts = arc_points([0.0, 0.0], 10.0, 0.0, std::f64::consts::FRAC_PI_2, 10.0);
        let first = pts[0];
        let last = *pts.last().unwrap();
        assert!((first[0] - 10.0).abs() < 1e-9 && first[1].abs() < 1e-9);
        assert!(last[0].abs() < 1e-9 && (last[1] - 10.0).abs() < 1e-9);
    }

    #[test]
    fn bulge_semicircle_goes_through_mid() {
        // p1=(0,0) → p2=(10,0)，bulge=1：逆时针半圆，经过 (5,-5)。
        let pts = bulge_points([0.0, 0.0], [10.0, 0.0], 1.0, 100.0);
        let min_y = pts.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
        assert!((min_y + 5.0).abs() < 1e-6, "min_y={min_y}");
    }

    #[test]
    fn tessellates_line_entity() {
        let e = Entity {
            handle: 1,
            layer: 0,
            color: None,
            linetype: None,
            lineweight: None,
            kind: EntityKind::Line {
                p1: [0.0, 0.0],
                p2: [1.0, 1.0],
            },
        };
        let polys = entity_polylines(&e, 1.0);
        assert_eq!(polys.len(), 1);
        assert_eq!(polys[0], vec![[0.0, 0.0], [1.0, 1.0]]);
    }

    #[test]
    fn fit_view_handles_degenerate_single_axis() {
        let mut scene = Scene::default();
        scene.meta.extmin = [0.0, 0.0];
        scene.meta.extmax = [0.0, 100.0];
        let v = fit_view(&scene, [800.0, 600.0]);
        assert!(v.scale.is_finite() && v.scale > 0.0);
        let _ = [v.center[0] + v.center[1]];
    }

    #[test]
    fn lineweight_maps_to_three_tiers() {
        assert_eq!(lineweight_px(-3.0), 1.0);
        assert_eq!(lineweight_px(25.0), 1.0);
        assert_eq!(lineweight_px(50.0), 2.0);
        assert_eq!(lineweight_px(100.0), 3.0);
    }

    #[test]
    fn linetype_patterns_and_fallback() {
        assert!(linetype_pattern("CONTINUOUS").is_none());
        assert!(linetype_pattern("byLayer").is_none());
        assert!(linetype_pattern("DASHED").is_some());
        assert!(linetype_pattern("HIDDEN").is_some());
        assert!(linetype_pattern("自定义线型").is_some());
    }

    /// 无分配版线型查表必须与旧版（大写化 + 分配 Vec）逐项等价。
    #[test]
    fn static_linetype_matches_allocating_version() {
        let names = [
            "",
            " ",
            "CONTINUOUS",
            "continuous",
            " Continuous ",
            "CONTINOUS",
            "SOLID",
            "BYLAYER",
            "bylayer",
            "BYBLOCK",
            "DASHED",
            "DASHED2",
            "dashed10",
            "HIDDEN",
            "Hidden2",
            "CENTER",
            "CENTER2",
            "DASHDOT",
            "DOT",
            "PHANTOM",
            "DIVIDE",
            "BORDER",
            "MY-CONTINUOUS-LINE",
            "my-solid",
            "自定义线型",
            "ANSI31",
            "123",
        ];
        for n in names {
            assert_eq!(
                linetype_pattern(n),
                linetype_pattern_static(n).map(|p| p.to_vec()),
                "name={n:?}"
            );
        }
    }

    /// 复用缓冲版 dash_px 必须与分配版位级一致（含缩放极小/极大的钳制分支）。
    #[test]
    fn dash_px_into_matches_allocating_version() {
        let pat = linetype_pattern_static("DASHED").unwrap();
        let mut buf: Vec<f32> = Vec::new();
        for scale in [0.0, 1e-6, 0.001, 0.05, 0.3, 0.7, 1.0, 2.5, 100.0, 1e6] {
            dash_px_into(pat, scale, &mut buf);
            let a = dash_px(pat, scale);
            assert_eq!(a.len(), buf.len());
            for (x, y) in a.iter().zip(buf.iter()) {
                assert_eq!(x.to_bits(), y.to_bits(), "scale={scale}");
            }
        }
    }

    /// 原地变换与分配版位级一致。
    #[test]
    fn transform_in_place_matches_allocating_version() {
        let xf = Xform::from_insert([12.5, -7.25], [1.7, 0.6], 0.42);
        let pts = vec![[0.0, 0.0], [3.5, -2.25], [100.0, 42.0]];
        let expect = transform_polyline(&pts, &xf);
        let mut got = pts.clone();
        transform_polyline_in_place(&mut got, &xf);
        for (a, b) in expect.iter().zip(got.iter()) {
            assert_eq!(a[0].to_bits(), b[0].to_bits());
            assert_eq!(a[1].to_bits(), b[1].to_bits());
        }
        let mut into = Vec::with_capacity(16);
        transform_polyline_into(&pts, &xf, &mut into);
        assert_eq!(into, expect);
    }

    /// `_into` 变体复用缓冲后，同一实体重复展开必须得到同样结果（残留数据不得串味）。
    #[test]
    fn entity_polylines_into_reuses_buffer_without_leaking() {
        let ents = vec![
            Entity {
                handle: 1,
                layer: 0,
                color: None,
                linetype: None,
                lineweight: None,
                kind: EntityKind::Line {
                    p1: [0.0, 0.0],
                    p2: [1.0, 1.0],
                },
            },
            Entity {
                handle: 2,
                layer: 0,
                color: None,
                linetype: None,
                lineweight: None,
                kind: EntityKind::Circle {
                    center: [5.0, 5.0],
                    r: 2.0,
                },
            },
            Entity {
                handle: 3,
                layer: 0,
                color: None,
                linetype: None,
                lineweight: None,
                kind: EntityKind::Point { at: [1.0, 2.0] },
            },
            Entity {
                handle: 4,
                layer: 0,
                color: None,
                linetype: None,
                lineweight: None,
                kind: EntityKind::Polyline {
                    closed: true,
                    pts: vec![[0.0, 0.0], [4.0, 0.0], [4.0, 3.0]],
                    bulges: vec![0.0, 0.0, 0.0],
                },
            },
        ];
        let mut buf: Vec<Vec<[f64; 2]>> = Vec::new();
        let mut fixed_buf: Vec<Vec<[f64; 2]>> = Vec::new();
        for e in &ents {
            entity_polylines_into(e, 1.0, &mut buf);
            assert_eq!(buf, entity_polylines(e, 1.0), "handle {}", e.handle);
            entity_polylines_fixed_into(e, &mut fixed_buf);
            assert_eq!(fixed_buf, entity_polylines_fixed(e), "handle {}", e.handle);
        }
    }

    #[test]
    fn dash_px_scales_and_clamps() {
        let p = linetype_pattern("DASHED").unwrap();
        // 缩放到很大时单段不超过 80px
        let big = dash_px(&p, 100.0);
        assert!(big.iter().all(|v| v.abs() <= 80.0));
        // 缩放到很小时周期至少放大到 6px
        let small = dash_px(&p, 0.001);
        let period: f32 = small.iter().map(|v| v.abs()).sum();
        assert!(period >= 6.0 - 1e-4, "period={period}");
        assert!((small[0]).abs() > 0.0 && small[1] < 0.0);
    }
}

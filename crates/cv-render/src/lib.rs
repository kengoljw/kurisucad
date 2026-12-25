//! cv-render：几何离散化、绘制批次、LOD、视口适配（DEV-DESIGN §5.6）。
//!
//! 只产出世界坐标折线，具体绘制由 cv-app 的 egui 画布完成（CPU 路径，
//! 不依赖 GPU 特性，兼容 T450 等老机）。

use cv_core::{Entity, EntityKind, Scene, View};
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
    let invalid = !(min[0].is_finite() && min[1].is_finite() && max[0].is_finite() && max[1].is_finite())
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
pub fn polyline_points(closed: bool, pts: &[[f64; 2]], bulges: &[f64], radius_px: f64) -> Vec<[f64; 2]> {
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
    match &e.kind {
        EntityKind::Line { p1, p2 } => vec![vec![*p1, *p2]],
        EntityKind::Polyline { closed, pts, bulges } => {
            let pts = polyline_points(*closed, pts, bulges, 0.0);
            if pts.len() >= 2 {
                vec![pts]
            } else {
                vec![]
            }
        }
        EntityKind::Arc { center, r, a0, a1 } => {
            let rpx = r * view_scale;
            let pts = arc_points(*center, *r, *a0, *a1, rpx);
            vec![pts]
        }
        EntityKind::Circle { center, r } => {
            let rpx = r * view_scale;
            vec![arc_points(*center, *r, 0.0, TAU, rpx)]
        }
        EntityKind::Ellipse {
            center,
            major,
            ratio,
            a0,
            a1,
        } => {
            let r = (major[0] * major[0] + major[1] * major[1]).sqrt();
            vec![ellipse_points(*center, *major, *ratio, *a0, *a1, r * view_scale)]
        }
        EntityKind::Spline { closed, pts } => {
            if pts.len() < 2 {
                return vec![];
            }
            let mut v = pts.clone();
            if *closed {
                v.push(pts[0]);
            }
            vec![v]
        }
        EntityKind::Solid { pts } => {
            if pts.len() < 2 {
                return vec![];
            }
            let mut v = pts.clone();
            v.push(pts[0]);
            vec![v]
        }
        EntityKind::Hatch { loops, .. } => loops
            .iter()
            .filter(|l| l.len() >= 2)
            .cloned()
            .collect(),
        EntityKind::Point { .. }
        | EntityKind::Text(_)
        | EntityKind::MText { .. }
        | EntityKind::Insert { .. }
        | EntityKind::Viewport { .. } => vec![],
    }
}

/// 固定分辨率的实体折线（加载时展平缓存用）：圆/椭圆整圈约 64 段，
/// 之后每帧只做视口变换，不再重复离散化。
pub fn entity_polylines_fixed(e: &Entity) -> Vec<Vec<[f64; 2]>> {
    const R_PX: f64 = 103.7; // arc_segments 中整圈约 64 段
    match &e.kind {
        EntityKind::Polyline { closed, pts, bulges } => {
            let pts = polyline_points(*closed, pts, bulges, R_PX);
            if pts.len() >= 2 {
                vec![pts]
            } else {
                vec![]
            }
        }
        EntityKind::Arc { center, r, a0, a1 } => {
            vec![arc_points(*center, *r, *a0, *a1, R_PX)]
        }
        EntityKind::Circle { center, r } => {
            vec![arc_points(*center, *r, 0.0, TAU, R_PX)]
        }
        EntityKind::Ellipse { center, major, ratio, a0, a1 } => {
            vec![ellipse_points(*center, *major, *ratio, *a0, *a1, R_PX)]
        }
        _ => entity_polylines(e, R_PX),
    }
}

/// 把整条折线变换到世界坐标（INSERT 展开用）。
pub fn transform_polyline(pts: &[[f64; 2]], xf: &Xform) -> Vec<[f64; 2]> {
    pts.iter().map(|p| xf.apply(*p)).collect()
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
    let up = name.trim().to_ascii_uppercase();
    if up.is_empty() || up == "BYLAYER" || up == "BYBLOCK" {
        return None;
    }
    // 去掉尾部的比例数字（如 DASHED2 / HIDDEN2）后再匹配。
    let base = up.trim_end_matches(|c: char| c.is_ascii_digit());
    if base == "CONTINUOUS" || base == "CONTINOUS" || base == "SOLID" {
        return None;
    }
    let pat: &[f32] = match base {
        "HIDDEN" => &[6.35, -3.175],
        "CENTER" => &[50.8, -12.7, 12.7, -12.7],
        "DASHDOT" => &[12.7, -6.35, 0.0, -6.35],
        "DOT" => &[0.0, -6.35],
        "PHANTOM" => &[63.5, -12.7, 12.7, -12.7, 12.7, -12.7],
        "DIVIDE" => &[12.7, -6.35, 0.0, -6.35, 0.0, -6.35],
        "BORDER" => &[12.7, -6.35, 12.7, -6.35],
        "DASHED" => &[12.7, -6.35],
        _ => {
            // 未知自定义线型：显式实线名（含 CONTINUOUS/SOLID）按实线，其余按虚线兜底。
            if up.contains("CONTINUOUS") || up.contains("CONTINOUS") || up.contains("SOLID") {
                return None;
            }
            &[12.7, -6.35]
        }
    };
    Some(pat.to_vec())
}

/// 把世界单位（mm）的 pattern 换算为屏幕像素：随缩放缩放，并做可见性钳制——
/// 周期小于 6px 时整体放大到 6px（否则远看会糊成灰线/实线），单段上限 80px。
pub fn dash_px(pattern: &[f32], scale: f64) -> Vec<f32> {
    let s = scale.max(0.0) as f32;
    let mut px: Vec<f32> = pattern
        .iter()
        .map(|v| {
            let a = v.abs() * s;
            let signed = if *v < 0.0 { -a } else { a };
            signed.clamp(-80.0, 80.0)
        })
        .collect();
    let period: f32 = px.iter().map(|v| v.abs()).sum();
    if period > 1e-6 && period < 6.0 {
        let k = 6.0 / period;
        for v in &mut px {
            *v = (*v * k).clamp(-80.0, 80.0);
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;
    use cv_core::EntityKind;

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

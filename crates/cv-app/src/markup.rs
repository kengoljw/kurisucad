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
pub fn pick_candidates(
    flat: &flatten::FlatScene,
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
            .find(|c| c.sel.kind == sel.kind && c.sel.index == sel.index)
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
                },
                tol2,
                2,
            );
        }
    });
    out.sort_by(|a, b| {
        a.d2.total_cmp(&b.d2)
            .then_with(|| a.prio.cmp(&b.prio))
            .then_with(|| a.sel.kind.cmp(&b.sel.kind))
            .then_with(|| a.sel.index.cmp(&b.sel.index))
    });
    out
}

/// 画布拾取：取最优候选（保留给快捷键/测试使用）。
#[allow(dead_code)]
pub fn pick_entity(
    flat: &flatten::FlatScene,
    w: [f64; 2],
    tol: f64,
    visible: &dyn Fn(u16) -> bool,
) -> Option<Selection> {
    pick_candidates(flat, w, tol, visible)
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
    let detail = match sel.kind {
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

/// 选中对象的屏幕/悬浮工具条定位用世界包围盒。
pub fn selection_bbox(flat: &flatten::FlatScene, sel: Selection) -> Option<[f64; 4]> {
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

/// 显示选中对象高亮（画在帧缓存形状之后）：亮橙描边、节点标记、外框与标签。
pub fn draw_selection(
    painter: &Painter,
    center: Pos2,
    view: &View,
    flat: &flatten::FlatScene,
    sel: Selection,
    label: Option<&str>,
) {
    let accent = SELECTION_COLOR;
    let casing = Color32::from_black_alpha(185);
    let stroke = Stroke::new(2.6, accent);
    let mut sel_bbox: Option<Rect> = None;
    match sel.kind {
        0 => {
            if let Some(pl) = flat.polylines.get(sel.index) {
                let pts: Vec<Pos2> = pl
                    .pts
                    .iter()
                    .map(|p| world_to_pos(center, view, *p))
                    .collect();
                let closed = pl.pts.len() > 3
                    && dist2(pl.pts[0], *pl.pts.last().unwrap_or(&pl.pts[0])) < 1e-18;
                draw_highlight_line(painter, pts, closed);
                sel_bbox = Some(bbox_screen(center, view, pl.bbox));
            }
        }
        1 => {
            if let Some(ft) = flat.texts.get(sel.index) {
                let r = bbox_screen(center, view, ft.bbox);
                let clip = painter.clip_rect();
                let wash_ok = r.width() < 1400.0
                    && r.height() < 900.0
                    && r.width() * r.height() < clip.width() * clip.height() * 0.45;
                if wash_ok {
                    let wash =
                        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 46);
                    painter.rect_filled(r.expand(3.0), 2.0, wash);
                }
                painter.rect_stroke(
                    r.expand(3.0),
                    2.0,
                    Stroke::new(5.0, casing),
                    egui::StrokeKind::Middle,
                );
                painter.rect_stroke(
                    r.expand(3.0),
                    2.0,
                    Stroke::new(2.6, accent),
                    egui::StrokeKind::Middle,
                );
                for c in [
                    r.left_top() - Vec2::splat(3.0),
                    r.right_top() + Vec2::new(3.0, -3.0),
                    r.right_bottom() + Vec2::splat(3.0),
                    r.left_bottom() + Vec2::new(-3.0, 3.0),
                ] {
                    painter.rect_filled(Rect::from_center_size(c, Vec2::splat(6.0)), 0.0, accent);
                }
                sel_bbox = Some(r);
            }
        }
        2 => {
            if let Some(pt) = flat.points.get(sel.index) {
                let p = world_to_pos(center, view, pt.at);
                let ring = Rect::from_center_size(p, Vec2::splat(15.0));
                painter.rect_stroke(
                    ring,
                    2.0,
                    Stroke::new(5.0, casing),
                    egui::StrokeKind::Middle,
                );
                painter.rect_stroke(ring, 2.0, stroke, egui::StrokeKind::Middle);
                let cross = [
                    [p - Vec2::new(13.0, 0.0), p + Vec2::new(13.0, 0.0)],
                    [p - Vec2::new(0.0, 13.0), p + Vec2::new(0.0, 13.0)],
                ];
                for seg in cross {
                    painter.line_segment(seg, Stroke::new(4.6, casing));
                    painter.line_segment(seg, stroke);
                }
                sel_bbox = Some(ring);
            }
        }
        3 => {
            if let Some(fill) = flat.fills.get(sel.index) {
                let b = bbox_screen(center, view, fill.bbox);
                let clip = painter.clip_rect();
                if b.width() * b.height() < clip.width() * clip.height() * 0.45 {
                    let wash =
                        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 34);
                    painter.rect_filled(b, 0.0, wash);
                }
                for lp in &fill.loops {
                    let pts: Vec<Pos2> =
                        lp.iter().map(|p| world_to_pos(center, view, *p)).collect();
                    draw_highlight_line(painter, pts, true);
                }
                sel_bbox = Some(b);
            }
        }
        _ => {}
    }
    if let Some(rect) = sel_bbox {
        painter.rect_stroke(
            rect.expand(4.0),
            2.0,
            Stroke::new(
                1.2,
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 190),
            ),
            egui::StrokeKind::Middle,
        );
        if let Some(text) = label {
            if !text.is_empty() {
                let galley = painter.layout_no_wrap(
                    text.to_string(),
                    FontId::proportional(12.0),
                    Color32::BLACK,
                );
                let size = galley.size() + Vec2::new(12.0, 5.0);
                let clip = painter.clip_rect();
                let mut pos = Pos2::new(rect.min.x - 4.0, rect.min.y - size.y - 6.0);
                if pos.y < clip.top() + 2.0 {
                    pos.y = rect.max.y + 6.0;
                }
                if pos.x < clip.left() + 2.0 {
                    pos.x = clip.left() + 2.0;
                }
                if pos.x + size.x > clip.right() - 2.0 {
                    pos.x = (clip.right() - size.x - 2.0).max(clip.left() + 2.0);
                }
                let chip = Rect::from_min_size(pos, size);
                painter.rect_filled(chip, 3.0, accent);
                painter.rect_stroke(
                    chip,
                    3.0,
                    Stroke::new(1.0, Color32::from_black_alpha(150)),
                    egui::StrokeKind::Middle,
                );
                painter.galley(chip.min + Vec2::new(6.0, 2.0), galley, Color32::BLACK);
            }
        }
    }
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
        let sel = pick_entity(&flat, [50.0, 0.05], 0.5, &|_| true).unwrap();
        assert_eq!(sel.kind, 0);
        assert_eq!(sel.layer, 3);
        assert_eq!(sel.handle, 0x10);
        // 中点优先级高于最近点
        assert_eq!(find_snap(&flat, [50.0, 0.1], 0.5), Some([50.0, 0.0]));
        // 隐藏图层不可拾取
        assert!(pick_entity(&flat, [50.0, 0.05], 0.5, &|l| l != 3).is_none());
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
        let cands = pick_candidates(&flat, [50.0, 0.02], 0.5, &|_| true);
        assert!(cands.len() >= 2);
        // 最近的是点，其次是线，但都出现在重叠菜单里
        assert!(cands
            .iter()
            .any(|c| c.sel.kind == 0 && c.sel.handle == 0x10));
        assert!(cands
            .iter()
            .any(|c| c.sel.kind == 2 && c.sel.handle == 0x12));
        // 隐藏图层排除
        let hidden = pick_candidates(&flat, [50.0, 0.02], 0.5, &|l| l != 3);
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
}

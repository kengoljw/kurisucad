//! kurisucad-measure：距离 / 折线长 / 面积 / 坐标测量，端点吸附（DEV-DESIGN §5.7）。

/// 两点距离。
pub fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    (dx * dx + dy * dy).sqrt()
}

/// 两点间的增量与角度（角度以弧度，从 +X 逆时针）。
pub fn delta_and_angle(a: [f64; 2], b: [f64; 2]) -> ([f64; 2], f64) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    ([dx, dy], dy.atan2(dx))
}

/// 折线总长（逐段累加）。
pub fn polyline_length(pts: &[[f64; 2]], closed: bool) -> f64 {
    let mut len = 0.0;
    for w in pts.windows(2) {
        len += distance(w[0], w[1]);
    }
    if closed && pts.len() > 2 {
        len += distance(pts[pts.len() - 1], pts[0]);
    }
    len
}

/// 闭合多边形面积（鞋带公式，绝对值）。
pub fn polygon_area(pts: &[[f64; 2]]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..pts.len() {
        let j = (i + 1) % pts.len();
        sum += pts[i][0] * pts[j][1] - pts[j][0] * pts[i][1];
    }
    (sum / 2.0).abs()
}

/// 多边形面积加权质心（鞋带公式；退化/非有限输入回退为顶点均值）。
pub fn polygon_centroid(pts: &[[f64; 2]]) -> [f64; 2] {
    if pts.is_empty() {
        return [0.0, 0.0];
    }
    let n = pts.len();
    let fallback = || {
        [
            pts.iter().map(|p| p[0]).sum::<f64>() / n as f64,
            pts.iter().map(|p| p[1]).sum::<f64>() / n as f64,
        ]
    };
    if n < 3 {
        return fallback();
    }
    let mut a2 = 0.0;
    let mut cx = 0.0;
    let mut cy = 0.0;
    for i in 0..n {
        let j = (i + 1) % n;
        let cross = pts[i][0] * pts[j][1] - pts[j][0] * pts[i][1];
        a2 += cross;
        cx += (pts[i][0] + pts[j][0]) * cross;
        cy += (pts[i][1] + pts[j][1]) * cross;
    }
    if !a2.is_finite() || a2.abs() < 1e-12 {
        return fallback();
    }
    let c = [cx / (3.0 * a2), cy / (3.0 * a2)];
    if c[0].is_finite() && c[1].is_finite() {
        c
    } else {
        fallback()
    }
}

/// 三点夹角（顶点为 vertex，从 vertex→a 到 vertex→c 的较小夹角，单位度）。
pub fn angle_deg(a: [f64; 2], vertex: [f64; 2], c: [f64; 2]) -> f64 {
    let v1 = [a[0] - vertex[0], a[1] - vertex[1]];
    let v2 = [c[0] - vertex[0], c[1] - vertex[1]];
    let l1 = (v1[0] * v1[0] + v1[1] * v1[1]).sqrt();
    let l2 = (v2[0] * v2[0] + v2[1] * v2[1]).sqrt();
    if l1 < 1e-12 || l2 < 1e-12 {
        return 0.0;
    }
    let cos = ((v1[0] * v2[0] + v1[1] * v2[1]) / (l1 * l2)).clamp(-1.0, 1.0);
    cos.acos().to_degrees()
}

/// 三点定圆（外接圆）：返回 (圆心, 半径)；共线/退化返回 None。
pub fn circumcircle(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<([f64; 2], f64)> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if !d.is_finite() || d.abs() < 1e-12 {
        return None;
    }
    let aa = a[0] * a[0] + a[1] * a[1];
    let bb = b[0] * b[0] + b[1] * b[1];
    let cc = c[0] * c[0] + c[1] * c[1];
    let ux = (aa * (b[1] - c[1]) + bb * (c[1] - a[1]) + cc * (a[1] - b[1])) / d;
    let uy = (aa * (c[0] - b[0]) + bb * (a[0] - c[0]) + cc * (b[0] - a[0])) / d;
    let center = [ux, uy];
    if !center[0].is_finite() || !center[1].is_finite() {
        return None;
    }
    let r = distance(center, a);
    if !r.is_finite() || r <= 0.0 {
        return None;
    }
    Some((center, r))
}

/// 点到线段的最近点及距离平方（拾取/吸附用）。
pub fn point_to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> (f64, [f64; 2]) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-24 {
        return ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2), a);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0);
    let q = [a[0] + t * dx, a[1] + t * dy];
    ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2), q)
}

/// 端点吸附：在候选点集中找距 p 最近、且落在容差内的点。
pub fn snap(p: [f64; 2], candidates: &[[f64; 2]], tolerance: f64) -> Option<[f64; 2]> {
    candidates
        .iter()
        .copied()
        .map(|c| (c, distance(p, c)))
        .filter(|(_, d)| d.is_finite() && *d <= tolerance)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(c, _)| c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_distance() {
        assert!((distance([0.0, 0.0], [3.0, 4.0]) - 5.0).abs() < 1e-9);
    }

    #[test]
    fn measures_polygon_area() {
        // 单位正方形。
        let sq = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        assert!((polygon_area(&sq) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn snap_ignores_nan_candidates() {
        let pts = [[f64::NAN, 0.0], [0.0, 0.0], [10.0, 0.0]];
        assert_eq!(snap([0.1, 0.05], &pts, 0.5), Some([0.0, 0.0]));
    }

    #[test]
    fn centroid_of_l_shape_stays_inside() {
        // L 形：去掉右上角的正方形
        let l = [
            [0.0, 0.0],
            [2.0, 0.0],
            [2.0, 1.0],
            [1.0, 1.0],
            [1.0, 2.0],
            [0.0, 2.0],
        ];
        let c = polygon_centroid(&l);
        // 面积 3，质心 x=y=5/6；落在 L 形内部（x<1 或 y<1 区域）
        assert!(
            (c[0] - 5.0 / 6.0).abs() < 1e-9 && (c[1] - 5.0 / 6.0).abs() < 1e-9,
            "c={c:?}"
        );
        assert!(c[0] < 1.0 && c[1] < 1.0);
    }

    #[test]
    fn snaps_to_endpoint() {
        let pts = [[0.0, 0.0], [10.0, 0.0]];
        assert_eq!(snap([0.1, 0.05], &pts, 0.5), Some([0.0, 0.0]));
        assert_eq!(snap([5.0, 5.0], &pts, 0.5), None);
    }

    #[test]
    fn measures_angle_and_circle() {
        let deg = angle_deg([1.0, 0.0], [0.0, 0.0], [0.0, 1.0]);
        assert!((deg - 90.0).abs() < 1e-6);
        let (c, r) = circumcircle([1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]).unwrap();
        assert!(c[0].abs() < 1e-9 && c[1].abs() < 1e-9);
        assert!((r - 1.0).abs() < 1e-9);
        assert!(circumcircle([0.0, 0.0], [1.0, 1.0], [2.0, 2.0]).is_none());
    }

    #[test]
    fn projects_to_segment() {
        let (d2, q) = point_to_segment([5.0, 3.0], [0.0, 0.0], [10.0, 0.0]);
        assert!((d2 - 9.0).abs() < 1e-9);
        assert!((q[0] - 5.0).abs() < 1e-9 && q[1].abs() < 1e-9);
    }
}

//! cv-measure：距离 / 折线长 / 面积 / 坐标测量，端点吸附（DEV-DESIGN §5.7）。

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
        let l = [[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [1.0, 1.0], [1.0, 2.0], [0.0, 2.0]];
        let c = polygon_centroid(&l);
        // 面积 3，质心 x=y=5/6；落在 L 形内部（x<1 或 y<1 区域）
        assert!((c[0] - 5.0 / 6.0).abs() < 1e-9 && (c[1] - 5.0 / 6.0).abs() < 1e-9, "c={c:?}");
        assert!(c[0] < 1.0 && c[1] < 1.0);
    }

    #[test]
    fn snaps_to_endpoint() {
        let pts = [[0.0, 0.0], [10.0, 0.0]];
        assert_eq!(snap([0.1, 0.05], &pts, 0.5), Some([0.0, 0.0]));
        assert_eq!(snap([5.0, 5.0], &pts, 0.5), None);
    }
}

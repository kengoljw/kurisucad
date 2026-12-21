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

/// 端点吸附：在候选点集中找距 p 最近、且落在容差内的点。
pub fn snap(p: [f64; 2], candidates: &[[f64; 2]], tolerance: f64) -> Option<[f64; 2]> {
    candidates
        .iter()
        .copied()
        .map(|c| (c, distance(p, c)))
        .filter(|(_, d)| *d <= tolerance)
        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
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
    fn snaps_to_endpoint() {
        let pts = [[0.0, 0.0], [10.0, 0.0]];
        assert_eq!(snap([0.1, 0.05], &pts, 0.5), Some([0.0, 0.0]));
        assert_eq!(snap([5.0, 5.0], &pts, 0.5), None);
    }
}

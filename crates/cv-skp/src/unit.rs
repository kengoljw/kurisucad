//! 单位换算与二维投影。
//!
//! SketchUp 原生坐标是**英寸、Z-up**（模型坐标系）。本 crate 统一转成
//! **毫米**（×25.4），再按 [`Projection`] 投影到二维。

/// 英寸 → 毫米。
pub const INCH_TO_MM: f64 = 25.4;

/// 二维投影方向（相机视线轴）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Projection {
    /// 俯视：丢 Z，保留 (x, y)。默认。
    #[default]
    Top,
    /// 前视：丢 Y，保留 (x, z)。
    Front,
    /// 侧视：丢 X，保留 (y, z)。
    Side,
}

impl Projection {
    /// 把三维点（毫米）投影到二维。
    pub fn project(&self, p: [f64; 3]) -> [f64; 2] {
        match self {
            Projection::Top => [p[0], p[1]],
            Projection::Front => [p[0], p[2]],
            Projection::Side => [p[1], p[2]],
        }
    }

    /// 视线轴（世界坐标，单位向量）。用于判断圆弧平面是否平行于投影面。
    pub fn view_axis(&self) -> [f64; 3] {
        match self {
            Projection::Top => [0.0, 0.0, 1.0],
            Projection::Front => [0.0, 1.0, 0.0],
            Projection::Side => [1.0, 0.0, 0.0],
        }
    }

    /// 投影平面的两个基向量（二维坐标 (u, v) 对应的三维方向），
    /// 用于把三维方向投影到二维。返回 (u_axis, v_axis)。
    pub fn basis(&self) -> ([f64; 3], [f64; 3]) {
        match self {
            Projection::Top => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            Projection::Front => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            Projection::Side => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_drops_z() {
        assert_eq!(Projection::Top.project([1.0, 2.0, 3.0]), [1.0, 2.0]);
    }
    #[test]
    fn front_drops_y() {
        assert_eq!(Projection::Front.project([1.0, 2.0, 3.0]), [1.0, 3.0]);
    }
    #[test]
    fn side_drops_x() {
        assert_eq!(Projection::Side.project([1.0, 2.0, 3.0]), [2.0, 3.0]);
    }
    #[test]
    fn inch_to_mm() {
        assert!((INCH_TO_MM - 25.4).abs() < 1e-9);
    }
}

//! 单位换算与二维投影。
//!
//! SketchUp 原生坐标是**英寸、Z-up**（模型坐标系）。本 crate 统一转成
//! **毫米**（×25.4），再按 [`Projection`] 投影到二维。
//!
//! 投影方向定义（CAD 里 X 向右、Y 向上）：
//! - `Top`    俯视：丢 Z，保留 (x, y)
//! - `Front`  前视：丢 Y，保留 (x, z)
//! - `Side`   侧视：丢 X，保留 (y, z)
//! - `Isometric` 轴测：真三维等轴测投影，保留高度感

/// 英寸 → 毫米。
pub const INCH_TO_MM: f64 = 25.4;

/// 等轴测（isometric）投影的方位角：绕 Z 轴 45°。
const ISO_AZIMUTH: f64 = std::f64::consts::FRAC_PI_4;
/// 等轴测的俯仰角：约 35.264°（arctan(1/√2)），三轴等缩短。
const ISO_ELEVATION: f64 = 0.615_479_708_670_387_3; // atan(1/sqrt(2))

/// 二维投影方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Projection {
    /// 俯视：丢 Z，保留 (x, y)。默认。
    #[default]
    Top,
    /// 前视：丢 Y，保留 (x, z)。
    Front,
    /// 侧视：丢 X，保留 (y, z)。
    Side,
    /// 轴测：等轴测投影，保留三维高度感。
    Isometric,
}

impl Projection {
    /// 把三维点（毫米）投影到二维。
    pub fn project(&self, p: [f64; 3]) -> [f64; 2] {
        match self {
            Projection::Top => [p[0], p[1]],
            Projection::Front => [p[0], p[2]],
            Projection::Side => [p[1], p[2]],
            Projection::Isometric => project_isometric(p),
        }
    }

    /// 视线轴（世界坐标，单位向量）。用于判断圆弧平面是否平行于投影面。
    pub fn view_axis(&self) -> [f64; 3] {
        match self {
            Projection::Top => [0.0, 0.0, 1.0],
            Projection::Front => [0.0, 1.0, 0.0],
            Projection::Side => [1.0, 0.0, 0.0],
            // 相机看向原点的方向（从观察者指向场景）。
            Projection::Isometric => {
                let (s, c) = (ISO_ELEVATION.sin(), ISO_ELEVATION.cos());
                let (sa, ca) = (ISO_AZIMUTH.sin(), ISO_AZIMUTH.cos());
                // 视线方向（相机 → 原点）在水平面指向 -Z 方位，再向下俯。
                [-c * ca, -c * sa, -s]
            }
        }
    }

    /// 投影平面的两个基向量（二维坐标 (u, v) 对应的三维方向），
    /// 用于把三维方向投影到二维。返回 (u_axis, v_axis)。
    pub fn basis(&self) -> ([f64; 3], [f64; 3]) {
        match self {
            Projection::Top => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            Projection::Front => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            Projection::Side => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            Projection::Isometric => {
                let (s, c) = (ISO_ELEVATION.sin(), ISO_ELEVATION.cos());
                let (sa, ca) = (ISO_AZIMUTH.sin(), ISO_AZIMUTH.cos());
                // 屏幕右向量：水平面内，与视线水平分量垂直。
                let right = [-sa, ca, 0.0];
                // 屏幕上向量：right × 视线（视线指向场景内部），z 分量为正。
                let up = [-s * ca, -s * sa, c];
                (right, up)
            }
        }
    }

    /// 机器可读标识（写入 meta / 命令行）。
    pub fn id(&self) -> &'static str {
        match self {
            Projection::Top => "top",
            Projection::Front => "front",
            Projection::Side => "side",
            Projection::Isometric => "isometric",
        }
    }

    /// 中文显示名。
    pub fn label(&self) -> &'static str {
        match self {
            Projection::Top => "俯视",
            Projection::Front => "前视",
            Projection::Side => "侧视",
            Projection::Isometric => "轴测",
        }
    }

    /// 解析标识（不区分大小写）。
    pub fn from_id(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "top" | "俯视" | "plan" => Some(Projection::Top),
            "front" | "前视" => Some(Projection::Front),
            "side" | "侧视" | "left" | "right" => Some(Projection::Side),
            "iso" | "isometric" | "轴测" => Some(Projection::Isometric),
            _ => None,
        }
    }
}

/// 等轴测投影（正交，非透视）。
///
/// 相机方位角 45°、俯仰角 35.264°（atan(1/√2)），三轴缩短比相同
/// （√(2/3)），Z 轴朝屏幕上方。实现上等价于：先绕 Z 轴转 45° 到相机
/// 水平坐标系，再按俯仰角压扁垂直分量。
fn project_isometric(p: [f64; 3]) -> [f64; 2] {
    let (s, c) = (ISO_ELEVATION.sin(), ISO_ELEVATION.cos());
    let (sa, ca) = (ISO_AZIMUTH.sin(), ISO_AZIMUTH.cos());
    // 屏幕 x = 点 · right，right = (-sa, ca, 0)
    let sx = -p[0] * sa + p[1] * ca;
    // 屏幕 y = 点 · up，up = (-s·ca, -s·sa, c)
    let sy = -s * ca * p[0] - s * sa * p[1] + c * p[2];
    [sx, sy]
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

    #[test]
    fn id_roundtrip() {
        for p in [
            Projection::Top,
            Projection::Front,
            Projection::Side,
            Projection::Isometric,
        ] {
            assert_eq!(Projection::from_id(p.id()), Some(p));
        }
        assert_eq!(Projection::from_id("TOP"), Some(Projection::Top));
        assert_eq!(Projection::from_id("bogus"), None);
    }

    #[test]
    fn isometric_axis_lengths_equal() {
        // 等轴测三轴缩短比相同：|proj(x)| = |proj(y)| = |proj(z)| = √(2/3)
        let len = |p: [f64; 3]| {
            let q = Projection::Isometric.project(p);
            (q[0] * q[0] + q[1] * q[1]).sqrt()
        };
        let lx = len([1.0, 0.0, 0.0]);
        let ly = len([0.0, 1.0, 0.0]);
        let lz = len([0.0, 0.0, 1.0]);
        assert!((lx - ly).abs() < 1e-9, "x/y 缩短比应相同: {lx} vs {ly}");
        assert!((lx - lz).abs() < 1e-9, "x/z 缩短比应相同: {lx} vs {lz}");
        // 缩短比 = sqrt(2/3) ≈ 0.8165
        assert!((lx - 0.816_496_580_927_726).abs() < 1e-6, "got {lx}");
    }

    #[test]
    fn isometric_basis_matches_project() {
        // basis() 必须与 project() 给出同一套屏幕坐标（否则视图不一致）
        let (u, v) = Projection::Isometric.basis();
        for p in [[1.0, 2.0, 3.0], [-4.0, 0.5, 7.0], [0.0, 0.0, 1.0]] {
            let by_basis = [
                p[0] * u[0] + p[1] * u[1] + p[2] * u[2],
                p[0] * v[0] + p[1] * v[1] + p[2] * v[2],
            ];
            let by_project = Projection::Isometric.project(p);
            assert!((by_basis[0] - by_project[0]).abs() < 1e-9);
            assert!((by_basis[1] - by_project[1]).abs() < 1e-9);
        }
    }

    #[test]
    fn isometric_z_is_up() {
        // Z 增大会让屏幕 y 变大（朝上）
        let a = Projection::Isometric.project([0.0, 0.0, 0.0]);
        let b = Projection::Isometric.project([0.0, 0.0, 10.0]);
        assert!(b[1] > a[1]);
    }

    #[test]
    fn isometric_basis_is_orthonormal() {
        let (u, v) = Projection::Isometric.basis();
        let dot = u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
        assert!(dot.abs() < 1e-9, "基向量应正交: {dot}");
        let lu = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
        let lv = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        assert!((lu - 1.0).abs() < 1e-9);
        assert!((lv - 1.0).abs() < 1e-9);
    }

    #[test]
    fn view_axis_is_unit() {
        for p in [
            Projection::Top,
            Projection::Front,
            Projection::Side,
            Projection::Isometric,
        ] {
            let v = p.view_axis();
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            assert!((l - 1.0).abs() < 1e-9, "{} 轴非单位向量: {l}", p.id());
        }
    }
}

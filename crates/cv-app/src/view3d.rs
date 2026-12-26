//! 三维视图：轨道相机与世界→屏幕投影。
//! 配合 cv-mesh::MeshScene，在 egui 画布上做 CPU 线框/点云绘制（兼容老核显）。

use cv_mesh::scene::multiply_mat4;

/// 轨道相机：绕目标点旋转，适合三维模型查看。
/// 坐标约定：Y 轴向上，Z 轴朝向观察者（glTF/右手系），屏幕 Y 向下。
#[derive(Debug, Clone, Copy)]
pub struct OrbitCamera {
    /// 绕 Y 轴水平旋转角（弧度），0 = 朝向 -Z。
    pub yaw: f64,
    /// 仰俯角（弧度），范围 [-PI/2, PI/2]，负值为俯视。
    pub pitch: f64,
    /// 相机到目标的距离（世界单位）。
    pub distance: f64,
    /// 观察目标（世界坐标）。
    pub target: [f64; 3],
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: -std::f64::consts::FRAC_PI_6, // 30° 俯视
            distance: 5.0,
            target: [0.0, 0.0, 0.0],
        }
    }
}

impl OrbitCamera {
    /// 相机眼点（世界坐标）。
    pub fn eye(&self) -> [f64; 3] {
        let cp = self.pitch.cos();
        let sp = self.pitch.sin();
        let cy = self.yaw.cos();
        let sy = self.yaw.sin();
        [
            self.target[0] + self.distance * cp * sy,
            self.target[1] + self.distance * sp,
            self.target[2] + self.distance * cp * cy,
        ]
    }

    /// 观察矩阵（列主序 4×4，与 cv-mesh 一致）。
    pub fn view_matrix(&self) -> [f64; 16] {
        let eye = self.eye();
        let target = self.target;
        let f = normalize([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
        let up = [0.0, 1.0, 0.0];
        let s = normalize(cross(f, up));
        let u = cross(s, f);
        [
            s[0],
            u[0],
            -f[0],
            0.0,
            s[1],
            u[1],
            -f[1],
            0.0,
            s[2],
            u[2],
            -f[2],
            0.0,
            -dot(s, eye),
            -dot(u, eye),
            dot(f, eye),
            1.0,
        ]
    }

    /// 透视投影矩阵（列主序 4×4，NDC z ∈ [-1, 1]）。
    pub fn perspective(&self, aspect: f64, fov_y: f64, near: f64, far: f64) -> [f64; 16] {
        let f = 1.0 / (fov_y / 2.0).tan();
        let nf = 1.0 / (near - far);
        [
            f / aspect,
            0.0,
            0.0,
            0.0,
            0.0,
            f,
            0.0,
            0.0,
            0.0,
            0.0,
            (far + near) * nf,
            -1.0,
            0.0,
            0.0,
            (2.0 * far * near) * nf,
            0.0,
        ]
    }

    /// 世界点 → 屏幕点（相对画布中心，Y 向下；像素坐标）。
    /// 点必须在 NDC 视锥内（±1）且相机前方（w>0）才返回 Some，否则 None。
    /// 线段裁剪请使用 [OrbitCamera::world_to_screen_any] + [clip_segment_2d]。
    pub fn world_to_screen(&self, p: [f64; 3], vp: [f64; 2]) -> Option<[f32; 2]> {
        let mvp = self.mvp_matrix(vp);
        let x = mvp[0] * p[0] + mvp[4] * p[1] + mvp[8] * p[2] + mvp[12];
        let y = mvp[1] * p[0] + mvp[5] * p[1] + mvp[9] * p[2] + mvp[13];
        let z = mvp[2] * p[0] + mvp[6] * p[1] + mvp[10] * p[2] + mvp[14];
        let w = mvp[3] * p[0] + mvp[7] * p[1] + mvp[11] * p[2] + mvp[15];
        if w <= 1e-12 {
            return None;
        }
        let ndc_x = x / w;
        let ndc_y = y / w;
        let ndc_z = z / w;
        if ndc_x < -1.0 || ndc_x > 1.0 || ndc_y < -1.0 || ndc_y > 1.0 || ndc_z < -1.0 || ndc_z > 1.0
        {
            return None;
        }
        Some([
            ((ndc_x + 1.0) / 2.0 * vp[0]) as f32,
            ((1.0 - ndc_y) / 2.0 * vp[1]) as f32,
        ])
    }

    /// 世界点 → 屏幕点（NDC 超界仍返回屏幕坐标，仅相机后方 w<=0 返回 None）。
    /// 用于线段裁剪：先投影两端，再 2D 裁剪可见段。
    pub fn world_to_screen_any(&self, p: [f64; 3], vp: [f64; 2]) -> Option<[f32; 2]> {
        let mvp = self.mvp_matrix(vp);
        let x = mvp[0] * p[0] + mvp[4] * p[1] + mvp[8] * p[2] + mvp[12];
        let y = mvp[1] * p[0] + mvp[5] * p[1] + mvp[9] * p[2] + mvp[13];
        let w = mvp[3] * p[0] + mvp[7] * p[1] + mvp[11] * p[2] + mvp[15];
        if w <= 1e-12 {
            return None;
        }
        let ndc_x = x / w;
        let ndc_y = y / w;
        Some([
            ((ndc_x + 1.0) / 2.0 * vp[0]) as f32,
            ((1.0 - ndc_y) / 2.0 * vp[1]) as f32,
        ])
    }

    /// 预计算当前视口的 MVP 矩阵（列主序）。
    fn mvp_matrix(&self, vp: [f64; 2]) -> [f64; 16] {
        let vp_mat = self.view_matrix();
        let p_mat = self.perspective(vp[0] / vp[1], std::f64::consts::PI / 3.0, 0.1, 1000.0);
        multiply_mat4(&p_mat, &vp_mat)
    }

    /// 相机绕目标旋转（dx, dy 为归一化屏幕增量，映射为角度）。
    pub fn rotate(&mut self, dx: f64, dy: f64) {
        self.yaw += dx * 2.0 * std::f64::consts::PI;
        self.pitch = (self.pitch - dy * std::f64::consts::PI).clamp(
            -std::f64::consts::FRAC_PI_2 + 0.01,
            std::f64::consts::FRAC_PI_2 - 0.01,
        );
    }

    /// 缩放（factor > 1 为拉近）。
    pub fn zoom(&mut self, factor: f64) {
        self.distance = (self.distance * factor).clamp(0.01, 1e6);
    }

    /// 平移目标（沿相机右/上方向）。
    pub fn pan(&mut self, right: [f64; 3], up: [f64; 3], amount: f64) {
        self.target[0] += (right[0] + up[0]) * amount;
        self.target[1] += (right[1] + up[1]) * amount;
        self.target[2] += (right[2] + up[2]) * amount;
    }

    /// 相机右向量（世界空间）。
    pub fn right(&self) -> [f64; 3] {
        let eye = self.eye();
        let f = normalize([
            self.target[0] - eye[0],
            self.target[1] - eye[1],
            self.target[2] - eye[2],
        ]);
        normalize(cross(f, [0.0, 1.0, 0.0]))
    }

    /// 相机上向量（世界空间）。
    pub fn camera_up(&self) -> [f64; 3] {
        let r = self.right();
        let eye = self.eye();
        let f = normalize([
            self.target[0] - eye[0],
            self.target[1] - eye[1],
            self.target[2] - eye[2],
        ]);
        normalize(cross(r, f))
    }
}

/// 包围盒（世界坐标） → 取景（设置相机 target/distance）。
pub fn fit_camera(camera: &mut OrbitCamera, bounds: &cv_mesh::scene::Bounds3, vp: [f64; 2]) {
    if bounds.is_empty() {
        return;
    }
    let center = bounds.center();
    let size = bounds.size();
    let diag = (size[0] * size[0] + size[1] * size[1] + size[2] * size[2]).sqrt();
    if diag == 0.0 {
        camera.target = center;
        camera.distance = 2.0;
        return;
    }
    camera.target = center;
    // 60° 视野下，保证整体可见：distance = diag / (2 * tan(fov/2))，再留 20% 余量。
    camera.distance = (diag / (2.0 * (std::f64::consts::PI / 6.0).tan())) * 1.25;
}

/// 右乘列主序 4×4 矩阵与列向量 [x,y,z,1]。
pub fn transform_vec4(m: &[f64; 16], v: [f64; 3]) -> [f64; 3] {
    [
        m[0] * v[0] + m[4] * v[1] + m[8] * v[2] + m[12],
        m[1] * v[0] + m[5] * v[1] + m[9] * v[2] + m[13],
        m[2] * v[0] + m[6] * v[1] + m[10] * v[2] + m[14],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if n < 1e-12 {
        return [0.0, 0.0, 1.0];
    }
    [v[0] / n, v[1] / n, v[2] / n]
}

/// 3D 显示模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MeshViewMode {
    #[default]
    Wireframe,
    /// 点云（顶点点）。
    Points,
    /// 线框 + 点云。
    WireframeAndPoints,
}

/// 三维标签页状态（并行于 2D 的 scene/flat，互斥）。
#[derive(Debug, Clone, Default)]
pub struct MeshTabState {
    pub mesh_scene: Option<cv_mesh::MeshScene>,
    pub camera: OrbitCamera,
    pub view_mode: MeshViewMode,
    pub needs_fit: bool,
}

/// 线段 2D 裁剪（Liang-Barsky，屏幕坐标，视口 = [0, w]×[0, h]）。
/// 线段 (ax,ay)-(bx,by) 裁剪后返回端点；完全在视口外返回 None。
pub fn clip_segment_2d(
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    w: f32,
    h: f32,
) -> Option<(f32, f32, f32, f32)> {
    let mut x1 = ax;
    let mut y1 = ay;
    let mut x2 = bx;
    let mut y2 = by;
    let dx = x2 - x1;
    let dy = y2 - y1;
    let mut t0 = 0.0f32;
    let mut t1 = 1.0f32;
    let tests = [
        (-dx, x1),
        (dx, w - x1),
        (-dy, y1),
        (dy, h - y1),
    ];
    for (p, q) in tests {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p > 0.0 {
                if r > t1 {
                    return None;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return None;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    let cx = x1 + t0 * dx;
    let cy = y1 + t0 * dy;
    let ex = x1 + t1 * dx;
    let ey = y1 + t1 * dy;
    Some((cx, cy, ex, ey))
}


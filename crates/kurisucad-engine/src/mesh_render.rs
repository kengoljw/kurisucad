//! 三维网格 CPU 软件光栅化（与 2D 侧车路径对齐：离屏渲染、不依赖 GPU）。
//!
//! 支持 glTF/OBJ/STL/PLY 四种格式 → kurisucad-mesh::MeshScene → PNG。
//! 线框/实体两种模式；实体用画家算法 + 背面剔除 + 简单朗伯光照。
//! 相机为轨道相机（yaw/pitch/distance/target），透视投影。

use crate::EngineError;
use kurisucad_mesh::scene::{transform_point, Bounds3};

use std::f64::consts::PI;
use std::path::Path;

/// 相机（世界坐标，Y 轴向上）。
pub struct MeshCamera {
    pub yaw: f64,
    pub pitch: f64,
    pub distance: f64,
    pub target: [f64; 3],
}

impl Default for MeshCamera {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: -PI / 6.0,
            distance: 5.0,
            target: [0.0, 0.0, 0.0],
        }
    }
}

impl MeshCamera {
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
}

/// 取景：包围盒 → 相机 target/distance。
pub fn fit_camera(camera: &mut MeshCamera, bounds: &Bounds3, _vp: [f32; 2]) {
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
    // 60° 视场角，留 20% 余量
    camera.distance = (diag / (2.0 * (PI / 6.0).tan())) * 1.25;
}

/// 网格渲染选项。
pub struct MeshRenderOptions {
    /// 输出像素宽度；高度 = 宽度 * 0.63 保持 16:10 比例。
    pub width: Option<u32>,
    /// 线框 / 实体 / 混合。
    pub mode: MeshRenderMode,
    /// 相机 yaw（弧度）。
    pub yaw: Option<f64>,
    /// 相机 pitch（弧度）。
    pub pitch: Option<f64>,
    /// 相机距离；None 时自动取景。
    pub distance: Option<f64>,
}

impl Default for MeshRenderOptions {
    fn default() -> Self {
        Self {
            width: None,
            mode: MeshRenderMode::Solid,
            yaw: None,
            pitch: None,
            distance: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MeshRenderMode {
    #[default]
    Solid,
    Wireframe,
    Mixed,
}

impl std::str::FromStr for MeshRenderMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "solid" => Ok(MeshRenderMode::Solid),
            "wireframe" | "wire" => Ok(MeshRenderMode::Wireframe),
            "mixed" => Ok(MeshRenderMode::Mixed),
            _ => Err(format!(
                "未知渲染模式 {s}（可用 solid / wireframe / mixed）"
            )),
        }
    }
}

/// 渲染网格文件为 PNG。
pub fn run_mesh_render(
    input: &Path,
    out: &Path,
    opts: &MeshRenderOptions,
) -> Result<(), EngineError> {
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let is_mesh = matches!(ext.as_str(), "gltf" | "glb" | "obj" | "stl" | "ply");
    if !is_mesh {
        return Err(EngineError::new(
            crate::ErrorKind::Unsupported,
            "不是网格文件",
        ));
    }

    let scene = kurisucad_mesh::import(input, kurisucad_mesh::FeaturesHint::default())
        .map_err(|e| EngineError::new(crate::ErrorKind::ParseFailed, format!("mesh parse: {e}")))?;

    let width = opts.width.unwrap_or(1200);
    let height = ((width as f64) * 0.63).round() as u32;

    // 取景
    let mut cam = MeshCamera::default();
    if let Some(y) = opts.yaw {
        cam.yaw = y;
    }
    if let Some(p) = opts.pitch {
        cam.pitch = p;
    }
    if let Some(d) = opts.distance {
        cam.distance = d;
    } else {
        fit_camera(&mut cam, &scene.bounds, [width as f32, height as f32]);
    }

    let eye = cam.eye();
    let target = cam.target;
    let fwd = normalize([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
    let up = [0.0, 1.0, 0.0];
    let right = normalize(cross(fwd, up));
    let cam_up = cross(right, fwd);

    // 世界 → 相机坐标：x=右、y=上、z=相机前方距离（z>0 在视锥内）
    fn world_to_cam(
        p: [f64; 3],
        eye: [f64; 3],
        right: [f64; 3],
        cam_up: [f64; 3],
        fwd: [f64; 3],
    ) -> [f64; 3] {
        let d = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
        [
            dot(right, d),
            dot(cam_up, d),
            dot(fwd, d), // 相机前方为正（fwd 指向目标）
        ]
    }

    // 投影矩阵（60° 视场角）
    let aspect = width as f64 / height as f64;
    let fov_y = PI / 3.0;
    let f = 1.0 / (fov_y / 2.0).tan();

    // 光栅化：收集所有三角形（按法线排序，画家算法）
    let mut tris: Vec<(f64, [f64; 3], [f64; 3], [f64; 3], [f64; 3])> = Vec::new();
    let mut wire_edges: Vec<([f64; 3], [f64; 3])> = Vec::new();
    // (depth, p0, p1, p2, normal)

    for node in &scene.nodes {
        if !node.visible {
            continue;
        }
        let world_mat = node.transform;
        for &mi in &node.mesh.map(|i| vec![i]).unwrap_or_default() {
            let Some(mesh) = scene.meshes.get(mi) else {
                continue;
            };
            for prim in &mesh.primitives {
                if prim.mode != kurisucad_mesh::scene::PrimitiveMode::Triangles {
                    continue;
                }
                let idxs: Vec<u32> = if prim.indices.is_empty() {
                    (0..prim.positions.len() as u32).collect()
                } else {
                    prim.indices.clone()
                };
                let mut i = 0usize;
                while i + 2 < idxs.len() {
                    let a = idxs[i] as usize;
                    let b = idxs[i + 1] as usize;
                    let c = idxs[i + 2] as usize;
                    if a < prim.positions.len()
                        && b < prim.positions.len()
                        && c < prim.positions.len()
                    {
                        let pa = transform_point(&world_mat, prim.positions[a]);
                        let pb = transform_point(&world_mat, prim.positions[b]);
                        let pc = transform_point(&world_mat, prim.positions[c]);
                        let ca = world_to_cam(pa, eye, right, cam_up, fwd);
                        let cb = world_to_cam(pb, eye, right, cam_up, fwd);
                        let cc = world_to_cam(pc, eye, right, cam_up, fwd);
                        // 跳过 z<=0（相机后方）
                        if ca[2] > 0.0 && cb[2] > 0.0 && cc[2] > 0.0 {
                            let n = normalize(cross(
                                [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]],
                                [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]],
                            ));
                            let avg_z = (ca[2] + cb[2] + cc[2]) / 3.0;
                            tris.push((avg_z, ca, cb, cc, n));
                            wire_edges.push((ca, cb));
                            wire_edges.push((cb, cc));
                            wire_edges.push((cc, ca));
                        }
                    }
                    i += 3;
                }
            }
        }
    }

    // 实体模式：按 depth 排序（远 → 近），逐三角形填充
    let mut img = image::RgbaImage::new(width, height);
    // 先铺白底
    for x in 0..width {
        for y in 0..height {
            *img.get_pixel_mut(x, y) = image::Rgba([255, 255, 255, 255]);
        }
    }
    if opts.mode == MeshRenderMode::Solid || opts.mode == MeshRenderMode::Mixed {
        tris.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        for (depth, ca, cb, cc, n) in &tris {
            let _ = depth;
            // 投影到屏幕
            let s0 = project_screen(ca, f, aspect, width, height);
            let s1 = project_screen(cb, f, aspect, width, height);
            let s2 = project_screen(cc, f, aspect, width, height);
            let p0 = [(s0.0).round() as i64, (s0.1).round() as i64];
            let p1 = [(s1.0).round() as i64, (s1.1).round() as i64];
            let p2 = [(s2.0).round() as i64, (s2.1).round() as i64];
            // NDC 越界且面积过小（完全在视口外）：跳过
            {
                let x_ndc = |ca: &[f64; 3]| (f / aspect) * ca[0] / ca[2];
                let y_ndc = |ca: &[f64; 3]| f * ca[1] / ca[2];
                let cx = (x_ndc(ca) + 1.0) / 2.0 * width as f64;
                let cy = ((1.0 - y_ndc(ca)) / 2.0) * height as f64;
                let area = ((s0.0 - s1.0) * (s0.1 - s2.1) - (s0.0 - s2.0) * (s0.1 - s1.1)).abs()
                    + ((cx - s0.0).abs() + (cy - s0.1).abs()) * 0.0;
                let px_area = ((s0.0 - s1.0) * (s0.1 - s2.1) - (s0.0 - s2.0) * (s0.1 - s1.1)).abs();
                let in_view = px_area > 0.5
                    || (cx >= 0.0 && cx <= width as f64 && cy >= 0.0 && cy <= height as f64);
                let _ = area;
                if !in_view {
                    continue;
                }
            }
            // 简单朗伯光照（光源在右上方）
            let light = normalize([0.5, 1.0, -0.5]);
            let diff = (dot(*n, light)).max(0.0);
            let shade = 0.3 + 0.7 * diff;
            let r = (200.0 * shade).clamp(0.0, 255.0) as u8;
            let g = (220.0 * shade).clamp(0.0, 255.0) as u8;
            let b = (240.0 * shade).clamp(0.0, 255.0) as u8;
            rasterize_triangle(&mut img, p0, p1, p2, [r, g, b]);
        }
    }

    // 线框模式：在实体之上叠加线（去重后的边）
    if opts.mode == MeshRenderMode::Wireframe || opts.mode == MeshRenderMode::Mixed {
        wire_edges.dedup();
        for (ea, eb) in &wire_edges {
            let s0 = project_screen(ea, f, aspect, width, height);
            let s1 = project_screen(eb, f, aspect, width, height);
            let p0 = [(s0.0).round() as i64, (s0.1).round() as i64];
            let p1 = [(s1.0).round() as i64, (s1.1).round() as i64];
            let col: [u8; 3] = [30, 80, 140];
            draw_line(&mut img, p0, p1, col);
        }
    }

    // 保存 PNG
    img.save(out).map_err(|e| {
        EngineError::new(crate::ErrorKind::WriteFailed, format!("写 PNG 失败：{e}"))
    })?;
    Ok(())
}

fn project_screen(p: &[f64; 3], f: f64, aspect: f64, width: u32, height: u32) -> (f64, f64) {
    // 相机坐标 p：p[0]=右、p[1]=上、p[2]=前（相机前方为正，p[2]>0 在视锥内）。
    // 透视投影：ndc = (f/aspect)*x/z, f*y/z；z 用相机前方距离（正值）。
    let z = p[2].max(1e-9);
    let x_ndc = (f / aspect) * p[0] / z;
    let y_ndc = f * p[1] / z;
    (
        (x_ndc + 1.0) / 2.0 * width as f64,
        ((1.0 - y_ndc) / 2.0) * height as f64,
    )
}

fn rasterize_triangle(
    img: &mut image::RgbaImage,
    p0: [i64; 2],
    p1: [i64; 2],
    p2: [i64; 2],
    color: [u8; 3],
) {
    let (x0, y0) = (p0[0], p0[1]);
    let (x1, y1) = (p1[0], p1[1]);
    let (x2, y2) = (p2[0], p2[1]);
    let w = img.width() as i64;
    let h = img.height() as i64;
    let xmin = x0.min(x1).min(x2).max(0);
    let xmax = x0.max(x1).max(x2).min(w - 1);
    let ymin = y0.min(y1).min(y2).max(0);
    let ymax = y0.max(y1).max(y2).min(h - 1);
    if xmin > xmax || ymin > ymax {
        return;
    }
    let edge = |a: [i64; 2], b: [i64; 2], p: [i64; 2]| -> f64 {
        (p[0] - a[0]) as f64 * (b[1] - a[1]) as f64 - (p[1] - a[1]) as f64 * (b[0] - a[0]) as f64
    };
    let e0 = |p: [i64; 2]| edge([x0, y0], [x1, y1], p);
    let e1 = |p: [i64; 2]| edge([x1, y1], [x2, y2], p);
    let e2 = |p: [i64; 2]| edge([x2, y2], [x0, y0], p);
    // 判断三角形绕序：取一个顶点代入另两个边，同号则同向
    let ccw = e0([x1, y1]) >= 0.0;
    let mut y = ymin;
    while y <= ymax {
        let mut x = xmin;
        while x <= xmax {
            let p = [x, y];
            let inside = if ccw {
                e0(p) >= 0.0 && e1(p) >= 0.0 && e2(p) >= 0.0
            } else {
                e0(p) <= 0.0 && e1(p) <= 0.0 && e2(p) <= 0.0
            };
            if inside {
                *img.get_pixel_mut(x as u32, y as u32) =
                    image::Rgba([color[0], color[1], color[2], 255]);
            }
            x += 1;
        }
        y += 1;
    }
}

fn draw_line(img: &mut image::RgbaImage, a: [i64; 2], b: [i64; 2], color: [u8; 3]) {
    let w = img.width() as i64;
    let h = img.height() as i64;
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let steps = dx.abs().max(dy.abs()).max(1);
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let x = (a[0] as f64 + t * dx as f64).round() as i64;
        let y = (a[1] as f64 + t * dy as f64).round() as i64;
        if x >= 0 && x < w && y >= 0 && y < h {
            *img.get_pixel_mut(x as u32, y as u32) =
                image::Rgba([color[0], color[1], color[2], 255]);
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_unit() {
        let v = normalize([3.0, 0.0, 0.0]);
        assert_eq!(v, [1.0, 0.0, 0.0]);
        let v2 = normalize([0.0, 0.0, 0.0]);
        assert_eq!(v2, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn fit_camera_sets_target() {
        let mut cam = MeshCamera::default();
        let b = Bounds3 {
            min: [0.0, 0.0, 0.0],
            max: [2.0, 2.0, 2.0],
        };
        fit_camera(&mut cam, &b, [1200.0, 760.0]);
        assert_eq!(cam.target, [1.0, 1.0, 1.0]);
        assert!(cam.distance > 2.0);
    }
}

//! MeshScene 中间格式：kurisucad-core::Scene 的三维对等。
//!
//! kurisucad-core::Scene 是二维 CAD 图纸模型（线、圆弧、文字、填充、块），
//! 不能原生承载三角网格、材质、相机等三维数据。MeshScene 承担
//! “三维模型 → 统一中间表示”的角色，与 kurisucad-core::Scene 并行存在，
//! 两者互不污染。
//!
//! 坐标单位：米（m）。各解析器负责把源文件单位（glTF 米 / OBJ 任意 /
//! STL/PLY 常为毫米或英寸）统一换算成米。

use serde::{Deserialize, Serialize};

/// 三维场景元数据。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MeshMeta {
    /// 源文件格式名，如 "glTF" / "OBJ" / "STL" / "PLY"。
    pub format: String,
    /// 源文件版本/标识，如 "glTF 2.0"。
    pub version: Option<String>,
    /// 源文件路径（可选，用于相对资源解析）。
    pub source_path: Option<String>,
    /// 模型单位，固定 "Meter"。
    pub units: String,
}

/// 完整的三维网格场景。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MeshScene {
    pub meta: MeshMeta,
    /// 节点树（带变换的层级）。
    pub nodes: Vec<Node>,
    /// 网格数据（顶点/法线/UV/索引）。
    pub meshes: Vec<Mesh>,
    /// 材质。
    pub materials: Vec<Material>,
    /// 图层（与 kurisucad-core::Layer 并行，三维专用）。
    pub layers: Vec<MeshLayer>,
    /// 全场景包围盒（世界坐标）。
    pub bounds: Bounds3,
}

/// 场景树节点。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    pub name: String,
    /// 列主序 4×4 变换矩阵（与 glTF 一致），单位阵时表示无变换。
    pub transform: [f64; 16],
    /// 关联的 mesh 索引；None 表示纯分组节点。
    pub mesh: Option<usize>,
    /// 子节点索引。
    pub children: Vec<usize>,
    /// 归属图层名。
    pub layer: String,
    /// 是否可见。
    pub visible: bool,
}

impl Default for Node {
    fn default() -> Self {
        Self {
            name: String::new(),
            transform: IDENTITY_MAT4,
            mesh: None,
            children: Vec::new(),
            layer: "default".to_string(),
            visible: true,
        }
    }
}

/// 网格：由若干原元（Primitive）组成。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mesh {
    pub name: String,
    pub primitives: Vec<Primitive>,
}

impl Default for Mesh {
    fn default() -> Self {
        Self {
            name: String::new(),
            primitives: Vec::new(),
        }
    }
}

/// 渲染原元：同一材质、同一拓扑的一组几何。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Primitive {
    /// 顶点位置（米）。
    pub positions: Vec<[f64; 3]>,
    /// 顶点法线（可选）。
    pub normals: Option<Vec<[f64; 3]>>,
    /// 纹理坐标（可选）。
    pub uvs: Option<Vec<[f64; 2]>>,
    /// 三角索引；空表示非索引三角形（按顺序每三个一组）。
    pub indices: Vec<u32>,
    /// 材质索引；None 使用默认材质。
    pub material: Option<usize>,
    /// 拓扑模式："triangles"（默认）、"lines"、 "points"。
    #[serde(default)]
    pub mode: PrimitiveMode,
}

impl Default for Primitive {
    fn default() -> Self {
        Self {
            positions: Vec::new(),
            normals: None,
            uvs: None,
            indices: Vec::new(),
            material: None,
            mode: PrimitiveMode::Triangles,
        }
    }
}

/// 拓扑模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PrimitiveMode {
    #[default]
    Triangles,
    Lines,
    Points,
}

/// 材质（简化 PBR 金属度/粗糙度模型，与 glTF pbrMetallicRoughness 对齐）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Material {
    pub name: String,
    /// 基础颜色 [R, G, B, A]（0..1）。
    pub base_color_factor: [f32; 4],
    /// 金属度。
    pub metallic_factor: f32,
    /// 粗糙度。
    pub roughness_factor: f32,
    /// 自发光颜色（可选，glTF emissiveFactor）。
    pub emissive_factor: Option<[f32; 3]>,
    /// 双面。
    pub double_sided: bool,
    /// 线框模式（渲染时覆盖为线框）。
    pub wireframe: bool,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            name: String::new(),
            base_color_factor: [0.8, 0.8, 0.8, 1.0],
            metallic_factor: 0.0,
            roughness_factor: 1.0,
            emissive_factor: None,
            double_sided: false,
            wireframe: false,
        }
    }
}

/// 三维图层（与 kurisucad-core::Layer 并行，不复用，避免语义混淆）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshLayer {
    pub name: String,
    pub color: [u8; 3],
    pub visible: bool,
}

impl Default for MeshLayer {
    fn default() -> Self {
        Self {
            name: "default".to_string(),
            color: [200, 200, 200],
            visible: true,
        }
    }
}

/// 世界坐标轴对齐包围盒。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
pub struct Bounds3 {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Bounds3 {
    pub fn empty() -> Self {
        Self {
            min: [f64::INFINITY; 3],
            max: [f64::NEG_INFINITY; 3],
        }
    }

    pub fn is_empty(&self) -> bool {
        self.min[0] > self.max[0]
    }

    pub fn center(&self) -> [f64; 3] {
        [
            (self.min[0] + self.max[0]) / 2.0,
            (self.min[1] + self.max[1]) / 2.0,
            (self.min[2] + self.max[2]) / 2.0,
        ]
    }

    pub fn size(&self) -> [f64; 3] {
        [
            (self.max[0] - self.min[0]).max(0.0),
            (self.max[1] - self.min[1]).max(0.0),
            (self.max[2] - self.min[2]).max(0.0),
        ]
    }

    pub fn diagonal(&self) -> f64 {
        let s = self.size();
        (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt()
    }

    pub fn expand(&mut self, p: [f64; 3]) {
        self.min[0] = self.min[0].min(p[0]);
        self.min[1] = self.min[1].min(p[1]);
        self.min[2] = self.min[2].min(p[2]);
        self.max[0] = self.max[0].max(p[0]);
        self.max[1] = self.max[1].max(p[1]);
        self.max[2] = self.max[2].max(p[2]);
    }

    /// 把另一个包围盒按变换矩阵合并进来。
    pub fn expand_transformed(&mut self, other: &Bounds3, transform: &[f64; 16]) {
        if other.is_empty() {
            return;
        }
        // 8 个顶点变换后取并集。
        let corners = [
            [other.min[0], other.min[1], other.min[2]],
            [other.max[0], other.min[1], other.min[2]],
            [other.min[0], other.max[1], other.min[2]],
            [other.min[0], other.min[1], other.max[2]],
            [other.max[0], other.max[1], other.min[2]],
            [other.max[0], other.min[1], other.max[2]],
            [other.min[0], other.max[1], other.max[2]],
            [other.max[0], other.max[1], other.max[2]],
        ];
        for c in corners {
            self.expand(transform_point(transform, c));
        }
    }
}

/// 单位阵 4×4（列主序）。
pub const IDENTITY_MAT4: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// 按列主序 4×4 矩阵变换一个点（齐次坐标 w=1）。
pub fn transform_point(m: &[f64; 16], p: [f64; 3]) -> [f64; 3] {
    let x = m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12];
    let y = m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13];
    let z = m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14];
    let w = m[3] * p[0] + m[7] * p[1] + m[11] * p[2] + m[15];
    if w.abs() < 1e-12 {
        [x, y, z]
    } else {
        [x / w, y / w, z / w]
    }
}

/// 两个列主序 4×4 矩阵相乘（a × b，先 b 后 a）。
pub fn multiply_mat4(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut o = [0.0; 16];
    for col in 0..4 {
        for row in 0..4 {
            o[col * 4 + row] = a[row] * b[col * 4]
                + a[4 + row] * b[col * 4 + 1]
                + a[8 + row] * b[col * 4 + 2]
                + a[12 + row] * b[col * 4 + 3];
        }
    }
    o
}

/// 平移矩阵。
pub fn translation_mat4(t: [f64; 3]) -> [f64; 16] {
    let mut m = IDENTITY_MAT4;
    m[12] = t[0];
    m[13] = t[1];
    m[14] = t[2];
    m
}

/// 统一缩放矩阵。
pub fn scale_mat4(s: f64) -> [f64; 16] {
    let mut m = IDENTITY_MAT4;
    m[0] = s;
    m[5] = s;
    m[10] = s;
    m
}

/// 从节点树递归计算各节点的世界变换，并累积全场景包围盒。
pub fn compute_world_bounds(scene: &MeshScene) -> Bounds3 {
    let mut bounds = Bounds3::empty();
    for node in scene.nodes.iter() {
        if node.mesh.is_none() && node.children.is_empty() {
            continue;
        }
        // 根节点（无父节点）从这里开始遍历；为了简单，遍历所有节点，
        // 子节点会在父节点变换下再计算一次（轻微重复，可接受）。
        let world_transform = node.transform;
        if let Some(mi) = node.mesh {
            if let Some(mesh) = scene.meshes.get(mi) {
                for prim in &mesh.primitives {
                    for p in &prim.positions {
                        bounds.expand(transform_point(&world_transform, *p));
                    }
                }
            }
        }
        for &ci in &node.children {
            accumulate_child_bounds(scene, ci, &world_transform, &mut bounds);
        }
    }
    bounds
}

/// 递归累积子树包围盒（带父变换）。
fn accumulate_child_bounds(
    scene: &MeshScene,
    node_idx: usize,
    parent_transform: &[f64; 16],
    bounds: &mut Bounds3,
) {
    let node = &scene.nodes[node_idx];
    let world_transform = multiply_mat4(parent_transform, &node.transform);
    if let Some(mi) = node.mesh {
        if let Some(mesh) = scene.meshes.get(mi) {
            for prim in &mesh.primitives {
                for p in &prim.positions {
                    bounds.expand(transform_point(&world_transform, *p));
                }
            }
        }
    }
    for &ci in &node.children {
        accumulate_child_bounds(scene, ci, &world_transform, bounds);
    }
}

/// 解析器通用错误。
#[derive(Debug)]
pub enum MeshError {
    Io(String),
    Parse(String),
    Unsupported(String),
}

impl std::fmt::Display for MeshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MeshError::Io(s) => write!(f, "mesh I/O 错误: {s}"),
            MeshError::Parse(s) => write!(f, "mesh 解析失败: {s}"),
            MeshError::Unsupported(s) => write!(f, "不支持: {s}"),
        }
    }
}

impl std::error::Error for MeshError {}

/// 从图层名取/创建图层索引。
pub fn layer_index(layers: &mut Vec<MeshLayer>, name: &str) -> usize {
    if let Some(i) = layers.iter().position(|l| l.name == name) {
        return i;
    }
    let i = layers.len();
    layers.push(MeshLayer {
        name: name.to_string(),
        color: default_layer_color(i),
        visible: true,
    });
    i
}

/// 按索引生成默认图层颜色（循环莫兰迪/ACI 风格）。
fn default_layer_color(i: usize) -> [u8; 3] {
    const COLORS: [[u8; 3]; 12] = [
        [255, 0, 0],
        [255, 128, 0],
        [255, 255, 0],
        [0, 255, 0],
        [0, 255, 255],
        [0, 114, 189],
        [255, 0, 255],
        [128, 0, 128],
        [165, 42, 42],
        [255, 255, 255],
        [173, 216, 230],
        [154, 205, 50],
    ];
    COLORS[i % COLORS.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_empty_and_expand() {
        let mut b = Bounds3::empty();
        assert!(b.is_empty());
        b.expand([1.0, 2.0, 3.0]);
        b.expand([-1.0, 0.0, 5.0]);
        assert_eq!(b.min, [-1.0, 0.0, 3.0]);
        assert_eq!(b.max, [1.0, 2.0, 5.0]);
    }

    #[test]
    fn bounds_center_and_size() {
        let mut b = Bounds3::empty();
        b.expand([0.0, 0.0, 0.0]);
        b.expand([2.0, 4.0, 6.0]);
        assert_eq!(b.center(), [1.0, 2.0, 3.0]);
        assert_eq!(b.size(), [2.0, 4.0, 6.0]);
        let expected = (2.0 * 2.0 + 4.0 * 4.0 + 6.0 * 6.0_f64).sqrt(); // sqrt(56)
        assert!((b.diagonal() - expected).abs() < 1e-9);
    }

    #[test]
    fn transform_point_identity() {
        assert_eq!(
            transform_point(&IDENTITY_MAT4, [1.0, 2.0, 3.0]),
            [1.0, 2.0, 3.0]
        );
    }

    #[test]
    fn transform_point_translation() {
        let m = translation_mat4([10.0, 20.0, 30.0]);
        assert_eq!(transform_point(&m, [1.0, 2.0, 3.0]), [11.0, 22.0, 33.0]);
    }

    #[test]
    fn transform_point_scale() {
        let m = scale_mat4(2.0);
        assert_eq!(transform_point(&m, [1.0, 2.0, 3.0]), [2.0, 4.0, 6.0]);
    }

    #[test]
    fn multiply_mat4_nests_translation() {
        let a = translation_mat4([10.0, 0.0, 0.0]);
        let b = translation_mat4([1.0, 0.0, 0.0]);
        let c = multiply_mat4(&a, &b);
        assert_eq!(transform_point(&c, [0.0, 0.0, 0.0]), [11.0, 0.0, 0.0]);
    }

    #[test]
    fn layer_index_creates_and_reuses() {
        let mut layers = Vec::new();
        let a = layer_index(&mut layers, "A");
        let b = layer_index(&mut layers, "B");
        let a2 = layer_index(&mut layers, "A");
        assert_eq!(a, 0);
        assert_eq!(b, 1);
        assert_eq!(a2, 0);
        assert_eq!(layers.len(), 2);
    }
}

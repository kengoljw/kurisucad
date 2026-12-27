//! `.skp → kurisucad_core::Scene` 主转换流程。
//!
//! 直接遍历 `SkpModel` 实例树（不走 `build_scene` 三角化），把边/圆弧/文字
//! 变换到世界坐标、转毫米、投影成二维，映射为 `kurisucad_core` 实体。

use crate::arc;
use crate::edge;
use crate::layer::{LayerMap, DEFAULT_LAYER};
use crate::transform::{self, IDENTITY};
use crate::unit::{Projection, INCH_TO_MM};
use kurisucad_core::{Entity, Meta, Scene, SourceInfo, Stats, Text};
use openskp::{Definition, EntityId, Instance, SkpModel, TextEntity};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// 最大实例嵌套深度（防环/炸弹）。
const MAX_DEPTH: usize = 32;

/// 转换选项。
#[derive(Debug, Clone)]
pub struct SkpOptions {
    /// 二维投影方向，默认俯视。
    pub projection: Projection,
    /// 丢弃隐藏边/面/实例/文字（默认 true）。
    pub drop_hidden: bool,
    /// 丢弃 soft/smooth 边（默认 false：先保留，可切换）。
    pub drop_soft: bool,
}

impl Default for SkpOptions {
    fn default() -> Self {
        Self {
            projection: Projection::Top,
            drop_hidden: true,
            drop_soft: false,
        }
    }
}

/// 转换错误。
#[derive(Debug)]
pub enum SkpError {
    /// openskp 打开/解析失败。
    Parse(String),
    /// 解析成功但 0 个可绘制实体（对齐“不许静默空图”铁律）。
    EmptySilent,
    /// 其它 I/O 错误。
    Io(String),
}

impl std::fmt::Display for SkpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SkpError::Parse(s) => write!(f, "skp 解析失败: {s}"),
            SkpError::EmptySilent => write!(f, "skp 解析成功但 0 个可绘制实体"),
            SkpError::Io(s) => write!(f, "skp I/O 错误: {s}"),
        }
    }
}

impl std::error::Error for SkpError {}

/// 从文件路径解析并转换。
pub fn skp_to_scene(path: &Path, opts: &SkpOptions) -> Result<Scene, SkpError> {
    let skp = openskp::SkpFile::open(path).map_err(|e| SkpError::Parse(e.to_string()))?;
    let model = skp
        .parse(&openskp::ParseOptions::default())
        .map_err(|e| SkpError::Parse(e.to_string()))?;
    model_to_scene(&model, opts)
}

/// 从已解析的 `SkpModel` 转换（便于测试注入）。
pub fn model_to_scene(model: &SkpModel, opts: &SkpOptions) -> Result<Scene, SkpError> {
    let mut ctx = Ctx::new(model, opts);
    let root = model.root();
    let matrix = IDENTITY;
    walk_definition(root, &matrix, DEFAULT_LAYER, &mut Vec::new(), &mut ctx);

    if ctx.entities.is_empty() && ctx.texts.is_empty() {
        return Err(SkpError::EmptySilent);
    }

    let (extmin, extmax) = ctx.bbox();
    let mut by_layer: std::collections::BTreeMap<String, i64> = Default::default();
    for e in &ctx.entities {
        let name = ctx.layer_name_of(e.layer);
        *by_layer.entry(name).or_insert(0) += 1;
    }
    let n = ctx.entities.len() as u64;
    let stats = Stats {
        entities: n,
        serialized: n,
        texts: ctx.texts.len() as u64,
        by_layer,
        ..Default::default()
    };

    Ok(Scene {
        meta: Meta {
            dwg: format!("skp:{}", model.version),
            units: "Millimeter".to_string(),
            insunits: 4, // AutoCAD mm
            extmin,
            extmax,
            source: Some(SourceInfo {
                format: "SketchUp".to_string(),
                projection: Some(opts.projection.id().to_string()),
                label: Some(format!(
                    "SketchUp 线稿预览 · {}投影",
                    opts.projection.label()
                )),
                version: Some(format!(
                    "openskp {} · SU {}",
                    env!("CARGO_PKG_VERSION"),
                    model.version
                )),
            }),
        },
        layers: ctx.layer_map.layers.clone(),
        entities: ctx.entities,
        texts: ctx.texts,
        sheets: Vec::new(),
        stats,
        blocks: Default::default(),
        layouts: Vec::new(),
    })
}

/// 转换上下文（可变状态）。
pub(crate) struct Ctx<'a> {
    pub(crate) model: &'a SkpModel,
    pub(crate) opts: &'a SkpOptions,
    pub(crate) layer_map: LayerMap,
    pub(crate) entities: Vec<Entity>,
    pub(crate) texts: Vec<Text>,
    handle: u64,
    /// 二维包围盒累积。
    bb_min: [f64; 2],
    bb_max: [f64; 2],
}

impl<'a> Ctx<'a> {
    fn new(model: &'a SkpModel, opts: &'a SkpOptions) -> Self {
        Self {
            model,
            opts,
            layer_map: LayerMap::from_model(model),
            entities: Vec::new(),
            texts: Vec::new(),
            handle: 1,
            bb_min: [f64::INFINITY; 2],
            bb_max: [f64::NEG_INFINITY; 2],
        }
    }

    pub(crate) fn next_handle(&mut self) -> u64 {
        let h = self.handle;
        self.handle += 1;
        h
    }

    pub(crate) fn layer_name_of(&self, idx: u16) -> String {
        self.layer_map
            .layers
            .get(idx as usize)
            .map(|l| l.name.clone())
            .unwrap_or_else(|| DEFAULT_LAYER.to_string())
    }

    pub(crate) fn extend_bbox(&mut self, p: [f64; 2]) {
        self.bb_min[0] = self.bb_min[0].min(p[0]);
        self.bb_min[1] = self.bb_min[1].min(p[1]);
        self.bb_max[0] = self.bb_max[0].max(p[0]);
        self.bb_max[1] = self.bb_max[1].max(p[1]);
    }

    fn bbox(&self) -> ([f64; 2], [f64; 2]) {
        if self.bb_min[0] > self.bb_max[0] {
            ([0.0, 0.0], [0.0, 0.0])
        } else {
            (self.bb_min, self.bb_max)
        }
    }

    /// 三维英寸点 → 二维毫米点（变换 + 单位 + 投影）。
    pub(crate) fn to_2d(&self, p_inch: [f64; 3], matrix: &[f64; 13]) -> [f64; 2] {
        let w = transform::transform_point(matrix, p_inch);
        let mm = [w[0] * INCH_TO_MM, w[1] * INCH_TO_MM, w[2] * INCH_TO_MM];
        self.opts.projection.project(mm)
    }

    /// 解析图层名 → (下标, 是否隐藏)。
    pub(crate) fn layer_idx(&self, name: &str) -> (u16, bool) {
        let idx = self.layer_map.index_of(name);
        let hidden = self.layer_map.is_hidden(name);
        (idx, hidden)
    }
}

/// 递归遍历一个定义（组件/组/根模型）。
fn walk_definition(
    def: &Definition,
    matrix: &[f64; 13],
    inherited_layer: &str,
    path: &mut Vec<EntityId>,
    ctx: &mut Ctx,
) {
    if path.len() >= MAX_DEPTH {
        return;
    }
    path.push(def.id);

    // 1) 建 edge_id → 面图层名 映射（面边界边的图层来自面）。
    let edge_face_layer = build_edge_face_layer(def, inherited_layer, ctx.model);
    // 2) 圆弧曲线 id 集合（其边单独画圆弧，跳过 chord 边）。
    let arc_ids: HashSet<EntityId> = def.arcs.keys().copied().collect();

    // 3) 边 → Line
    for e in def.edges.values() {
        if ctx.opts.drop_hidden && e.hidden {
            continue;
        }
        if ctx.opts.drop_soft && (e.soft || e.smooth) {
            continue;
        }
        // 跳过属于圆弧曲线的边（由 arc 统一绘制）。
        if let Some(cid) = e.curve_id {
            if arc_ids.contains(&cid) {
                continue;
            }
        }
        edge::emit_edge(e, def, matrix, inherited_layer, &edge_face_layer, ctx);
    }

    // 4) 圆弧 → 采样 Polyline
    for arc in def.arcs.values() {
        arc::emit_arc(arc, matrix, inherited_layer, ctx);
    }

    // 5) 文字 → Text
    for t in &def.texts {
        if ctx.opts.drop_hidden && t.hidden {
            continue;
        }
        emit_text(t, matrix, inherited_layer, ctx);
    }

    // 6) 实例 → 递归
    for inst in &def.instances {
        if ctx.opts.drop_hidden && inst.hidden {
            continue;
        }
        walk_instance(inst, matrix, inherited_layer, path, ctx);
    }

    path.pop();
}

/// 建 edge_id → 面图层名 映射。
fn build_edge_face_layer(
    def: &Definition,
    inherited_layer: &str,
    model: &SkpModel,
) -> HashMap<EntityId, String> {
    let mut map = HashMap::new();
    for face in def.faces.values() {
        if face.hidden {
            continue;
        }
        let name =
            crate::layer::resolve_layer_name(&face.layer, face.layer_id, inherited_layer, model);
        for loop_ in &face.loops {
            for ce in loop_ {
                map.entry(ce.edge_id).or_insert_with(|| name.clone());
            }
        }
    }
    map
}

/// 处理一个实例：解析目标定义、合成变换、递归。
fn walk_instance(
    inst: &Instance,
    parent_matrix: &[f64; 13],
    inherited_layer: &str,
    path: &mut Vec<EntityId>,
    ctx: &mut Ctx,
) {
    let Some(ref_id) = inst.ref_idx else {
        return;
    };
    // 环检测：目标定义已在当前路径上则跳过。
    if path.contains(&ref_id) {
        return;
    }
    let Some(def) = ctx.model.definitions.get(&ref_id) else {
        return;
    };
    // 实例自身图层覆盖。
    let inst_layer = if inst.layer.is_empty() {
        inherited_layer.to_string()
    } else {
        inst.layer.clone()
    };
    let child_matrix = transform::multiply(parent_matrix, &transform::to13(&inst.matrix));
    walk_definition(def, &child_matrix, &inst_layer, path, ctx);
}

/// 文字实体 → kurisucad_core Text。
fn emit_text(t: &TextEntity, matrix: &[f64; 13], inherited_layer: &str, ctx: &mut Ctx) {
    let point = t.point.or(t.label_point);
    let Some(p_inch) = point else {
        return;
    };
    let name = crate::layer::resolve_layer_name(&t.layer, None, inherited_layer, ctx.model);
    let (idx, hidden) = ctx.layer_idx(&name);
    if ctx.opts.drop_hidden && hidden {
        return;
    }
    let p2d = ctx.to_2d(p_inch, matrix);
    ctx.extend_bbox(p2d);
    let handle = ctx.next_handle();
    ctx.texts.push(Text {
        handle,
        layer: idx,
        text: t.text.clone(),
        at: p2d,
        height: 3.0, // SketchUp 默认字号近似（毫米），P0 线稿占位
        rotation: 0.0,
        halign: 0,
        valign: 0,
        style: "Standard".to_string(),
    });
}

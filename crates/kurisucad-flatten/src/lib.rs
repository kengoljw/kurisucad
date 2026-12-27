//! 加载时展平：把块引用/属性/文字统一转成世界坐标的绘制项。
//!
//! 每帧只做视口投影与剔除，不再重复离散化（大图性能），同时为测量
//! 提供端点吸附候选集。

use kurisucad_core::{Entity, EntityKind, HatchDefLine, Scene, Text};
use kurisucad_render::Xform;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// 一条已展开到世界坐标的折线。
pub struct FlatPolyline {
    pub handle: u64,
    pub layer: u16,
    pub color: Option<[u8; 3]>,
    pub linetype: Option<std::sync::Arc<str>>,
    pub lineweight: Option<f32>,
    /// 世界坐标包围盒 [minx,miny,maxx,maxy]（视口剔除用）。
    pub bbox: [f64; 4],
    pub pts: Vec<[f64; 2]>,
}

/// 点实体。
pub struct FlatPoint {
    pub handle: u64,
    pub layer: u16,
    pub color: Option<[u8; 3]>,
    pub at: [f64; 2],
}

/// 文字实体（已应用块变换）。
pub struct FlatText {
    pub handle: u64,
    pub layer: u16,
    pub color: Option<[u8; 3]>,
    pub text: Text,
    /// 世界坐标包围盒 [minx,miny,maxx,maxy]（视口剔除/空间索引用）。
    pub bbox: [f64; 4],
}

/// 实心填充：一组闭合边界环（世界坐标）。
pub struct FlatFill {
    pub handle: u64,
    pub layer: u16,
    pub color: Option<[u8; 3]>,
    /// 世界坐标包围盒 [minx,miny,maxx,maxy]（视口剔除用）。
    pub bbox: [f64; 4],
    pub loops: Vec<Vec<[f64; 2]>>,
}

/// 图纸空间视口（已变换到当前平面坐标）。
pub struct FlatViewport {
    pub layer: u16,
    pub color: Option<[u8; 3]>,
    /// 图纸空间视口矩形包围盒 [minx,miny,maxx,maxy]。
    pub bbox: [f64; 4],
    pub view_ctr: [f64; 2],
    pub view_size: f64,
}

/// 展平后的整张图纸。
#[derive(Default)]
pub struct FlatScene {
    pub polylines: Vec<FlatPolyline>,
    pub points: Vec<FlatPoint>,
    pub texts: Vec<FlatText>,
    /// 实心填充（HATCH solid）。
    pub fills: Vec<FlatFill>,
    /// 图纸空间视口（模型空间布局通常为空）。
    pub viewports: Vec<FlatViewport>,
    /// 折线/文字/点的空间索引：视口查询只返回相交项，避免每帧遍历
    /// 百万级块展开实例（大图缩放卡死的根因）。
    pub poly_bvh: Bvh,
    pub text_bvh: Bvh,
    pub point_bvh: Bvh,
    pub fill_bvh: Bvh,
    /// 因嵌套块深度超限被截断的块引用数量。
    pub truncated: usize,
    /// 块句柄无效而被跳过的 INSERT 数量。
    pub bad_inserts: usize,
    /// 完全重合的重复 INSERT（无属性）被跳过的数量。
    pub deduped_inserts: usize,
    /// 是否触发大图展平上限（部分几何/文字未展开，界面会提示）。
    pub limited: bool,
    /// 超大图纸：块内几何不预先全量展开，按视口/瓦片惰性展开并缓存。
    pub lazy: Option<LazyGeometry>,
}

/// 大图展平硬上限：防止异常图纸把内存打满导致整机卡死。
const MAX_FLAT_POLYLINES: usize = 4_000_000;
const MAX_FLAT_TEXTS: usize = 1_200_000;

/// 预估几何图元超过此值时启用块实例按需展开（K1K1 全量约 348 万条折线）。
const LAZY_GEOMETRY_THRESHOLD: u64 = 400_000;
/// 单个块实例展开后少于该图元数时整棵子树缓存；更大的块继续向下拆分。
const CACHE_BLOCK_MAX_PRIMS: u64 = 2_000;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct LazyKey {
    pub block: u64,
    pub xf: [u64; 6],
    /// 0 = 整个块子树；1 = 只含该块自身的直接几何（非子 INSERT）。
    pub part: u8,
    /// 引用该块的有效插入图层（块内 0 层实体继承）与颜色（ByBlock 继承）。
    pub layer: u16,
    pub color: u32,
    /// XCLIP 裁剪多边形编号（0=无裁剪，>0 对应 LazyGeometry.clips 下标+1）。
    pub clip_id: u32,
}

impl LazyKey {
    pub fn cache_key(&self) -> (u64, u8, u16, u32, u64) {
        // 裁剪块的局部裁剪多边形取决于实例变换，裁剪实例按 xf+clip 独立缓存；
        // 未裁剪块保持按块共享一份缓存。
        let clip_key = if self.clip_id == 0 {
            0
        } else {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.clip_id.hash(&mut h);
            self.xf.hash(&mut h);
            h.finish()
        };
        (
            self.block,
            if self.part == 1 { 1 } else { 0 },
            self.layer,
            self.color,
            clip_key,
        )
    }
}

/// 块展开上下文：父 INSERT 的有效图层与颜色；块内 0 层实体继承。
#[derive(Clone, Copy, Debug)]
pub(crate) struct LayerCtx {
    pub layer: u16,
    pub color: Option<[u8; 3]>,
}

impl LayerCtx {
    pub(crate) const TOP: LayerCtx = LayerCtx {
        layer: 0,
        color: None,
    };
    pub(crate) fn encode_color(c: Option<[u8; 3]>) -> u32 {
        match c {
            Some([r, g, b]) => 0x0100_0000 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32,
            None => 0,
        }
    }
    pub(crate) fn decode_color(v: u32) -> Option<[u8; 3]> {
        if v & 0xFF00_0000 != 0 {
            Some([
                ((v >> 16) & 0xFF) as u8,
                ((v >> 8) & 0xFF) as u8,
                (v & 0xFF) as u8,
            ])
        } else {
            None
        }
    }
}

fn layer_hidden(scene: &Scene, layer: u16) -> bool {
    scene
        .layers
        .get(layer as usize)
        .map_or(false, |l| l.frozen || l.off)
}

/// 计算实体在父块上下文下的有效图层与颜色：0 层继承 INSERT 图层，颜色缺省继承
/// INSERT 的显式颜色（ByBlock 近似；ByLayer 非 0 层仍回落自身图层色）。
fn resolve_ctx(parent: LayerCtx, e: &Entity) -> LayerCtx {
    if e.layer == 0 {
        LayerCtx {
            layer: parent.layer,
            color: e.color.or(parent.color),
        }
    } else {
        LayerCtx {
            layer: e.layer,
            color: e.color,
        }
    }
}

#[derive(Default)]
pub struct CachedPrims {
    pub polylines: Vec<FlatPolyline>,
    pub fills: Vec<FlatFill>,
    pub points: Vec<FlatPoint>,
}

#[derive(Clone, Copy, Default)]
struct BlockMetric {
    bbox: Option<[f64; 4]>,
    count: u64,
    direct_bbox: Option<[f64; 4]>,
    direct_count: u64,
}

struct LazyRoot {
    block: u64,
    xf: Xform,
    bbox: [f64; 4],
    layer: u16,
    color: u32,
    clip_id: u32,
}

/// 视口内命中的可缓存块实例（供渲染时按屏幕尺寸优先排序）。
pub struct LazyDrawItem {
    pub key: LazyKey,
    #[allow(dead_code)]
    pub bbox: [f64; 4],
    pub score: f32,
}

pub struct LazyGeometry {
    roots: Vec<LazyRoot>,
    root_bvh: Bvh,
    metrics: HashMap<u64, BlockMetric>,
    /// 块定义级本地几何缓存：同一块的所有实例共享，只缓存一份，
    /// 每帧按实例变换到视口绘制；不再为每个实例复制整棵子树。
    pub local_cache: RefCell<HashMap<(u64, u8, u16, u32, u64), CachedPrims>>,
    /// XCLIP 裁剪多边形（世界坐标；LazyKey.clip_id = 下标+1）。
    pub(crate) clips: Vec<Vec<[f64; 2]>>,
    pub estimated_prims: u64,
}

fn xf_to_bits(xf: &Xform) -> [u64; 6] {
    [
        xf.sx.to_bits(),
        xf.sy.to_bits(),
        xf.cos.to_bits(),
        xf.sin.to_bits(),
        xf.tx.to_bits(),
        xf.ty.to_bits(),
    ]
}

pub fn xf_from_bits(b: &[u64; 6]) -> Xform {
    Xform {
        sx: f64::from_bits(b[0]),
        sy: f64::from_bits(b[1]),
        cos: f64::from_bits(b[2]),
        sin: f64::from_bits(b[3]),
        tx: f64::from_bits(b[4]),
        ty: f64::from_bits(b[5]),
    }
}

fn bbox_of_points(polys: &[Vec<[f64; 2]>]) -> Option<[f64; 4]> {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut any = false;
    for poly in polys {
        for p in poly {
            if p[0].is_finite() && p[1].is_finite() {
                b[0] = b[0].min(p[0]);
                b[1] = b[1].min(p[1]);
                b[2] = b[2].max(p[0]);
                b[3] = b[3].max(p[1]);
                any = true;
            }
        }
    }
    any.then_some(b)
}

fn union_bbox(a: Option<[f64; 4]>, b: Option<[f64; 4]>) -> Option<[f64; 4]> {
    match (a, b) {
        (Some(a), Some(b)) => Some([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn transform_bbox(bbox: &[f64; 4], xf: &Xform) -> [f64; 4] {
    let pts = [
        [bbox[0], bbox[1]],
        [bbox[2], bbox[1]],
        [bbox[2], bbox[3]],
        [bbox[0], bbox[3]],
    ];
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for p in pts {
        let q = xf.apply(p);
        b[0] = b[0].min(q[0]);
        b[1] = b[1].min(q[1]);
        b[2] = b[2].max(q[0]);
        b[3] = b[3].max(q[1]);
    }
    b
}

fn bbox_intersects(a: &[f64; 4], b: &[f64; 4]) -> bool {
    a[2] >= b[0] && a[0] <= b[2] && a[3] >= b[1] && a[1] <= b[3]
}

fn entity_geometry_bbox(e: &Entity) -> Option<[f64; 4]> {
    if let EntityKind::Hatch { loops, .. } = &e.kind {
        return bbox_of_points(loops);
    }
    let polys = kurisucad_render::entity_polylines_fixed(e);
    bbox_of_points(&polys)
}

fn entity_geom_weight(e: &Entity) -> u64 {
    match &e.kind {
        EntityKind::Hatch { solid: false, .. } => 256,
        _ => 1,
    }
}

fn compute_block_metric(
    handle: u64,
    scene: &Scene,
    metrics: &mut HashMap<u64, BlockMetric>,
    visiting: &mut Vec<u64>,
) -> BlockMetric {
    if let Some(m) = metrics.get(&handle) {
        return *m;
    }
    if visiting.contains(&handle) || visiting.len() > 16 {
        return BlockMetric::default();
    }
    let Some(children) = scene.blocks.get(&handle) else {
        let m = BlockMetric::default();
        metrics.insert(handle, m);
        return m;
    };
    visiting.push(handle);
    let mut m = BlockMetric::default();
    for e in children {
        match &e.kind {
            EntityKind::Text(_) | EntityKind::MText { .. } => {}
            EntityKind::Insert {
                block,
                at,
                scale,
                rot,
                ..
            } => {
                if e.layer != 0 && layer_hidden(scene, e.layer) {
                    continue;
                }
                if let Ok(ch) = u64::from_str_radix(block.trim(), 16) {
                    if scene.blocks.contains_key(&ch) && !visiting.contains(&ch) {
                        let cm = compute_block_metric(ch, scene, metrics, visiting);
                        let core_xf = Xform::from_insert(*at, *scale, *rot);
                        if let Some(cb) = cm.bbox {
                            let tb = transform_bbox(&cb, &core_xf);
                            m.bbox = union_bbox(m.bbox, Some(tb));
                        }
                        m.count = m.count.saturating_add(cm.count).min(10_000_000);
                    }
                }
            }
            _ => {
                if let Some(b) = entity_geometry_bbox(e) {
                    m.direct_bbox = union_bbox(m.direct_bbox, Some(b));
                    m.bbox = union_bbox(m.bbox, Some(b));
                }
                let w = entity_geom_weight(e);
                m.direct_count = m.direct_count.saturating_add(w).min(10_000_000);
                m.count = m.count.saturating_add(w).min(10_000_000);
            }
        }
    }
    visiting.pop();
    metrics.insert(handle, m);
    m
}

fn compute_block_metrics(scene: &Scene) -> HashMap<u64, BlockMetric> {
    let mut metrics = HashMap::new();
    let mut visiting = Vec::new();
    for &h in scene.blocks.keys() {
        compute_block_metric(h, scene, &mut metrics, &mut visiting);
    }
    metrics
}

fn estimate_geometry(scene: &Scene, metrics: &HashMap<u64, BlockMetric>, roots: &[Entity]) -> u64 {
    let mut total: u64 = 0;
    let mut seen_root: HashSet<InsertKey> = HashSet::new();
    for e in roots {
        if let Some(key) = insert_key(e) {
            if !seen_root.insert(key) {
                continue;
            }
        }
        if let EntityKind::Insert { block, .. } = &e.kind {
            if layer_hidden(scene, e.layer) {
                continue;
            }
            if let Ok(h) = u64::from_str_radix(block.trim(), 16) {
                if let Some(m) = metrics.get(&h) {
                    total = total.saturating_add(m.count).min(10_000_000_000);
                }
            }
        } else if !matches!(e.kind, EntityKind::Text(_) | EntityKind::MText { .. }) {
            total = total
                .saturating_add(entity_geom_weight(e))
                .min(10_000_000_000);
        }
    }
    total
}

impl LazyGeometry {
    fn build(
        scene: &Scene,
        metrics: HashMap<u64, BlockMetric>,
        estimated: u64,
        root_entities: &[Entity],
    ) -> Self {
        let mut roots = Vec::new();
        let mut clips: Vec<Vec<[f64; 2]>> = Vec::new();
        let mut seen_root: HashSet<InsertKey> = HashSet::new();
        for e in root_entities {
            let EntityKind::Insert {
                block,
                at,
                scale,
                rot,
                clip,
                ..
            } = &e.kind
            else {
                continue;
            };
            if let Some(key) = insert_key(e) {
                if !seen_root.insert(key) {
                    continue;
                }
            }
            let ins = resolve_ctx(LayerCtx::TOP, e);
            if layer_hidden(scene, ins.layer) {
                continue;
            }
            let Ok(handle) = u64::from_str_radix(block.trim(), 16) else {
                continue;
            };
            let Some(m) = metrics.get(&handle) else {
                continue;
            };
            let Some(local) = m.bbox else {
                continue;
            };
            let xf = Xform::from_insert(*at, *scale, *rot);
            let bbox = transform_bbox(&local, &xf);
            if bbox[0].is_finite() {
                let clip_id = if clip.len() >= 3 {
                    clips.push(clip.clone());
                    clips.len() as u32
                } else {
                    0
                };
                roots.push(LazyRoot {
                    block: handle,
                    xf,
                    bbox,
                    layer: ins.layer,
                    color: LayerCtx::encode_color(ins.color),
                    clip_id,
                });
            }
        }
        let root_bvh = Bvh::build(roots.len(), |i| roots[i].bbox);
        Self {
            roots,
            root_bvh,
            metrics,
            local_cache: RefCell::new(HashMap::new()),
            clips,
            estimated_prims: estimated,
        }
    }

    /// 收集视口内命中的块实例（大块自动拆到子块/直接几何段），按屏幕尺寸排序并限量。
    pub fn collect_visible(
        &self,
        scene: &Scene,
        vis_bbox: [f64; 4],
        scale: f64,
        min_px: f64,
        max_items: usize,
    ) -> Vec<LazyDrawItem> {
        let mut out: Vec<LazyDrawItem> = Vec::new();
        let mut seen: HashSet<LazyKey> = HashSet::new();
        let mut guard: Vec<u64> = Vec::new();
        let collect_cap = max_items.saturating_mul(8).max(32);
        self.root_bvh.for_each_in_until(vis_bbox, |ri| {
            if out.len() >= collect_cap {
                return false;
            }
            let root = &self.roots[ri];
            let root_ctx = LayerCtx {
                layer: root.layer,
                color: LayerCtx::decode_color(root.color),
            };
            collect_block_visible(
                scene,
                &self.metrics,
                root.block,
                root.xf,
                0,
                &mut guard,
                vis_bbox,
                scale,
                min_px,
                collect_cap,
                &mut seen,
                &mut out,
                root_ctx,
                root.clip_id,
            );
            out.len() < collect_cap
        });
        out.sort_unstable_by(|a, b| {
            b.score.total_cmp(&a.score).then_with(|| {
                a.key
                    .block
                    .cmp(&b.key.block)
                    .then_with(|| a.key.xf.cmp(&b.key.xf))
                    .then_with(|| a.key.part.cmp(&b.key.part))
            })
        });
        out.truncate(max_items);
        out
    }

    /// 确保该块定义的本地几何已缓存（按块句柄只生成一次）。
    pub fn ensure_local(&self, scene: &Scene, key: &LazyKey) {
        let ck = key.cache_key();
        if self.local_cache.borrow().contains_key(&ck) {
            return;
        }
        let mut prims = CachedPrims::default();
        let mut guard = Vec::new();
        let mut scratch = Scratch::default();
        let ctx = LayerCtx {
            layer: key.layer,
            color: LayerCtx::decode_color(key.color),
        };
        // 本地坐标展开；实例世界变换在绘制时再应用
        expand_block_geometry(
            scene,
            key.block,
            Xform::identity(),
            key.part == 1,
            0,
            &mut guard,
            &mut scratch,
            &mut prims,
            ctx,
        );
        if key.clip_id != 0 {
            if let Some(world_clip) = self.clips.get((key.clip_id - 1) as usize) {
                let xf = xf_from_bits(&key.xf);
                let local_clip: Vec<[f64; 2]> = world_clip
                    .iter()
                    .map(|p| xf_inverse_apply(&xf, *p))
                    .collect();
                prims.polylines = clip_polylines_clip(prims.polylines, &local_clip);
                prims.points = clip_points_clip(prims.points, &local_clip);
                prims.fills = clip_fills_clip(prims.fills, &local_clip);
            }
        }
        prims.polylines.sort_unstable_by(|a, b| {
            let sa = (a.bbox[2] - a.bbox[0]).max(a.bbox[3] - a.bbox[1]);
            let sb = (b.bbox[2] - b.bbox[0]).max(b.bbox[3] - b.bbox[1]);
            sb.total_cmp(&sa)
        });
        prims.fills.sort_unstable_by(|a, b| {
            let sa = (a.bbox[2] - a.bbox[0]) * (a.bbox[3] - a.bbox[1]);
            let sb = (b.bbox[2] - b.bbox[0]) * (b.bbox[3] - b.bbox[1]);
            sb.total_cmp(&sa)
        });
        self.local_cache.borrow_mut().insert(ck, prims);
    }
}

fn push_lazy_item(
    seen: &mut HashSet<LazyKey>,
    out: &mut Vec<LazyDrawItem>,
    key: LazyKey,
    bbox: [f64; 4],
    scale: f64,
    min_px: f64,
) {
    if !seen.insert(key) {
        return;
    }
    let sw = ((bbox[2] - bbox[0]) * scale).max((bbox[3] - bbox[1]) * scale);
    if sw < min_px {
        return;
    }
    out.push(LazyDrawItem {
        key,
        bbox,
        score: sw as f32,
    });
}

#[allow(clippy::too_many_arguments)]
fn collect_block_visible(
    scene: &Scene,
    metrics: &HashMap<u64, BlockMetric>,
    block: u64,
    xf: Xform,
    depth: usize,
    guard: &mut Vec<u64>,
    vis_bbox: [f64; 4],
    scale: f64,
    min_px: f64,
    collect_cap: usize,
    seen: &mut HashSet<LazyKey>,
    out: &mut Vec<LazyDrawItem>,
    ctx: LayerCtx,
    clip_id: u32,
) {
    if depth > 16 || out.len() >= collect_cap {
        return;
    }
    let Some(metric) = metrics.get(&block) else {
        return;
    };
    let Some(local) = metric.bbox else {
        return;
    };
    let wb = transform_bbox(&local, &xf);
    if !bbox_intersects(&wb, &vis_bbox) {
        return;
    }
    let sw = ((wb[2] - wb[0]) * scale).max((wb[3] - wb[1]) * scale);
    if sw < min_px {
        return;
    }
    if metric.count <= CACHE_BLOCK_MAX_PRIMS {
        let key = LazyKey {
            block,
            xf: xf_to_bits(&xf),
            part: 0,
            layer: ctx.layer,
            color: LayerCtx::encode_color(ctx.color),
            clip_id,
        };
        push_lazy_item(seen, out, key, wb, scale, min_px);
        return;
    }
    // 大块自身直接几何单独缓存
    if metric.direct_count > 0 {
        if let Some(db) = metric.direct_bbox {
            let dwb = transform_bbox(&db, &xf);
            if bbox_intersects(&dwb, &vis_bbox)
                && ((dwb[2] - dwb[0]) * scale).max((dwb[3] - dwb[1]) * scale) >= min_px
            {
                let key = LazyKey {
                    block,
                    xf: xf_to_bits(&xf),
                    part: 1,
                    layer: ctx.layer,
                    color: LayerCtx::encode_color(ctx.color),
                    clip_id,
                };
                push_lazy_item(seen, out, key, dwb, scale, min_px);
            }
        }
    }
    if depth >= 16 || guard.contains(&block) {
        return;
    }
    let Some(children) = scene.blocks.get(&block) else {
        return;
    };
    guard.push(block);
    for e in children {
        if out.len() >= collect_cap {
            break;
        }
        if let EntityKind::Insert {
            block: cb,
            at,
            scale: cs,
            rot,
            ..
        } = &e.kind
        {
            let child_ctx = resolve_ctx(ctx, e);
            if layer_hidden(scene, child_ctx.layer) {
                continue;
            }
            if let Ok(ch) = u64::from_str_radix(cb.trim(), 16) {
                if scene.blocks.contains_key(&ch) && !guard.contains(&ch) {
                    let cxf = xf.compose(&Xform::from_insert(*at, *cs, *rot));
                    collect_block_visible(
                        scene,
                        metrics,
                        ch,
                        cxf,
                        depth + 1,
                        guard,
                        vis_bbox,
                        scale,
                        min_px,
                        collect_cap,
                        seen,
                        out,
                        child_ctx,
                        clip_id,
                    );
                }
            }
        }
    }
    guard.pop();
}

/// 图元落点：直通展平（带硬上限）与块几何缓存（无上限）共用同一套展开逻辑。
/// 旧实现是两份拷贝，且上限判定只在直通那份里；收口成一份后各路径的上限语义
/// 由 `PrimSink` 实现显式承担，行为与旧实现逐条一致。
trait PrimSink {
    fn push_point(&mut self, p: FlatPoint);
    fn push_fill(&mut self, f: FlatFill);
    /// 追加折线；返回 false 表示已达图元上限（此时 `limited` 已置真）。
    fn push_polyline(&mut self, pl: FlatPolyline) -> bool;
}

impl PrimSink for CachedPrims {
    fn push_point(&mut self, p: FlatPoint) {
        self.points.push(p);
    }
    fn push_fill(&mut self, f: FlatFill) {
        self.fills.push(f);
    }
    fn push_polyline(&mut self, pl: FlatPolyline) -> bool {
        self.polylines.push(pl);
        true
    }
}

impl PrimSink for FlatScene {
    fn push_point(&mut self, p: FlatPoint) {
        self.points.push(p);
    }
    fn push_fill(&mut self, f: FlatFill) {
        self.fills.push(f);
    }
    fn push_polyline(&mut self, pl: FlatPolyline) -> bool {
        if self.polylines.len() >= MAX_FLAT_POLYLINES {
            self.limited = true;
            return false;
        }
        self.polylines.push(pl);
        true
    }
}

/// 逐条实体复用外层 `Vec`，避免每条折线都新建一个外层 `Vec`。
#[derive(Default)]
struct Scratch {
    polys: Vec<Vec<[f64; 2]>>,
}

/// 单实体的几何（点/填充/折线）展开到世界坐标。文字与块引用由调用方处理。
fn emit_geometry<S: PrimSink>(
    e: &Entity,
    xf: Xform,
    ctx: LayerCtx,
    scratch: &mut Scratch,
    sink: &mut S,
) {
    match &e.kind {
        EntityKind::Text(_) | EntityKind::MText { .. } | EntityKind::Insert { .. } => {}
        EntityKind::Point { at } => sink.push_point(FlatPoint {
            handle: e.handle,
            layer: ctx.layer,
            color: ctx.color,
            at: xf.apply(*at),
        }),
        EntityKind::Viewport { .. } => {}
        EntityKind::Hatch {
            solid,
            loops,
            pattern,
            angle,
            scale,
            deflines,
        } => {
            let world_loops: Vec<Vec<[f64; 2]>> = loops
                .iter()
                .filter(|l| l.len() >= 3)
                .map(|l| kurisucad_render::transform_polyline(l, &xf))
                .collect();
            if world_loops.is_empty() {
                return;
            }
            if *solid {
                let mut bbox = [
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                ];
                for lp in &world_loops {
                    for p in lp {
                        bbox[0] = bbox[0].min(p[0]);
                        bbox[1] = bbox[1].min(p[1]);
                        bbox[2] = bbox[2].max(p[0]);
                        bbox[3] = bbox[3].max(p[1]);
                    }
                }
                if bbox[0].is_finite() {
                    sink.push_fill(FlatFill {
                        handle: e.handle,
                        layer: ctx.layer,
                        color: ctx.color,
                        bbox,
                        loops: world_loops,
                    });
                }
            } else {
                // 图案填充：按真实 deflines（已含角度/比例）生成划线族，
                // 局部坐标生成后统一应用当前块变换。
                let local_segs = hatch_pattern_segments(loops, deflines, pattern, *angle, *scale);
                let linetype: Option<Arc<str>> = e.linetype.as_deref().map(Arc::from);
                for (a, b) in local_segs {
                    let a = xf.apply(a);
                    let b = xf.apply(b);
                    if !sink.push_polyline(FlatPolyline {
                        handle: e.handle,
                        layer: ctx.layer,
                        color: ctx.color,
                        linetype: linetype.clone(),
                        lineweight: e.lineweight,
                        bbox: [
                            a[0].min(b[0]),
                            a[1].min(b[1]),
                            a[0].max(b[0]),
                            a[1].max(b[1]),
                        ],
                        pts: vec![a, b],
                    }) {
                        break;
                    }
                }
            }
        }
        _ => {
            let mut polys = std::mem::take(&mut scratch.polys);
            kurisucad_render::entity_polylines_fixed_into(e, &mut polys);
            let linetype: Option<Arc<str>> = e.linetype.as_deref().map(Arc::from);
            for mut poly in polys.drain(..) {
                if poly.len() < 2 {
                    continue;
                }
                // 就地变换：数值与 transform_polyline 逐点一致，省一次分配+拷贝。
                kurisucad_render::transform_polyline_in_place(&mut poly, &xf);
                let mut bbox = [
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                ];
                for p in &poly {
                    bbox[0] = bbox[0].min(p[0]);
                    bbox[1] = bbox[1].min(p[1]);
                    bbox[2] = bbox[2].max(p[0]);
                    bbox[3] = bbox[3].max(p[1]);
                }
                sink.push_polyline(FlatPolyline {
                    handle: e.handle,
                    layer: ctx.layer,
                    color: ctx.color,
                    linetype: linetype.clone(),
                    lineweight: e.lineweight,
                    bbox,
                    pts: poly,
                });
            }
            scratch.polys = polys;
        }
    }
}

fn expand_block_geometry(
    scene: &Scene,
    block: u64,
    xf: Xform,
    direct_only: bool,
    depth: usize,
    guard: &mut Vec<u64>,
    scratch: &mut Scratch,
    out: &mut CachedPrims,
    ctx: LayerCtx,
) {
    if depth > 16 || guard.contains(&block) {
        return;
    }
    let Some(children) = scene.blocks.get(&block) else {
        return;
    };
    guard.push(block);
    for e in children {
        match &e.kind {
            EntityKind::Text(_) | EntityKind::MText { .. } => {}
            EntityKind::Insert {
                block: cb,
                at,
                scale,
                rot,
                ..
            } => {
                if direct_only {
                    continue;
                }
                let child_ctx = resolve_ctx(ctx, e);
                if layer_hidden(scene, child_ctx.layer) {
                    continue;
                }
                if let Ok(ch) = u64::from_str_radix(cb.trim(), 16) {
                    if scene.blocks.contains_key(&ch) && !guard.contains(&ch) {
                        let cxf = xf.compose(&Xform::from_insert(*at, *scale, *rot));
                        expand_block_geometry(
                            scene,
                            ch,
                            cxf,
                            false,
                            depth + 1,
                            guard,
                            scratch,
                            out,
                            child_ctx,
                        );
                    }
                }
            }
            _ => {
                let ec = resolve_ctx(ctx, e);
                emit_geometry(e, xf, ec, scratch, out);
            }
        }
    }
    guard.pop();
}

fn xf_inverse_apply(xf: &Xform, p: [f64; 2]) -> [f64; 2] {
    let dx = p[0] - xf.tx;
    let dy = p[1] - xf.ty;
    let rx = xf.cos * dx + xf.sin * dy;
    let ry = -xf.sin * dx + xf.cos * dy;
    let sx = if xf.sx.abs() < 1e-15 { 1e-15 } else { xf.sx };
    let sy = if xf.sy.abs() < 1e-15 { 1e-15 } else { xf.sy };
    [rx / sx, ry / sy]
}

fn point_in_poly(p: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let n = poly.len();
    if n < 3 {
        return true;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = (poly[i][0], poly[i][1]);
        let (xj, yj) = (poly[j][0], poly[j][1]);
        if ((yi > p[1]) != (yj > p[1])) && (p[0] < (xj - xi) * (p[1] - yi) / (yj - yi + 1e-30) + xi)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn poly_bounds(poly: &[[f64; 2]]) -> (f64, f64, f64, f64) {
    let mut minx = f64::INFINITY;
    let mut miny = f64::INFINITY;
    let mut maxx = f64::NEG_INFINITY;
    let mut maxy = f64::NEG_INFINITY;
    for p in poly {
        minx = minx.min(p[0]);
        miny = miny.min(p[1]);
        maxx = maxx.max(p[0]);
        maxy = maxy.max(p[1]);
    }
    (minx, miny, maxx, maxy)
}

/// 线段裁剪到简单多边形（支持凹多边形），返回若干在内部的子段。
fn clip_segment_poly_bb(
    a: [f64; 2],
    b: [f64; 2],
    poly: &[[f64; 2]],
    bb: (f64, f64, f64, f64),
) -> Vec<([f64; 2], [f64; 2])> {
    if poly.len() < 3 {
        return vec![(a, b)];
    }
    let (minx, miny, maxx, maxy) = bb;
    if a[0].max(b[0]) < minx
        || a[0].min(b[0]) > maxx
        || a[1].max(b[1]) < miny
        || a[1].min(b[1]) > maxy
    {
        return Vec::new();
    }
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let mut ts = vec![0.0f64, 1.0f64];
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let (ax, ay) = (poly[j][0], poly[j][1]);
        let (bx, by) = (poly[i][0], poly[i][1]);
        let (ex, ey) = (bx - ax, by - ay);
        let den = dx * ey - dy * ex;
        if den.abs() > 1e-12 {
            let t = ((ax - a[0]) * ey - (ay - a[1]) * ex) / den;
            let u = ((ax - a[0]) * dy - (ay - a[1]) * dx) / den;
            if t > 0.0 && t < 1.0 && u >= -1e-9 && u <= 1.0 + 1e-9 {
                ts.push(t);
            }
        }
        j = i;
    }
    ts.sort_by(|x, y| x.total_cmp(y));
    let mut out = Vec::new();
    for w in ts.windows(2) {
        let (t0, t1) = (w[0], w[1]);
        if t1 - t0 < 1e-12 {
            continue;
        }
        let tm = (t0 + t1) * 0.5;
        if point_in_poly([a[0] + dx * tm, a[1] + dy * tm], poly) {
            out.push((
                [a[0] + dx * t0, a[1] + dy * t0],
                [a[0] + dx * t1, a[1] + dy * t1],
            ));
        }
    }
    out
}

fn clip_polylines_clip(v: Vec<FlatPolyline>, clip: &[[f64; 2]]) -> Vec<FlatPolyline> {
    let mut out = Vec::with_capacity(v.len());
    let bb = poly_bounds(clip);
    for pl in v {
        if pl.pts.len() < 2 {
            continue;
        }
        for seg in pl.pts.windows(2) {
            for (a, b) in clip_segment_poly_bb(seg[0], seg[1], clip, bb) {
                out.push(FlatPolyline {
                    handle: pl.handle,
                    layer: pl.layer,
                    color: pl.color,
                    linetype: pl.linetype.clone(),
                    lineweight: pl.lineweight,
                    bbox: [
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        a[0].max(b[0]),
                        a[1].max(b[1]),
                    ],
                    pts: vec![a, b],
                });
            }
        }
    }
    out
}

fn in_poly_bb(p: [f64; 2], clip: &[[f64; 2]], bb: (f64, f64, f64, f64)) -> bool {
    p[0] >= bb.0 && p[0] <= bb.2 && p[1] >= bb.1 && p[1] <= bb.3 && point_in_poly(p, clip)
}

fn clip_texts_clip(v: Vec<FlatText>, clip: &[[f64; 2]]) -> Vec<FlatText> {
    let bb = poly_bounds(clip);
    v.into_iter()
        .filter(|t| in_poly_bb(t.text.at, clip, bb))
        .collect()
}

fn clip_points_clip(v: Vec<FlatPoint>, clip: &[[f64; 2]]) -> Vec<FlatPoint> {
    let bb = poly_bounds(clip);
    v.into_iter()
        .filter(|p| in_poly_bb(p.at, clip, bb))
        .collect()
}

fn clip_fills_clip(v: Vec<FlatFill>, clip: &[[f64; 2]]) -> Vec<FlatFill> {
    let bb = poly_bounds(clip);
    v.into_iter()
        .filter(|f| {
            f.loops
                .first()
                .and_then(|lp| lp.first())
                .map_or(false, |p| in_poly_bb(*p, clip, bb))
        })
        .collect()
}

type InsertKey = (u64, [u64; 5], u16, Option<[u8; 3]>);

/// 只对无属性、同块同变换同图层的 INSERT 生成去重键；有属性时
/// 属性值可能不同，不能当作完全重合。
fn insert_key(e: &Entity) -> Option<InsertKey> {
    if let EntityKind::Insert {
        block,
        at,
        scale,
        rot,
        attribs,
        ..
    } = &e.kind
    {
        if !attribs.is_empty() {
            return None;
        }
        let handle = u64::from_str_radix(block.trim(), 16).ok()?;
        Some((
            handle,
            [
                at[0].to_bits(),
                at[1].to_bits(),
                scale[0].to_bits(),
                scale[1].to_bits(),
                rot.to_bits(),
            ],
            e.layer,
            e.color,
        ))
    } else {
        None
    }
}

/// 把模型空间展平（块引用递归展开，深度上限 16，自引用环短路）。
pub fn flatten(scene: &Scene) -> FlatScene {
    flatten_with_threshold(scene, LAZY_GEOMETRY_THRESHOLD)
}

/// 把指定图纸空间布局展平（块定义仍复用整张图的 blocks）。
pub fn flatten_layout(scene: &Scene, layout: usize) -> FlatScene {
    match scene.layouts.get(layout) {
        Some(l) => flatten_roots_with_threshold(scene, &l.entities, LAZY_GEOMETRY_THRESHOLD),
        None => FlatScene::default(),
    }
}

fn flatten_with_threshold(scene: &Scene, lazy_threshold: u64) -> FlatScene {
    flatten_roots_with_threshold(scene, &scene.entities, lazy_threshold)
}

fn flatten_roots_with_threshold(scene: &Scene, roots: &[Entity], lazy_threshold: u64) -> FlatScene {
    // 先估算块展开后的几何规模：超大图纸只全量展平文字（供搜索/标注），
    // 块内几何改为按视口实例惰性展开并做缓存，避免几百万折线占满内存。
    let metrics = compute_block_metrics(scene);
    let estimated = estimate_geometry(scene, &metrics, roots);
    if estimated > lazy_threshold {
        let mut out = flatten_lazy(scene, metrics, estimated, roots);
        finish_flat(&mut out);
        return out;
    }
    let mut out = FlatScene::default();
    let mut guard: Vec<u64> = Vec::new();
    let mut dedup = TextDeduper::default();
    let mut scratch = Scratch::default();
    // 根列表里完全重合的无属性块引用只展开一次。
    let mut seen_root: HashSet<InsertKey> = HashSet::new();
    for e in roots {
        if let Some(key) = insert_key(e) {
            if !seen_root.insert(key) {
                out.deduped_inserts += 1;
                continue;
            }
        }
        flatten_entity(
            scene,
            e,
            Xform::identity(),
            0,
            &mut guard,
            &mut dedup,
            &mut scratch,
            &mut out,
            LayerCtx::TOP,
        );
    }
    finish_flat(&mut out);
    out
}

/// 已展平内容的包围盒（布局切换取景、布局可用性判断用）；空图返回 None。
pub fn flat_bounds(flat: &FlatScene) -> Option<[f64; 4]> {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut add = |r: &[f64; 4]| {
        if r.iter().all(|v| v.is_finite()) {
            b[0] = b[0].min(r[0]);
            b[1] = b[1].min(r[1]);
            b[2] = b[2].max(r[2]);
            b[3] = b[3].max(r[3]);
        }
    };
    for p in &flat.polylines {
        add(&p.bbox);
    }
    for t in &flat.texts {
        add(&t.bbox);
    }
    for p in &flat.points {
        add(&[p.at[0], p.at[1], p.at[0], p.at[1]]);
    }
    for f in &flat.fills {
        add(&f.bbox);
    }
    for v in &flat.viewports {
        add(&v.bbox);
    }
    b.iter().all(|v| v.is_finite()).then_some(b)
}

/// 已展平内容是否有可绘制图元（模型空间空但图纸空间有内容时不能判空图）。
pub fn flat_has_geometry(flat: &FlatScene) -> bool {
    !flat.polylines.is_empty()
        || !flat.texts.is_empty()
        || !flat.points.is_empty()
        || !flat.fills.is_empty()
        || !flat.viewports.is_empty()
}

fn finish_flat(out: &mut FlatScene) {
    out.poly_bvh = Bvh::build(out.polylines.len(), |i| out.polylines[i].bbox);
    out.text_bvh = Bvh::build(out.texts.len(), |i| out.texts[i].bbox);
    out.point_bvh = Bvh::build(out.points.len(), |i| {
        let p = out.points[i].at;
        [p[0], p[1], p[0], p[1]]
    });
    out.fill_bvh = Bvh::build(out.fills.len(), |i| out.fills[i].bbox);
}

fn flatten_lazy(
    scene: &Scene,
    metrics: HashMap<u64, BlockMetric>,
    estimated: u64,
    roots: &[Entity],
) -> FlatScene {
    let mut out = FlatScene::default();
    let mut guard: Vec<u64> = Vec::new();
    let mut dedup = TextDeduper::default();
    let mut scratch = Scratch::default();
    let mut seen_root: HashSet<InsertKey> = HashSet::new();
    for e in roots {
        if let Some(key) = insert_key(e) {
            if !seen_root.insert(key) {
                out.deduped_inserts += 1;
                continue;
            }
        }
        match &e.kind {
            // 根块引用的几何不展开，只递归收集其中的文字（搜索/标注用）。
            EntityKind::Insert { .. } => {
                let ins = resolve_ctx(LayerCtx::TOP, e);
                if layer_hidden(scene, ins.layer) {
                    continue;
                }
                flatten_texts_only(
                    scene,
                    e,
                    Xform::identity(),
                    0,
                    &mut guard,
                    &mut dedup,
                    &mut out,
                    LayerCtx::TOP,
                );
            }
            _ => {
                flatten_entity(
                    scene,
                    e,
                    Xform::identity(),
                    0,
                    &mut guard,
                    &mut dedup,
                    &mut scratch,
                    &mut out,
                    LayerCtx::TOP,
                );
            }
        }
    }
    out.lazy = Some(LazyGeometry::build(scene, metrics, estimated, roots));
    out
}

/// 只收集块内文字/属性文字，不生成几何（惰性几何模式用）。
fn flatten_texts_only(
    scene: &Scene,
    e: &Entity,
    xf: Xform,
    depth: usize,
    guard: &mut Vec<u64>,
    dedup: &mut TextDeduper,
    out: &mut FlatScene,
    ctx: LayerCtx,
) {
    if depth > 16 {
        out.truncated += 1;
        return;
    }
    let ec = resolve_ctx(ctx, e);
    match &e.kind {
        EntityKind::Text(t) => {
            push_text_entity(e, xf, t.clone(), dedup, out, ec);
        }
        EntityKind::MText {
            text,
            at,
            h,
            rot,
            attach,
        } => {
            let at = xf.apply(*at);
            let (halign, valign) = kurisucad_scene::mtext_align(*attach);
            let t2 = Text {
                handle: e.handle,
                layer: ec.layer,
                text: text.clone(),
                at,
                height: h * xf.scale_mag(),
                rotation: rot + xf.rotation(),
                halign,
                valign,
                style: String::new(),
            };
            push_text_ready(e, t2, dedup, out, ec);
        }
        EntityKind::Insert {
            block,
            at,
            scale,
            rot,
            attribs,
            clip,
        } => {
            if layer_hidden(scene, ec.layer) {
                return;
            }
            let handle = match u64::from_str_radix(block.trim(), 16) {
                Ok(h) => h,
                Err(_) => {
                    out.bad_inserts += 1;
                    return;
                }
            };
            if guard.contains(&handle) || !scene.blocks.contains_key(&handle) {
                return;
            }
            let t0 = out.texts.len();
            let child_xf = xf.compose(&Xform::from_insert(*at, *scale, *rot));
            guard.push(handle);
            if let Some(children) = scene.blocks.get(&handle) {
                for c in children {
                    flatten_texts_only(scene, c, child_xf, depth + 1, guard, dedup, out, ec);
                }
            }
            for a in attribs {
                flatten_texts_only(scene, a, xf, depth + 1, guard, dedup, out, ec);
            }
            guard.pop();
            if clip.len() >= 3 {
                let tail = clip_texts_clip(out.texts.split_off(t0), clip);
                out.texts.extend(tail);
                dedup.rebuild(&out.texts);
            }
        }
        _ => {}
    }
}

fn push_text_entity(
    e: &Entity,
    xf: Xform,
    t: Text,
    dedup: &mut TextDeduper,
    out: &mut FlatScene,
    ec: LayerCtx,
) {
    let at = xf.apply(t.at);
    let mut t2 = t;
    t2.at = at;
    t2.layer = ec.layer;
    t2.height = t2.height * xf.scale_mag();
    t2.rotation = t2.rotation + xf.rotation();
    push_text_ready(e, t2, dedup, out, ec);
}

fn push_text_ready(
    e: &Entity,
    t2: Text,
    dedup: &mut TextDeduper,
    out: &mut FlatScene,
    ec: LayerCtx,
) {
    if out.texts.len() >= MAX_FLAT_TEXTS {
        out.limited = true;
        return;
    }
    let bbox = text_bbox(&t2);
    dedup.push(
        &mut out.texts,
        FlatText {
            handle: e.handle,
            layer: ec.layer,
            color: ec.color,
            text: t2,
            bbox,
        },
    );
}

/// 轴对齐包围盒 BVH：加载时一次性建立，每帧按视口范围查询。
/// 只存叶子桶内的下标数组，节点包围盒用于剪枝。
#[derive(Default)]
pub struct Bvh {
    nodes: Vec<BvhNode>,
    order: Vec<u32>,
    root: Option<u32>,
}

enum BvhNode {
    Leaf {
        bbox: [f64; 4],
        start: u32,
        count: u32,
    },
    Inner {
        bbox: [f64; 4],
        left: u32,
        right: u32,
    },
}

impl BvhNode {
    fn bbox(&self) -> [f64; 4] {
        match self {
            BvhNode::Leaf { bbox, .. } | BvhNode::Inner { bbox, .. } => *bbox,
        }
    }
}

fn morton2d(x: u32, y: u32) -> u64 {
    fn part1by1(mut n: u64) -> u64 {
        n &= 0x0000_ffff;
        n = (n | (n << 16)) & 0x0000_ffff_0000_ffff;
        n = (n | (n << 8)) & 0x00ff_00ff_00ff_00ff;
        n = (n | (n << 4)) & 0x0f0f_0f0f_0f0f_0f0f;
        n = (n | (n << 2)) & 0x3333_3333_3333_3333;
        n = (n | (n << 1)) & 0x5555_5555_5555_5555;
        n
    }
    part1by1(x as u64) | (part1by1(y as u64) << 1)
}

/// 按下标伴随数组做稳定 LSD 基数排序：`order` 按 `keys` 升序重排，
/// 相等键保持原相对次序（与稳定比较排序结果一致）。4 趟 × 8 位覆盖 u32。
fn stable_radix_sort_pair(order: &mut Vec<u32>, keys: &mut Vec<u32>) {
    let n = order.len();
    if n < 2 {
        return;
    }
    let mut tmp_order: Vec<u32> = vec![0; n];
    let mut tmp_keys: Vec<u32> = vec![0; n];
    for shift in [0u32, 8, 16, 24] {
        let mut count = [0usize; 256];
        for k in keys.iter() {
            count[((k >> shift) & 0xFF) as usize] += 1;
        }
        let mut sum = 0usize;
        for c in count.iter_mut() {
            let v = *c;
            *c = sum;
            sum += v;
        }
        for i in 0..n {
            let bucket = ((keys[i] >> shift) & 0xFF) as usize;
            let pos = count[bucket];
            count[bucket] = pos + 1;
            tmp_order[pos] = order[i];
            tmp_keys[pos] = keys[i];
        }
        std::mem::swap(order, &mut tmp_order);
        std::mem::swap(keys, &mut tmp_keys);
    }
}

impl Bvh {
    const LEAF_SIZE: usize = 64;

    /// 用 0..n 的下标构建 BVH；bbox_of 返回每项的 [minx,miny,maxx,maxy]。
    /// 采用 Morton 空间排序 + 固定叶子批量建树：只扫描图元两次、排序一次，
    /// 避免旧实现每层递归排序并反复访问图元造成超大图纸加载慢几十秒。
    pub fn build(n: usize, bbox_of: impl Fn(usize) -> [f64; 4]) -> Self {
        if n == 0 {
            return Self::default();
        }
        let (mut minx, mut miny, mut maxx, mut maxy) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        for i in 0..n {
            let b = bbox_of(i);
            if !(b[0].is_finite() && b[1].is_finite() && b[2].is_finite() && b[3].is_finite()) {
                continue;
            }
            minx = minx.min(b[0]);
            miny = miny.min(b[1]);
            maxx = maxx.max(b[2]);
            maxy = maxy.max(b[3]);
        }
        if !(minx.is_finite() && miny.is_finite() && maxx.is_finite() && maxy.is_finite()) {
            minx = 0.0;
            miny = 0.0;
            maxx = 1.0;
            maxy = 1.0;
        }
        let span = (maxx - minx).max(maxy - miny).max(1e-9);
        let mut order: Vec<u32> = (0..n as u32).collect();
        // Morton 键一次算好（morton2d 的 16 位交织结果正好落在 u32 内），
        // 再用稳定的 LSD 基数排序：稳定排序对相等键保持原下标的相对次序，
        // 因此排序结果与 `sort_by_cached_key` 逐项一致，但复杂度从 O(n log n)
        // 降到 O(n)（4 趟计数排序），大图建索引时间降一个量级。
        let mut keys: Vec<u32> = Vec::with_capacity(n);
        for id in &order {
            let b = bbox_of(*id as usize);
            let cx = (b[0] + b[2]) * 0.5;
            let cy = (b[1] + b[3]) * 0.5;
            let qx = (((cx - minx) / span).clamp(0.0, 1.0) * 65535.0) as u32;
            let qy = (((cy - miny) / span).clamp(0.0, 1.0) * 65535.0) as u32;
            keys.push(morton2d(qx, qy) as u32);
        }
        stable_radix_sort_pair(&mut order, &mut keys);
        let mut nodes: Vec<BvhNode> = Vec::with_capacity((n / Self::LEAF_SIZE + 1) * 2);
        let mut level: Vec<u32> = Vec::with_capacity(n / Self::LEAF_SIZE + 1);
        let mut start = 0usize;
        while start < n {
            let end = (start + Self::LEAF_SIZE).min(n);
            let mut bbox = [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ];
            for &id in &order[start..end] {
                let b = bbox_of(id as usize);
                if b[0].is_finite() && b[1].is_finite() && b[2].is_finite() && b[3].is_finite() {
                    bbox[0] = bbox[0].min(b[0]);
                    bbox[1] = bbox[1].min(b[1]);
                    bbox[2] = bbox[2].max(b[2]);
                    bbox[3] = bbox[3].max(b[3]);
                }
            }
            if !bbox[0].is_finite() {
                bbox = [0.0, 0.0, 0.0, 0.0];
            }
            let idx = nodes.len() as u32;
            nodes.push(BvhNode::Leaf {
                bbox,
                start: start as u32,
                count: (end - start) as u32,
            });
            level.push(idx);
            start = end;
        }
        while level.len() > 1 {
            let mut next: Vec<u32> = Vec::with_capacity((level.len() + 1) / 2);
            let mut i = 0usize;
            while i < level.len() {
                if i + 1 >= level.len() {
                    next.push(level[i]);
                    i += 1;
                    continue;
                }
                let l = level[i];
                let r = level[i + 1];
                let lb = nodes[l as usize].bbox();
                let rb = nodes[r as usize].bbox();
                let bbox = [
                    lb[0].min(rb[0]),
                    lb[1].min(rb[1]),
                    lb[2].max(rb[2]),
                    lb[3].max(rb[3]),
                ];
                let idx = nodes.len() as u32;
                nodes.push(BvhNode::Inner {
                    bbox,
                    left: l,
                    right: r,
                });
                next.push(idx);
                i += 2;
            }
            level = next;
        }
        Self {
            nodes,
            order,
            root: Some(level[0]),
        }
    }

    /// 遍历包围盒与 `query` 相交的所有项下标（未做层过滤）。
    pub fn for_each_in(&self, query: [f64; 4], mut f: impl FnMut(usize)) {
        self.for_each_in_until(query, |idx| {
            f(idx);
            true
        });
    }

    /// 遍历时回调返回 false 可提前终止，避免达到候选上限后继续扫描。
    pub fn for_each_in_until(&self, query: [f64; 4], mut f: impl FnMut(usize) -> bool) {
        self.for_each_in_where_until(query, |_| true, &mut |idx| f(idx));
    }

    /// 带节点剪枝的视口查询：`node_ok(bbox)` 为 false 的整棵子树跳过
    /// （例如节点包围盒在屏幕上已小于 LOD 阈值，其内所有项也必然更小）。
    pub fn for_each_in_where(
        &self,
        query: [f64; 4],
        node_ok: impl FnMut([f64; 4]) -> bool,
        mut f: impl FnMut(usize),
    ) {
        self.for_each_in_where_until(query, node_ok, &mut |idx| {
            f(idx);
            true
        });
    }

    /// 带节点剪枝 + 回调提前终止的遍历。
    pub fn for_each_in_where_until(
        &self,
        query: [f64; 4],
        mut node_ok: impl FnMut([f64; 4]) -> bool,
        mut f: impl FnMut(usize) -> bool,
    ) {
        let Some(root) = self.root else {
            return;
        };
        // 树由叶子两两合并自底向上建，深度 <= log2(n)；定长栈免掉每次查询的
        // 堆分配，极端深度才退到溢出栈（顺序仍是严格的 LIFO，与旧实现一致）。
        let mut stack = [0u32; 64];
        let mut sp = 1usize;
        stack[0] = root;
        let mut spill: Vec<u32> = Vec::new();
        loop {
            let idx = if let Some(v) = spill.pop() {
                v
            } else if sp > 0 {
                sp -= 1;
                stack[sp]
            } else {
                break;
            };
            let node = &self.nodes[idx as usize];
            let b = node.bbox();
            if b[2] < query[0] || b[0] > query[2] || b[3] < query[1] || b[1] > query[3] {
                continue;
            }
            if !node_ok(b) {
                continue;
            }
            match node {
                BvhNode::Leaf { start, count, .. } => {
                    let s = *start as usize;
                    for &id in &self.order[s..s + *count as usize] {
                        if !f(id as usize) {
                            return;
                        }
                    }
                }
                BvhNode::Inner { left, right, .. } => {
                    // 先压右再压左：弹栈时左子树先遍历（与旧 `push(right); push(left)` 同序）。
                    for v in [*right, *left] {
                        if sp < stack.len() {
                            stack[sp] = v;
                            sp += 1;
                        } else {
                            spill.push(v);
                        }
                    }
                }
            }
        }
    }
}

/// 文字标签去重：文本内容相同、位置在 0.8×字高内（且字号同量级）的标签
/// 视为同一条标注的重复实例，只保留一份（字号更大的优先）。
/// 在展平过程中直接去重，避免先把百万级重复文字全部保存在内存里。
struct TextDeduper {
    /// 槽表：0 = 空，否则 = `buckets` 下标 + 1。
    slots: Vec<u32>,
    buckets: Vec<DedupBucket>,
    /// 同桶下一个文字下标 + 1（0 = 链尾），与 `out.texts` 等长。
    next: Vec<u32>,
    /// 占用位图（Bloom 预筛，只增不删）：每条文字要查 9 个邻居格，其中绝大多数
    /// 从未插入过；先用 128KB 位图做两次探测，位为 0 即确定不存在，省掉对
    /// 槽表的随机访问（那才是主要开销）。位为 1 仍走完整查找，不改变结果。
    bloom: Vec<u64>,
}

struct DedupBucket {
    key: (u64, i64, i64),
    head: u32,
    tail: u32,
}

impl Default for TextDeduper {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            buckets: Vec::new(),
            next: Vec::new(),
            bloom: Vec::new(),
        }
    }
}

impl TextDeduper {
    const CELL: f64 = 128.0;

    fn slot_hash(key: &(u64, i64, i64)) -> u64 {
        let mut h = key.0;
        h ^= (key.1 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h = h.rotate_left(29);
        h ^= (key.2 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^ (h >> 33)
    }

    const BLOOM_BITS: usize = 1 << 20;

    fn bloom_bits(key: &(u64, i64, i64)) -> (usize, usize) {
        let h = Self::slot_hash(key);
        let a = (h as usize) & (Self::BLOOM_BITS - 1);
        let b = ((h >> 32) as usize ^ (h as usize >> 11)) & (Self::BLOOM_BITS - 1);
        (a, b)
    }

    fn bloom_insert(&mut self, key: &(u64, i64, i64)) {
        if self.bloom.is_empty() {
            self.bloom = vec![0u64; Self::BLOOM_BITS / 64];
        }
        let (a, b) = Self::bloom_bits(key);
        self.bloom[a / 64] |= 1u64 << (a % 64);
        self.bloom[b / 64] |= 1u64 << (b % 64);
    }

    #[inline]
    fn bloom_may_contain(&self, key: &(u64, i64, i64)) -> bool {
        if self.bloom.is_empty() {
            return false;
        }
        let (a, b) = Self::bloom_bits(key);
        (self.bloom[a / 64] >> (a % 64)) & 1 != 0 && (self.bloom[b / 64] >> (b % 64)) & 1 != 0
    }

    /// 按 key 查桶下标。
    fn find_bucket(&self, key: &(u64, i64, i64)) -> Option<usize> {
        if self.slots.is_empty() || !self.bloom_may_contain(key) {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut i = (Self::slot_hash(key) as usize) & mask;
        loop {
            let s = self.slots[i];
            if s == 0 {
                return None;
            }
            let bi = (s - 1) as usize;
            if self.buckets[bi].key == *key {
                return Some(bi);
            }
            i = (i + 1) & mask;
        }
    }

    fn grow_if_needed(&mut self) {
        // 负载因子 0.6，容量取 2 的幂便于掩码取模。
        if !self.slots.is_empty() && self.buckets.len() * 10 < self.slots.len() * 6 {
            return;
        }
        let cap = (self.buckets.len() + 1).next_power_of_two().max(16) * 2;
        let mask = cap - 1;
        let mut slots = vec![0u32; cap];
        for (bi, b) in self.buckets.iter().enumerate() {
            let mut i = (Self::slot_hash(&b.key) as usize) & mask;
            while slots[i] != 0 {
                i = (i + 1) & mask;
            }
            slots[i] = (bi + 1) as u32;
        }
        self.slots = slots;
    }

    fn bucket_mut(&mut self, key: (u64, i64, i64)) -> usize {
        if let Some(bi) = self.find_bucket(&key) {
            return bi;
        }
        self.grow_if_needed();
        let mask = self.slots.len() - 1;
        let mut i = (Self::slot_hash(&key) as usize) & mask;
        while self.slots[i] != 0 {
            i = (i + 1) & mask;
        }
        let bi = self.buckets.len();
        self.buckets.push(DedupBucket {
            key,
            head: 0,
            tail: 0,
        });
        self.slots[i] = (bi + 1) as u32;
        self.bloom_insert(&key);
        bi
    }

    fn push(&mut self, out: &mut Vec<FlatText>, ft: FlatText) {
        let h = ft.text.height.abs();
        if !h.is_finite() || h <= 0.0 {
            out.push(ft);
            self.next.push(0);
            return;
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        ft.text.text.hash(&mut hasher);
        let hash = hasher.finish();
        let gx = (ft.text.at[0] / Self::CELL).floor() as i64;
        let gy = (ft.text.at[1] / Self::CELL).floor() as i64;
        let tol = (0.8 * h).min(1000.0);
        let rc = (tol / Self::CELL).ceil().max(1.0) as i64;
        let mut dup_idx: Option<usize> = None;
        'search: for dx in -rc..=rc {
            for dy in -rc..=rc {
                let Some(bi) = self.find_bucket(&(hash, gx + dx, gy + dy)) else {
                    continue;
                };
                let mut cur = self.buckets[bi].head;
                while cur != 0 {
                    let ki = (cur - 1) as usize;
                    let kt = &out[ki].text;
                    if kt.text != ft.text.text {
                        cur = self.next[ki];
                        continue;
                    }
                    let kh = kt.height.abs();
                    if kh <= 0.0 || h < kh * 0.5 || kh < h * 0.5 {
                        cur = self.next[ki];
                        continue;
                    }
                    let ax = kt.at[0] - ft.text.at[0];
                    let ay = kt.at[1] - ft.text.at[1];
                    if ax * ax + ay * ay <= tol * tol {
                        dup_idx = Some(ki);
                        break 'search;
                    }
                    cur = self.next[ki];
                }
            }
        }
        if let Some(ki) = dup_idx {
            // 同一位置重复标注优先保留字号更大的（静态标注通常比属性文字大）
            if h > out[ki].text.height.abs() * 1.05 {
                out[ki] = ft;
            }
            return;
        }
        let idx = out.len();
        out.push(ft);
        self.next.push(0);
        let bi = self.bucket_mut((hash, gx, gy));
        let b = &mut self.buckets[bi];
        if b.head == 0 {
            b.head = (idx + 1) as u32;
        } else {
            let t = (b.tail - 1) as usize;
            self.next[t] = (idx + 1) as u32;
        }
        self.buckets[bi].tail = (idx + 1) as u32;
    }

    /// 裁剪删除若干文字后重建去重索引，避免残留旧下标越界。
    fn rebuild(&mut self, out: &[FlatText]) {
        self.slots.clear();
        self.buckets.clear();
        self.bloom.clear();
        self.next.clear();
        for (idx, ft) in out.iter().enumerate() {
            let h = ft.text.height.abs();
            if !h.is_finite() || h <= 0.0 {
                self.next.push(0);
                continue;
            }
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            ft.text.text.hash(&mut hasher);
            let hash = hasher.finish();
            let gx = (ft.text.at[0] / Self::CELL).floor() as i64;
            let gy = (ft.text.at[1] / Self::CELL).floor() as i64;
            self.next.push(0);
            let bi = self.bucket_mut((hash, gx, gy));
            let b = &mut self.buckets[bi];
            if b.head == 0 {
                b.head = (idx + 1) as u32;
            } else {
                let t = (b.tail - 1) as usize;
                self.next[t] = (idx + 1) as u32;
            }
            self.buckets[bi].tail = (idx + 1) as u32;
        }
    }
}

/// 估算文字的保守世界包围盒（含旋转/对齐/多行），供空间索引与视口剔除。
fn text_bbox(t: &Text) -> [f64; 4] {
    let h = t.height.abs();
    if !h.is_finite() || h <= 0.0 {
        return [t.at[0], t.at[1], t.at[0], t.at[1]];
    }
    let mut max_chars = 0usize;
    let mut lines = 0usize;
    for line in t.text.lines() {
        lines += 1;
        max_chars = max_chars.max(line.chars().count());
    }
    let lines = lines.max(1) as f64;
    // 中文/全角字宽接近字高，按 1.0*h 保守估宽；行高按 1.3*h。
    let w = (max_chars.max(1) as f64) * h;
    let hh = lines * h * 1.3 + h * 0.3;
    let (x0, x1) = match t.halign {
        1 => (-w * 0.5, w * 0.5),
        2 => (-w, 0.0),
        _ => (0.0, w),
    };
    let y0 = -hh;
    let y1 = hh;
    let (sa, ca) = t.rotation.sin_cos();
    let mut bbox = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for (lx, ly) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
        let x = t.at[0] + lx * ca - ly * sa;
        let y = t.at[1] + lx * sa + ly * ca;
        bbox[0] = bbox[0].min(x);
        bbox[1] = bbox[1].min(y);
        bbox[2] = bbox[2].max(x);
        bbox[3] = bbox[3].max(y);
    }
    bbox
}

fn flatten_entity(
    scene: &Scene,
    e: &Entity,
    xf: Xform,
    depth: usize,
    guard: &mut Vec<u64>,
    dedup: &mut TextDeduper,
    scratch: &mut Scratch,
    out: &mut FlatScene,
    ctx: LayerCtx,
) {
    if depth > 16 {
        out.truncated += 1;
        return;
    }
    let ec = resolve_ctx(ctx, e);
    match &e.kind {
        EntityKind::Text(t) => {
            let at = xf.apply(t.at);
            let mut t2 = t.clone();
            t2.at = at;
            t2.layer = ec.layer;
            t2.height = t.height * xf.scale_mag();
            t2.rotation = t.rotation + xf.rotation();
            if out.texts.len() >= MAX_FLAT_TEXTS {
                out.limited = true;
                return;
            }
            let bbox = text_bbox(&t2);
            dedup.push(
                &mut out.texts,
                FlatText {
                    handle: e.handle,
                    layer: ec.layer,
                    color: ec.color,
                    text: t2,
                    bbox,
                },
            );
        }
        EntityKind::MText {
            text,
            at,
            h,
            rot,
            attach,
        } => {
            let at = xf.apply(*at);
            let (halign, valign) = kurisucad_scene::mtext_align(*attach);
            let t2 = Text {
                handle: e.handle,
                layer: ec.layer,
                text: text.clone(),
                at,
                height: h * xf.scale_mag(),
                rotation: rot + xf.rotation(),
                halign,
                valign,
                style: String::new(),
            };
            if out.texts.len() >= MAX_FLAT_TEXTS {
                out.limited = true;
                return;
            }
            let bbox = text_bbox(&t2);
            dedup.push(
                &mut out.texts,
                FlatText {
                    handle: e.handle,
                    layer: ec.layer,
                    color: ec.color,
                    text: t2,
                    bbox,
                },
            );
        }
        EntityKind::Insert {
            block,
            at,
            scale,
            rot,
            attribs,
            clip,
        } => {
            let handle = match u64::from_str_radix(block.trim(), 16) {
                Ok(h) => h,
                Err(_) => {
                    out.bad_inserts += 1;
                    return;
                }
            };
            if layer_hidden(scene, ec.layer) {
                return;
            }
            if guard.contains(&handle) || !scene.blocks.contains_key(&handle) {
                return;
            }
            let child_xf = xf.compose(&Xform::from_insert(*at, *scale, *rot));
            let (p0, t0, f0, pt0) = (
                out.polylines.len(),
                out.texts.len(),
                out.fills.len(),
                out.points.len(),
            );
            guard.push(handle);
            if let Some(children) = scene.blocks.get(&handle) {
                for c in children {
                    flatten_entity(
                        scene,
                        c,
                        child_xf,
                        depth + 1,
                        guard,
                        dedup,
                        scratch,
                        out,
                        ec,
                    );
                }
            }
            for a in attribs {
                // ATTRIB/ATTDEF 的坐标与字高在侧车里已按所属 INSERT 的
                // 缩放/旋转/平移算好（存在于父块坐标系），这里只叠加
                // 祖先块变换；再套一次 child_xf 会把属性文字放大 30 倍
                // 并错位（浩辰铺装图的 P1/P2/P3/P4 标注爆炸根因）。
                flatten_entity(scene, a, xf, depth + 1, guard, dedup, scratch, out, ec);
            }
            guard.pop();
            if clip.len() >= 3 {
                // XCLIP：裁剪刚展开的块几何/文字（世界坐标）
                let tail_p = clip_polylines_clip(out.polylines.split_off(p0), clip);
                out.polylines.extend(tail_p);
                let tail_t = clip_texts_clip(out.texts.split_off(t0), clip);
                out.texts.extend(tail_t);
                dedup.rebuild(&out.texts);
                let tail_f = clip_fills_clip(out.fills.split_off(f0), clip);
                out.fills.extend(tail_f);
                let tail_pt = clip_points_clip(out.points.split_off(pt0), clip);
                out.points.extend(tail_pt);
            }
        }
        EntityKind::Viewport {
            center,
            width,
            height,
            view_ctr,
            view_size,
            twist,
        } => {
            if *width <= 0.0 || *height <= 0.0 {
                return;
            }
            let c = xf.apply(*center);
            let scale = xf.scale_mag().max(1e-9);
            let w = width * scale;
            let h = height * scale;
            let bbox = [
                c[0] - w / 2.0,
                c[1] - h / 2.0,
                c[0] + w / 2.0,
                c[1] + h / 2.0,
            ];
            let _ = twist;
            out.viewports.push(FlatViewport {
                layer: ec.layer,
                color: ec.color,
                bbox,
                view_ctr: *view_ctr,
                view_size: *view_size,
            });
        }
        _ => emit_geometry(e, xf, ec, scratch, out),
    }
}

const MAX_HATCH_DEFLINE_SEGS: usize = 50_000;
const MAX_HATCH_DEFLINE_LINES: usize = 50_000;
/// 单条定义线扫描线数 × 边界顶点数上限：病态密集图案（如小比例填充
/// 覆盖巨大范围）直接跳过，避免加载/导出卡死。
const MAX_HATCH_DEFLINE_WORK: f64 = 50_000_000.0;

/// 图案填充线段生成：优先用真实图案定义线（已应用角度/比例），
/// 无定义线时退回按图案名/角度/比例的等距斜线近似。
fn hatch_pattern_segments(
    loops: &[Vec<[f64; 2]>],
    deflines: &[HatchDefLine],
    pattern: &str,
    angle: f64,
    scale: f64,
) -> Vec<([f64; 2], [f64; 2])> {
    let valid_loops: Vec<&Vec<[f64; 2]>> = loops.iter().filter(|l| l.len() >= 3).collect();
    if valid_loops.is_empty() {
        return Vec::new();
    }
    if !deflines.is_empty() {
        let mut out = Vec::new();
        for dl in deflines {
            if out.len() >= MAX_HATCH_DEFLINE_SEGS {
                break;
            }
            hatch_defline_segments(&valid_loops, dl, &mut out);
        }
        return out;
    }
    let ang = if angle.abs() < 1e-9 {
        if pattern.to_ascii_uppercase().starts_with("AN") {
            std::f64::consts::FRAC_PI_4
        } else {
            0.0
        }
    } else {
        angle
    };
    let spacing = (3.175 * scale.abs().max(0.05)).max(0.05);
    hatch_segments(loops, ang, spacing)
}

/// 单条图案定义线的平行线族 + 划线序列，偶奇规则裁剪到边界环内。
fn hatch_defline_segments(
    loops: &[&Vec<[f64; 2]>],
    dl: &HatchDefLine,
    out: &mut Vec<([f64; 2], [f64; 2])>,
) {
    let (sa, ca) = dl.angle.sin_cos();
    let to_uv = |p: [f64; 2]| -> [f64; 2] { [p[0] * ca + p[1] * sa, -p[0] * sa + p[1] * ca] };
    let from_uv = |u: f64, v: f64| -> [f64; 2] { [u * ca - v * sa, u * sa + v * ca] };
    // 垂直间距 = offset · 法线；offset 平行分量只影响各线相位。
    let perp = dl.offset[0] * (-sa) + dl.offset[1] * ca;
    if perp.abs() < 1e-12 {
        return;
    }
    let mut uv_loops: Vec<Vec<[f64; 2]>> = Vec::with_capacity(loops.len());
    let mut vmin = f64::INFINITY;
    let mut vmax = f64::NEG_INFINITY;
    for l in loops {
        let uv: Vec<[f64; 2]> = l.iter().map(|p| to_uv(*p)).collect();
        for p in &uv {
            vmin = vmin.min(p[1]);
            vmax = vmax.max(p[1]);
        }
        uv_loops.push(uv);
    }
    if !vmin.is_finite() || !vmax.is_finite() {
        return;
    }
    let p0v = dl.pt0[0] * (-sa) + dl.pt0[1] * ca;
    let (k0f, k1f) = if perp > 0.0 {
        ((vmin - p0v) / perp, (vmax - p0v) / perp)
    } else {
        ((vmax - p0v) / perp, (vmin - p0v) / perp)
    };
    let k0f = k0f.ceil();
    let k1f = k1f.floor();
    if !k0f.is_finite() || !k1f.is_finite() || k0f > k1f || k0f.abs() > 1e15 || k1f.abs() > 1e15 {
        return;
    }
    let mut k0 = k0f as i64;
    let k1 = k1f as i64;
    let edge_total: usize = loops.iter().map(|l| l.len()).sum();
    let line_count = (k1f - k0f + 1.0).max(0.0);
    // 病态密集图案：扫描线过密或与边界求交工作量过大时跳过整条定义线
    if line_count * edge_total.max(1) as f64 > MAX_HATCH_DEFLINE_WORK {
        return;
    }
    if k1.saturating_sub(k0) > MAX_HATCH_DEFLINE_LINES as i64 {
        k0 = k1.saturating_sub(MAX_HATCH_DEFLINE_LINES as i64);
    }
    while k0 <= k1 {
        if out.len() >= MAX_HATCH_DEFLINE_SEGS {
            return;
        }
        let ox = dl.pt0[0] + (k0 as f64) * dl.offset[0];
        let oy = dl.pt0[1] + (k0 as f64) * dl.offset[1];
        let v = -ox * sa + oy * ca;
        let u0 = ox * ca + oy * sa;
        let mut xs: Vec<f64> = Vec::new();
        for l in &uv_loops {
            let n = l.len();
            for i in 0..n {
                let a = l[i];
                let b = l[(i + 1) % n];
                if (a[1] <= v && b[1] > v) || (b[1] <= v && a[1] > v) {
                    let t = (v - a[1]) / (b[1] - a[1]);
                    xs.push(a[0] + t * (b[0] - a[0]));
                }
            }
        }
        k0 += 1;
        if xs.len() < 2 {
            continue;
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        for pair in xs.chunks_exact(2) {
            let (ia, ib) = (pair[0], pair[1]);
            if ib - ia <= 1e-9 {
                continue;
            }
            if dl.dashes.is_empty() {
                out.push((from_uv(ia, v), from_uv(ib, v)));
                if out.len() >= MAX_HATCH_DEFLINE_SEGS {
                    return;
                }
            } else {
                hatch_dash_segments(&dl.dashes, ia, ib, u0, v, &from_uv, out);
                if out.len() >= MAX_HATCH_DEFLINE_SEGS {
                    return;
                }
            }
        }
    }
}

/// 把划线序列（正=实段、负=空段、0=点）按边界区间 [a,b] 裁剪输出。
fn hatch_dash_segments(
    dashes: &[f64],
    a: f64,
    b: f64,
    u0: f64,
    v: f64,
    from_uv: &dyn Fn(f64, f64) -> [f64; 2],
    out: &mut Vec<([f64; 2], [f64; 2])>,
) {
    let period: f64 = dashes.iter().map(|d| d.abs()).sum();
    if period <= 1e-12 || b <= a {
        return;
    }
    let dot_len = (period * 0.02).max(1e-9);
    let c0f = ((a - u0) / period).floor();
    let c1f = ((b - u0) / period).ceil();
    if !c0f.is_finite() || !c1f.is_finite() || c0f.abs() > 1e15 || c1f.abs() > 1e15 {
        return;
    }
    let c0 = c0f as i64;
    let mut c1 = c1f as i64;
    if c1.saturating_sub(c0) > MAX_HATCH_DEFLINE_LINES as i64 {
        c1 = c0.saturating_add(MAX_HATCH_DEFLINE_LINES as i64);
    }
    for c in c0..=c1 {
        if out.len() >= MAX_HATCH_DEFLINE_SEGS {
            return;
        }
        let mut pos = u0 + (c as f64) * period;
        for &d in dashes {
            if out.len() >= MAX_HATCH_DEFLINE_SEGS {
                return;
            }
            if d > 0.0 {
                let s = pos.max(a);
                let e = (pos + d).min(b);
                if e > s + 1e-12 {
                    out.push((from_uv(s, v), from_uv(e, v)));
                }
                pos += d;
            } else if d == 0.0 {
                let s = pos.max(a);
                let e = (pos + dot_len).min(b);
                if e > s {
                    out.push((from_uv(s, v), from_uv(e, v)));
                }
            } else {
                pos += -d;
            }
        }
    }
}

/// 在一组闭合边界环内生成等距平行斜线（偶奇规则，支持凹多边形与孔洞）。
/// 返回世界坐标线段列表；线段总数上限 50000，防止超大填充卡死。
fn hatch_segments(loops: &[Vec<[f64; 2]>], angle: f64, spacing: f64) -> Vec<([f64; 2], [f64; 2])> {
    const MAX_SEGS: usize = 50_000;
    let (sa, ca) = angle.sin_cos();
    // 旋转到扫描坐标系：u 沿斜线方向，v 垂直方向
    let to_uv = |p: [f64; 2]| -> [f64; 2] { [p[0] * ca + p[1] * sa, -p[0] * sa + p[1] * ca] };
    let from_uv = |u: f64, v: f64| -> [f64; 2] { [u * ca - v * sa, u * sa + v * ca] };
    let mut vmin = f64::INFINITY;
    let mut vmax = f64::NEG_INFINITY;
    let mut uv_loops: Vec<Vec<[f64; 2]>> = Vec::with_capacity(loops.len());
    for l in loops {
        let uv: Vec<[f64; 2]> = l.iter().map(|p| to_uv(*p)).collect();
        for p in &uv {
            vmin = vmin.min(p[1]);
            vmax = vmax.max(p[1]);
        }
        uv_loops.push(uv);
    }
    if !vmin.is_finite() || !vmax.is_finite() || spacing <= 0.0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut v = vmin + spacing * 0.5;
    while v < vmax {
        let mut xs: Vec<f64> = Vec::new();
        for l in &uv_loops {
            for i in 0..l.len() {
                let a = l[i];
                let b = l[(i + 1) % l.len()];
                // 半开区间判定避免顶点重复计数
                if (a[1] <= v && b[1] > v) || (b[1] <= v && a[1] > v) {
                    let t = (v - a[1]) / (b[1] - a[1]);
                    xs.push(a[0] + t * (b[0] - a[0]));
                }
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        for pair in xs.chunks_exact(2) {
            if pair[1] - pair[0] <= 1e-9 {
                continue;
            }
            out.push((from_uv(pair[0], v), from_uv(pair[1], v)));
            if out.len() >= MAX_SEGS {
                return out;
            }
        }
        v += spacing;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurisucad_core::{EntityKind, Scene};
    use std::collections::BTreeMap;

    #[test]
    fn hatch_pattern_generates_lines_inside_boundary() {
        let mut scene = Scene::default();
        scene.entities.push(Entity {
            handle: 1,
            layer: 0,
            color: None,
            linetype: None,
            lineweight: None,
            kind: EntityKind::Hatch {
                solid: false,
                pattern: "ANSI31".into(),
                angle: 0.0,
                scale: 1.0,
                deflines: vec![],
                loops: vec![vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]]],
            },
        });
        let flat = flatten(&scene);
        assert!(!flat.polylines.is_empty(), "图案填充应生成斜线");
        for pl in &flat.polylines {
            for p in &pl.pts {
                assert!(p[0] >= -1e-6 && p[0] <= 20.0 + 1e-6, "x={}", p[0]);
                assert!(p[1] >= -1e-6 && p[1] <= 20.0 + 1e-6, "y={}", p[1]);
            }
        }
    }

    #[test]
    fn hatch_deflines_generate_dashed_pattern_inside_boundary() {
        let hd = HatchDefLine {
            angle: 0.0,
            pt0: [0.0, 5.0],
            offset: [0.0, 10.0],
            dashes: vec![20.0, -10.0],
        };
        let loops = vec![vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]]];
        let segs = hatch_pattern_segments(&loops, &[hd], "ANSI31", 0.0, 1.0);
        // y=5..95 共 10 条水平线，每条 [0,20][30,50][60,80][90,100]
        assert_eq!(segs.len(), 40, "deflines 划线数量不符");
        for (a, b) in &segs {
            assert!((a[1] - b[1]).abs() < 1e-9, "应为水平划线: {a:?}->{b:?}");
            assert!(a[1] >= 5.0 - 1e-9 && a[1] <= 95.0 + 1e-9);
            assert!(a[0] >= -1e-9 && b[0] <= 100.0 + 1e-9);
            assert!(b[0] - a[0] <= 20.0 + 1e-9);
        }
    }

    #[test]
    fn hatch_deflines_follow_insert_transform() {
        let mut scene = Scene::default();
        let mut blocks = BTreeMap::new();
        blocks.insert(
            0x20u64,
            vec![Entity {
                handle: 1,
                layer: 0,
                color: None,
                linetype: None,
                lineweight: None,
                kind: EntityKind::Hatch {
                    solid: false,
                    pattern: "USER".into(),
                    angle: 0.0,
                    scale: 1.0,
                    deflines: vec![HatchDefLine {
                        angle: 0.0,
                        pt0: [0.0, 5.0],
                        offset: [0.0, 10.0],
                        dashes: vec![],
                    }],
                    loops: vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]],
                },
            }],
        );
        scene.blocks = blocks;
        scene.entities.push(Entity {
            handle: 2,
            layer: 0,
            color: None,
            linetype: None,
            lineweight: None,
            kind: EntityKind::Insert {
                block: "20".into(),
                at: [100.0, 200.0],
                scale: [2.0, 2.0],
                rot: 0.0,
                attribs: vec![],
                clip: vec![],
            },
        });
        let flat = flatten(&scene);
        assert!(!flat.polylines.is_empty(), "块内图案填充应展开为划线");
        for pl in &flat.polylines {
            // 局部 y=5 → 世界 y=210；块比例 2 同时放大偏移/范围
            assert!(
                pl.pts[0][1] >= 210.0 - 1e-6,
                "y 未按块变换缩放: {:?}",
                pl.pts
            );
            assert!(pl.pts[0][1] <= 230.0 + 1e-6);
            assert!(pl.pts[0][0] >= 100.0 - 1e-6 && pl.pts[1][0] <= 120.0 + 1e-6);
        }
    }

    #[test]
    fn insert_attribs_are_not_scaled_twice() {
        let mut scene = Scene::default();
        let mut blocks = BTreeMap::new();
        blocks.insert(
            0x10u64,
            vec![Entity {
                handle: 1,
                layer: 0,
                color: None,
                linetype: None,
                lineweight: None,
                kind: EntityKind::Text(Text {
                    handle: 1,
                    layer: 0,
                    text: "INNER".into(),
                    at: [1.0, 2.0],
                    height: 2.0,
                    rotation: 0.0,
                    halign: 0,
                    valign: 0,
                    style: String::new(),
                }),
            }],
        );
        scene.blocks = blocks;
        let attrib = Entity {
            handle: 3,
            layer: 0,
            color: None,
            linetype: None,
            lineweight: None,
            kind: EntityKind::Text(Text {
                handle: 3,
                layer: 0,
                text: "P2".into(),
                at: [100.0, 50.0],
                height: 75.0,
                rotation: 0.0,
                halign: 0,
                valign: 0,
                style: String::new(),
            }),
        };
        scene.entities.push(Entity {
            handle: 2,
            layer: 0,
            color: None,
            linetype: None,
            lineweight: None,
            kind: EntityKind::Insert {
                block: "10".into(),
                at: [1000.0, 2000.0],
                scale: [30.0, 30.0],
                rot: 0.0,
                attribs: vec![attrib],
                clip: vec![],
            },
        });
        let flat = flatten(&scene);
        let inner = flat.texts.iter().find(|t| t.text.text == "INNER").unwrap();
        assert!(
            (inner.text.height - 60.0).abs() < 1e-9,
            "块内文字应随插入缩放"
        );
        let attr = flat.texts.iter().find(|t| t.text.text == "P2").unwrap();
        assert!(
            (attr.text.height - 75.0).abs() < 1e-9,
            "属性高度不能再乘一次插入缩放"
        );
        assert_eq!(
            attr.text.at,
            [100.0, 50.0],
            "属性坐标已在父坐标系，不能再套 child_xf"
        );
    }

    #[test]
    fn dedupes_near_duplicate_text_labels() {
        let mut scene = Scene::default();
        let mk = |h: u64, text: &str, at: [f64; 2], height: f64| Entity {
            handle: h,
            layer: 0,
            color: None,
            linetype: None,
            lineweight: None,
            kind: EntityKind::Text(Text {
                handle: h,
                layer: 0,
                text: text.into(),
                at,
                height,
                rotation: 0.0,
                halign: 0,
                valign: 0,
                style: String::new(),
            }),
        };
        // 近邻重复（模拟静态文字与属性文字同时存在），保留字号更大的
        scene.entities.push(mk(1, "P2", [0.0, 0.0], 75.0));
        scene.entities.push(mk(2, "P2", [40.0, 25.0], 100.0));
        // 同样位置的完全重复（模拟重复插入的块）
        scene.entities.push(mk(3, "P2", [0.0, 0.0], 100.0));
        // 远处同名标注是另一个铺装格，必须保留
        scene.entities.push(mk(4, "P2", [900.0, 0.0], 100.0));
        let flat = flatten(&scene);
        let p2s: Vec<_> = flat.texts.iter().filter(|t| t.text.text == "P2").collect();
        assert_eq!(p2s.len(), 2, "只保留一份近邻重复和一个远处同名标签");
        let near = p2s.iter().find(|t| t.text.at[0].abs() < 100.0).unwrap();
        assert!(
            (near.text.height - 100.0).abs() < 1e-9,
            "重复时保留字号更大的标签"
        );
    }

    /// 稳定基数排序必须与稳定比较排序给出同一排列（相等键保持原下标次序）。
    #[test]
    fn radix_sort_matches_stable_sort() {
        // 构造：大量相等键 + 窄值域 + 真随机分布三种数据，去重后比对。
        let make = |seed: u32, n: usize, mask: u32| -> Vec<u32> {
            let mut v = Vec::with_capacity(n);
            let mut x = seed.wrapping_mul(2654435761).wrapping_add(12345);
            for _ in 0..n {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                v.push((x >> 8) & mask);
            }
            v
        };
        for (seed, n, mask) in [
            (1u32, 5000usize, 0xFFFFu32),
            (7, 5000, 7),
            (9, 5000, 0xFFFF_FFFF),
            (11, 1, 3),
        ] {
            let keys = make(seed, n, mask);
            let mut order: Vec<u32> = (0..n as u32).collect();
            // 先打乱初始下标，避免「初始有序」掩盖稳定性问题。
            let mut perm: Vec<u32> = order.clone();
            let mut x = seed ^ 0x9E37_79B9;
            for i in (1..n).rev() {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                perm.swap(i, (x as usize) % (i + 1));
            }
            order = perm;
            let mut expect_pairs: Vec<(u32, u32)> =
                order.iter().copied().zip(keys.iter().copied()).collect();
            expect_pairs.sort_by_key(|p| p.1); // 稳定排序
            let expect_order: Vec<u32> = expect_pairs.iter().map(|p| p.0).collect();

            let mut got_order = order.clone();
            let mut got_keys = keys.clone();
            stable_radix_sort_pair(&mut got_order, &mut got_keys);
            assert_eq!(got_order, expect_order, "seed={seed} n={n}");
            assert!(got_keys.windows(2).all(|w| w[0] <= w[1]));
        }
    }

    #[test]
    fn lazy_geometry_caches_visible_block_instances() {
        let mut scene = Scene::default();
        let mut blocks = BTreeMap::new();
        blocks.insert(
            0x10u64,
            vec![
                Entity {
                    handle: 1,
                    layer: 0,
                    color: None,
                    linetype: None,
                    lineweight: None,
                    kind: EntityKind::Line {
                        p1: [0.0, 0.0],
                        p2: [10.0, 0.0],
                    },
                },
                Entity {
                    handle: 2,
                    layer: 0,
                    color: None,
                    linetype: None,
                    lineweight: None,
                    kind: EntityKind::Text(Text {
                        handle: 2,
                        layer: 0,
                        text: "IN".into(),
                        at: [5.0, 5.0],
                        height: 2.0,
                        rotation: 0.0,
                        halign: 0,
                        valign: 0,
                        style: String::new(),
                    }),
                },
            ],
        );
        scene.blocks = blocks;
        scene.entities.push(Entity {
            handle: 3,
            layer: 0,
            color: None,
            linetype: None,
            lineweight: None,
            kind: EntityKind::Insert {
                block: "10".into(),
                at: [100.0, 200.0],
                scale: [1.0, 1.0],
                rot: 0.0,
                attribs: vec![],
                clip: vec![],
            },
        });
        // 强制进入惰性几何模式
        let flat = flatten_with_threshold(&scene, 0);
        let lazy = flat.lazy.as_ref().expect("应启用块实例惰性几何");
        assert!(flat.polylines.is_empty(), "块内几何不再全量展平");
        assert_eq!(flat.texts.len(), 1, "块内文字仍展平供搜索/标注");
        let items = lazy.collect_visible(&scene, [80.0, 180.0, 130.0, 220.0], 1.0, 0.5, 16);
        assert_eq!(items.len(), 1);
        lazy.ensure_local(&scene, &items[0].key);
        let cache = lazy.local_cache.borrow();
        let entry = cache.get(&items[0].key.cache_key()).unwrap();
        assert_eq!(entry.polylines.len(), 1);
        // 本地几何按块定义只存一份，实例变换绘制时再应用
        assert_eq!(entry.polylines[0].pts[0], [0.0, 0.0]);
        assert_eq!(entry.polylines[0].pts[1], [10.0, 0.0]);
        let xf = xf_from_bits(&items[0].key.xf);
        assert_eq!(xf.apply(entry.polylines[0].pts[0]), [100.0, 200.0]);
        assert_eq!(xf.apply(entry.polylines[0].pts[1]), [110.0, 200.0]);
    }

    #[test]
    fn expands_insert_into_world_polylines() {
        let mut scene = Scene::default();
        let mut blocks = BTreeMap::new();
        blocks.insert(
            0x74u64,
            vec![Entity {
                handle: 1,
                layer: 0,
                color: None,
                linetype: None,
                lineweight: None,
                kind: EntityKind::Line {
                    p1: [0.0, 0.0],
                    p2: [10.0, 0.0],
                },
            }],
        );
        scene.blocks = blocks;
        scene.entities.push(Entity {
            handle: 2,
            layer: 0,
            color: None,
            linetype: None,
            lineweight: None,
            kind: EntityKind::Insert {
                block: "74".into(),
                at: [100.0, 200.0],
                scale: [1.0, 1.0],
                rot: 0.0,
                attribs: vec![],
                clip: vec![],
            },
        });
        let flat = flatten(&scene);
        assert_eq!(flat.polylines.len(), 1);
        assert_eq!(flat.polylines[0].pts[0], [100.0, 200.0]);
        assert_eq!(flat.polylines[0].pts[1], [110.0, 200.0]);
    }

    #[test]
    fn flattens_paper_space_layout_separately_from_model() {
        let mut scene = Scene::default();
        scene.entities.push(Entity {
            handle: 1,
            layer: 0,
            color: None,
            linetype: None,
            lineweight: None,
            kind: EntityKind::Line {
                p1: [0.0, 0.0],
                p2: [10.0, 0.0],
            },
        });
        scene.layouts.push(kurisucad_core::Layout {
            name: "Layout1".into(),
            tab_order: 1,
            entities: vec![Entity {
                handle: 2,
                layer: 0,
                color: None,
                linetype: None,
                lineweight: None,
                kind: EntityKind::Polyline {
                    closed: true,
                    pts: vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0]],
                    bulges: vec![],
                },
            }],
        });
        let model = flatten(&scene);
        assert_eq!(model.polylines.len(), 1);
        assert_eq!(model.polylines[0].pts[1], [10.0, 0.0]);
        let layout = flatten_layout(&scene, 0);
        assert_eq!(layout.polylines.len(), 1);
        assert_eq!(layout.polylines[0].pts.len(), 4);
        assert_eq!(layout.polylines[0].pts[1], [20.0, 0.0]);
    }
}

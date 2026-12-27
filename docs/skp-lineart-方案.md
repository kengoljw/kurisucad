# P0-2 · SketchUp 二维线稿提取可行性方案与接口拆分

> 日期：2026-12-26 · 状态：调研完成，待按本方案实现 `kurisucad-skp` crate
> 结论：**可行**。直接用 `SkpModel` 遍历实例树 + 变换 + 投影，把边/圆弧/文字映射为 `kurisucad_core` 实体即可，无需引入 OpenSKP 的三角化 Scene（`build_scene`）。

## 1. 结论摘要

- OpenSKP 公开的 `SkpModel` 已经包含二维线稿所需的一切：边（含面边界边）、圆弧、文字、图层、实例变换，坐标是英寸/Z-up。
- 关键发现（实测）：`Definition.edges` 是 SketchUp 的**完整线框**（用户画的所有边，含面边界边），不是三角化对角线；4 个真实样本的边数（125 ~ 12644）对 kurisucad-core 现有惰性绘制能力完全无压力。
- 走 `SkpModel` 直遍历，**不要**走 `build_scene()`（它把面三角化成 GLB mesh，线稿需要从三角形里再提轮廓，会丢失 SketchUp 的边语义）。
- 唯一要自己实现的：13 值变换矩阵的乘法/点变换（openskp 的 `transform_point` 是 `pub(crate)` 不公开，约 30 行重写）。

## 2. API 调研结果

### 2.1 入口

```rust
let model = openskp::SkpFile::open(path)?.parse(&openskp::ParseOptions::default())?;
// SkpModel { definitions, layers, root(), layers_by_id(), version, units, unread_root_entities, .. }
```

### 2.2 关键数据结构（均已核实字段）

| openskp 类型 | 字段（与本任务相关） | 映射到 kurisucad_core |
| --- | --- | --- |
| `SkpModel` | `definitions: BTreeMap<EntityId, Definition>`、`layers: Vec<Layer>`、`root()`、`version`、`units`、`unread_root_entities` | Scene 顶层 / meta |
| `Definition` | `vertices: BTreeMap<EntityId, Vertex>`、`edges: BTreeMap<EntityId, Edge>`、`faces: BTreeMap<EntityId, Face>`、`instances: Vec<Instance>`、`arcs: BTreeMap<EntityId, ArcCurve>`、`texts: Vec<TextEntity>`、`dimensions`、`construction_lines/points`、`is_group/is_image` | 遍历单位 |
| `Vertex` | `x/y/z: f64`（英寸，Z-up） | 点坐标 |
| `Edge` | `v1_id/v2_id`、`soft/smooth/hidden`、`curve_id`、`layer: String`、`layer_id` | `line`（或并入 `polyline`） |
| `Face` | `loops[0]`=外环、`loops[1..]`=洞；`normal`、`hidden`、`layer/layer_id` | （边界边已含在 `edges`，通常无需单独处理面） |
| `CoEdge` | `edge_id` + `orientation: ±1` | 面边界方向（暂不用） |
| `Instance` | `ref_idx`（定义 id）、`matrix: Vec<f64>`（13 值）、`layer`、`hidden`、`name` | 变换链 |
| `ArcCurve` | `center/normal/x_axis/y_axis/start_angle/end_angle`、`radius()`、`is_full_circle()` | `arc` / `circle` |
| `Layer` | `name`、`color: [u8;3]`、`hidden`、`line_style`、`id` | Scene.layers |
| `TextEntity` | `text`、`layer`、`hidden`、锚点位置等 | `text` |

### 2.3 变换约定（必须重写，约 30 行）

13 值矩阵：`[0..8]` 行主序 3×3，`[9..11]` 平移，`[12]` 缩放项 `1/w`。

- 点变换：`s * (R·p + t)`，其中 `s = m[12]`（先 `fold_scale`：若 `m[12] != 1` 则把 0..11 全乘 `m[12]`，再把 12 置 1）。
- 矩阵乘法：`multiply_matrices(parent, instance)` 用于嵌套实例。
- 单位：模型坐标是**英寸、Z-up**；转毫米 `×25.4`。

## 3. 线稿提取算法

```
skp_to_scene(model, view=Top) -> kurisucad_scene::Scene
  1. 建 Scene.layers：遍历 model.layers → name/color/hidden/line_style
  2. 递归遍历实例树（从 model.root() 开始），携带当前累积矩阵 M：
     a. 对当前 Definition：
        - edges：对每条 edge 取 v1/v2 顶点，经 M 变换 → 世界坐标；
          按 (soft/smooth/hidden) 过滤（默认丢弃 hidden，soft/smooth 可切换）；
          edge.layer 或 layer_id → 图层名
        - arcs：curve_id 匹配，映射为 kurisucad_core 的 arc/circle（带平面法向）
        - texts：text + 锚点经 M 变换 → kurisucad_core text
     b. 对当前 Definition 的 instances：M' = M × instance.matrix，递归 step a
  3. 投影：默认俯视 = 丢弃 Z（x,y 平面）；可选 front(x,z)/side(y,z)/轴测
  4. 单位换算英寸→毫米；写 meta.units = "Millimeter"
```

**投影选择**（P0-4 落地）：先只做俯视（Top，丢 Z），作为 v1；轴测/前/侧视图作为后续增强。

## 4. kurisucad-skp crate 接口拆分建议

新 crate `crates/kurisucad-skp`，依赖 `openskp` + `kurisucad-core` + `kurisucad-scene`。模块：

```
crates/kurisucad-skp/
  Cargo.toml
  src/lib.rs            # pub use 重导出
  src/transform.rs      # 13 值矩阵：fold_scale / mul / transform_point（重写）
  src/unit.rs           # inch ↔ mm；投影枚举 Projection {Top, Front, Side, Iso}
  src/convert.rs        # SkpModel -> kurisucad_scene::Scene 主流程
  src/edge.rs           # Edge -> kurisucad_core line/polyline 决策（合并同曲线为 polyline）
  src/arc.rs            # ArcCurve -> kurisucad_core arc/circle
  src/layer.rs          # layers + 图层名解析（显式 layer → layer_id → 继承）
```

**公开接口（建议）**：

```rust
pub enum Projection { Top, Front, Side, Isometric }

pub struct SkpOptions {
    pub projection: Projection,   // 默认 Top
    pub drop_hidden: bool,        // 默认 true
    pub drop_soft: bool,          // 默认 false（先保留，可切换）
    pub merge_curve_edges: bool,  // 默认 true：同 curve_id 的边合并成 polyline
}

pub fn skp_to_scene(path: &Path, opts: &SkpOptions) -> Result<kurisucad_scene::Scene, SkpError>;
pub fn skp_model_to_scene(model: &SkpModel, opts: &SkpOptions) -> Result<kurisucad_scene::Scene, SkpError>;
```

`SkpError` 至少区分：`Open` / `Parse`（沿用 openskp 错误）+ `EmptySilent`（解析成功但 0 实体，对齐“不许静默空图”铁律）。

## 5. 边界情况与风险

| 项 | 状态 | 处理 |
| --- | --- | --- |
| soft/smooth 边标志 | 4 样本全部 soft=0，存疑（可能 VFF 未读或模型本身无软边） | 默认保留软边，UI 提供开关；后续用更多样本验证 |
| 旧版（SU3–2020 MFC） | openskp 已支持 legacy reader | 纳入真实样本回归；`unread_root_entities > 0` 时状态栏警告“可能丢几何” |
| 材质/纹理/面填充 | 线稿阶段不保留 | 明确声明“线稿预览，不含材质”；P1 网格层才承载 |
| 尺寸标注/构造线 | `Definition.dimensions` / `construction_lines` 有数据 | v1 先忽略，标注对象可作为文字近似 |
| 嵌套实例深链 | 递归矩阵乘法 | 设最大深度（如 32）防环/炸弹 |
| 超大模型 | 12k 边已验证无压力；大模型按 kurisucad-core 惰性 | 面数/边数超过阈值时先提示再按需加载 |
| 图层继承 | edge.layer 常为空字符串 | 解析优先级：edge.layer 显式名 → edge.layer_id → instance.layer → 默认 "Layer0" |

## 6. 验收标准（P0-3 落地时验证）

1. 4 个已下载样本（Untitled/chair_and_table/modern_house/capilla_quiroz）转出 Scene 非空、实体数>0、包围盒与 skp-probe 一致（毫米换算后）。
2. 边→line/polyline 数量 == 未过滤的 `def.edges` 总数（含实例展开），实例变换正确（chair_and_table 的 13 个实例展开后无重叠错位）。
3. 图层映射：`Scene.layers` 数量与 `model.layers` 一致，各实体的图层归属正确。
4. `cargo test -p kurisucad-skp` 单测覆盖：变换矩阵（单位阵/平移/缩放/镜像）、inch→mm、投影枚举、空模型→EmptySilent。

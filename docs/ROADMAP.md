# KURISUcad 格式扩展开发路线图

> 版本：2026-12-26 · 状态：规划稿（未动工）
> 目标：在不破坏 DWG/DXF 现有稳定性的前提下，把常用 CAD 格式逐步纳入支持清单，并引入三维模型查看能力。

## 1. 设计原则

1. **DWG/DXF 是基准**：现有 go-cad 侧车 + Scene NDJSON 链路继续作为二维图纸的保真路径，任何新格式不得回归它。
2. **绿色单文件夹约束**：发布包仍只有少量 exe；新依赖要么是纯 Rust crate，要么是独立的可选 sidecar，不能要求用户安装 Python/FreeCAD 才能用核心功能。
3. **分层归一化**：所有格式先转成统一的中间表示，再进渲染层。二维图纸走 `Scene`（NDJSON），三维模型走新的 `MeshScene`（拟新增），两条管线互不污染。
4. **诚实降级**：格式支持分级标注（保真 / 近似 / 线稿预览 / 仅统计），UI 上明确告知当前显示精度，不静默空图（延续 `kurisucad-cli verify` 的“不许静默空图”铁律）。
5. **可选外部转换器**：重型 B-rep 内核（OCCT/ODA）不打进绿色包，做成“检测到用户机器上的 FreeCAD/ODAFileConverter 就用，否则提示安装”的可选适配器。

## 2. 格式矩阵

### 2.1 二维图纸类（现有管线可直接受益）

| 格式 | 后缀 | 社区方案 | 许可 | 集成成本 | 保真度 | 优先级 |
| --- | --- | --- | --- | --- | --- | --- |
| DWG | .dwg | go-cad（已集成） | Apache-2.0 | — | 保真 | ✅ 已支持 |
| DXF | .dxf/.dxfb | go-cad（已集成） | Apache-2.0 | — | 保真 | ✅ 已支持 |
| SketchUp | .skp | **OpenSKP**（Rust crate 1.11） | MIT | 低（纯 Rust，无外部依赖） | 线稿/投影近似 | P0 |
| Rhino | .3dm | rhino3dm（官方 Python/JS/.NET） | Rhino 许可 | 中（需 Python/JS 运行时） | 曲线/轮廓近似 | P1 |
| YJK 施工图 | .dwg/.dxf | 复用现有管线 | — | 0 | 保真（YJK 导出 DWG/DXF） | ✅ 间接已支持 |
| YJK 原生工程 | .yjk/.yst 等 | 无成熟开源解析 | — | 高（需逆向） | 未知 | 暂缓 |

### 2.2 三维网格类（轻量，适合纯 Rust 内嵌）

| 格式 | 后缀 | 社区方案 | 许可 | 集成成本 | 说明 |
| --- | --- | --- | --- | --- | --- |
| glTF/GLB | .gltf/.glb | `gltf` crate 1.4.1（1400 万下载）/ easy-gltf | MIT/Apache | 低 | 三维查看的事实标准 |
| OBJ | .obj | `tobj` 4.0.5（390 万） | MIT | 低 | 最通用交换格式 |
| STL | .stl | `stl_io` 0.11.1（640 万） | MIT | 低 | 3D 打印/扫描件 |
| PLY | .ply | `ply-rs` 0.1.3（200 万） | MIT | 低 | 点云/网格 |
| 3MF | .3mf | lib3mf / three-mf | BSD/MIT | 中 | 3D 打印新标准 |
| Collada | .dae | assimp / tinygltf 类 | MIT 系 | 中 | 旧游戏/设计交换 |
| URDF | .urdf | `urdf-rs` | MIT/Apache | 低 | 机器人模型 |
| USD | .usda/.usdc | usd-rs / pxr | Apache-2.0 | 高 | 工业级场景 |

### 2.3 B-rep / 参数化 CAD 内核类（重型，需内核）

| 格式 | 后缀 | 社区方案 | 许可 | 集成成本 | 说明 |
| --- | --- | --- | --- | --- | --- |
| STEP | .stp/.step | **OpenCascade (OCCT)**：`opencascade-rs`（bschwind，277★）/ CadQuery-OCP | LGPL-2.1 | 高（内核库体积大） | STEP 是三维 CAD 事实交换标准 |
| IGES | .igs/.iges | 同上（OCCT 也读 IGES） | LGPL-2.1 | 高 | 旧版交换标准 |
| IFC | .ifc | IfcOpenShell（3118★，LGPL）/ ifc_rs / cst-ifc-rs | LGPL-3.0 / MIT | 中 | BIM 建筑信息模型 |
| Parasolid | .x_t/.x_b | 仅 Siemens 私有 SDK | 专有 | 极高 | 不可开源集成 |
| ACIS SAT | .sat | Spatial 私有 | 专有 | 极高 | 同上 |
| CATIA/SolidWorks/NX/Creo | .CATPart/.sldprt/.prt/.prt 等 | 无开源解析 | 专有 | 极高 | 只能经 STEP/IGES 导出间接支持 |
| FBX | .fbx | Autodesk FBX SDK / assimp 部分 | 专有/混合 | 高 | 游戏/动画生态 |

### 2.4 可选外部转换器（不进绿色包）

| 工具 | 能转什么 | 许可 | 用法 |
| --- | --- | --- | --- |
| FreeCAD（freecadcmd 无界面） | STEP/IGES/IFC/STL/OBJ/glTF/FBX/DXF 等几乎全部 | LGPL | 检测到用户机器安装则自动调用；绿色包不内置 |
| ODAFileConverter | DWG/DXF/DGN/DWF 各版本互转 | 专有免费工具（不可再分发） | 用户自备，检测到则用于 DWG 版本兜底 |
| Blender（blender -b） | 几乎所有 3D 格式 | GPL | 用户自备，做兜底网格转换 |

## 3. 目标架构

```
┌─ 打开文件 ─────────────────────────────────────────────┐
│  kurisucad.exe file.xxx                                   │
└──────────────┬─────────────────────────────────────────┘
               ▼ 按扩展名/魔数分发
┌─ Importer 路由 ────────────────────────────────────────┐
│  .dwg/.dxf  → kurisuengine sidecar（现有）→ Scene NDJSON       │
│  .skp       → openskp（Rust crate）→ SkpScene JSON      │
│  .3dm       → rhino sidecar（rhino3dm）→ Scene NDJSON   │
│  .stp/.igs  → OCCT sidecar（opencascade-rs 或 OCP）     │
│              → StepScene JSON                          │
│  .ifc       → ifc sidecar（IfcOpenShell/ifc_rs）        │
│              → IfcScene JSON                           │
│  .glb/.obj/.stl/.ply/.3mf/.dae/.urdf/.usda             │
│            → mesh 解析（纯 Rust crates）→ MeshScene     │
│  .yjk 原生  → 不支持；引导用户导出 DWG/DXF/IFC           │
│  未知/专有  → 检测 FreeCAD/ODA/Blender → 外部转换       │
└──────────────┬─────────────────────────────────────────┘
               ▼
┌─ 归一化中间层 ─────────────────────────────────────────┐
│  Scene NDJSON（二维图纸，现有）                          │
│  MeshScene JSON（拟新增：mesh + 图层 + 变换 + 材质）      │
└──────────────┬─────────────────────────────────────────┘
               ▼
┌─ 渲染层 ───────────────────────────────────────────────┐
│  kurisucad-flatten / kurisucad-render（二维，现有）                    │
│  kurisucad-mesh（拟新增：三角网格、相机、深度、材质）            │
└────────────────────────────────────────────────────────┘
```

**关键决策**：三维网格不塞进 `Scene`（它是二维实体模型），而是新增 `MeshScene`。二维图纸和三维模型可以在同一标签页共存（例如把 SKP 的投影作为二维图层叠加在 DWG 底图上）。

## 4. 分阶段路线图

### P0：SketchUp 线稿预览（2–4 周）— 建议最先做

- 集成 `openskp` crate（1.11.0，MIT，纯 Rust）；
- 解析 `.skp` → 提取边/线/文字/图层 → 生成 `Scene` NDJSON 的二维投影（默认俯视或当前视角）；
- UI：文件对话框加 `.skp`；状态栏标注“SketchUp 线稿预览”；
- 验收：10+ 张真实 `.skp`（SketchUp 2017–2024 各版本）能打开、线稿可见、可测距；
- 风险：OpenSKP 较新（3135 下载），需用真实文件做兼容性验证；不支持的旧版 .skp 要明确报错而非空图。

#### P0 任务分解

| # | 任务 | 依赖 | 产出 | 验收标准 |
| --- | --- | --- | --- | --- |
| P0-1 | 引入 `openskp` crate，写最小解析 demo（读 .skp → 打印版本/定义数/包围盒） | 无 | `examples/skp_probe` 或 kurisucad-cli 子命令 | 能解析至少 1 个真实 .skp；非法文件返回明确错误 |
| P0-2 | 调研 OpenSKP API：`SkpModel` 的 edges/faces/texts/layers/instances 结构，确定“二维投影线稿”提取方案（边→线段、面→边界线、组件实例→变换展开、图层→Scene.layers） | P0-1 | API 笔记 + 提取方案 | 明确每类几何到 `kurisucad_core::Entity` 的映射表 |
| P0-3 | 新增 `kurisucad-skp` crate（或 kurisucad-flatten 内模块）：`.skp → Scene` 转换器，输出 Scene NDJSON | P0-2 | `kurisucad_skp::skp_to_scene(path, view_dir)` | 单测：构造/使用测试 .skp → Scene 非空、包围盒合理、图层映射正确 |
| P0-4 | 投影策略：默认俯视（Top）+ 可选前/后/左/右/轴测；投影平面选择写入 meta | P0-3 | 投影参数 | 俯视投影线稿与 SketchUp 自身导出 DXF 视觉一致（抽样对比） |
| P0-5 | 打开管线：`.skp` 扩展名/魔数分发 → skp_to_scene → 现有 Scene 装载；UI 状态栏显示“SketchUp 线稿预览 · 俯视投影” | P0-3 | kurisucad 可打开 .skp | 拖入/打开 .skp 出现二维线稿；测量、图层、查找可用 |
| P0-6 | 文件对话框/关联/README/使用说明加 .skp；`kurisucad-cli verify` 支持 .skp 分类 | P0-5 | 分发与文档更新 | verify 对 .skp 输出 ok/unsupported 分类；README 支持格式表更新 |
| P0-7 | 真实样本回归：收集 ≥10 张 .skp（SU2017–2024、含组件/组/文字/图层），全部跑通或明确归类失败原因 | P0-5 | `docs/skp-verify-*.json` | ≥8 张 ok；失败样本有明确错误信息而非空图/崩溃 |
| P0-8 | 性能：大 .skp（>50MB / >10 万面）线稿提取时间与内存基线，必要时加面数上限降级 | P0-7 | 性能记录 | 50MB 样本提取 <10s；内存 <500MB |

**P0 依赖链**：P0-1 → P0-2 → P0-3 → P0-4 → P0-5 → {P0-6, P0-7} → P0-8。P0-6/P0-7 可与 P0-8 并行。

### P1：三维网格查看器骨架（4–8 周）— 与 P0 可并行

- 新增 `MeshScene` 中间格式 + `kurisucad-mesh` crate：
  - 数据：vertices / indices / normals / uvs / material / node transform / layer；
  - 渲染：正交/透视轨道相机、深度排序、简单 Phong、线框模式、包围盒；
- 集成纯 Rust 解析：`gltf`（glb/gltf）、`tobj`、`stl_io`、`ply-rs`；
- `.glb/.obj/.stl/.ply` 直接打开进 3D 视图；
- 验收：100MB 内 glb/stl 正常旋转缩放，帧率 ≥30fps（核显）。

#### P1 任务分解

| # | 任务 | 依赖 | 产出 | 验收标准 |
| --- | --- | --- | --- | --- |
| P1-1 | 设计 `MeshScene` 中间格式：nodes（变换树）/ meshes（v/n/uv/索引）/ materials / layers / bounds；写 schema 文档 + serde 类型 | 无 | `kurisucad-mesh` crate 骨架 + schema | serde round-trip 测试通过；schema 评审通过 |
| P1-2 | glTF/GLB 解析：`gltf` crate → MeshScene；支持 mesh 节点变换、材质 baseColor、索引/非索引 | P1-1 | `gltf → MeshScene` | gltf crate 官方示例模型全部可解析；单元测试覆盖 node 变换与材质 |
| P1-3 | OBJ 解析：`tobj` → MeshScene；MTL 材质基础支持 | P1-1 | `obj → MeshScene` | tobj 示例模型可解析；多材质/多组正确 |
| P1-4 | STL 解析：`stl_io`（二进制+ASCII）→ MeshScene；无材质/图层，单节点 | P1-1 | `stl → MeshScene` | ASCII/binary STL 均可解析；>100MB 文件不 OOM |
| P1-5 | PLY 解析：`ply-rs` → MeshScene（顶点色/面片） | P1-1 | `ply → MeshScene` | ply-rs 示例可解析；顶点色保留 |
| P1-6 | 三维渲染器 `kurisucad-mesh-render`：正交/透视轨道相机（旋转/平移/缩放）、深度测试（painter 或深度缓冲）、背面剔除、简单 Phong、线框模式、包围盒适配 | P1-1 | 渲染 crate | 立方体/球体模型渲染正确；线框/实体切换；包围盒自动取景 |
| P1-7 | 打开管线：`.glb/.gltf/.obj/.stl/.ply` 扩展名分发 → MeshScene → kurisucad-mesh 渲染；与现有二维标签页共存（新标签页类型） | P1-2~P1-6 | kurisucad 可打开 3D 文件 | 5 种格式均能打开并交互；二维 DWG 不受影响 |
| P1-8 | UI：3D 视图工具栏（线框/实体、重置视角、包围盒）、状态栏（顶点数/面数/文件大小）、快捷键 | P1-7 | UI 完成 | 所有工具可用；快捷键不冲突 |
| P1-9 | 性能基线：100MB glb/stl 在核显（HD5500 级）≥30fps；大网格视锥剔除 + 实例化；必要时 LOD | P1-7 | 性能报告 | 目标帧率达标；卡顿场景有降级策略 |
| P1-10 | `kurisucad-cli verify` 支持 3D 格式分类；README/使用说明/打包体积门禁更新 | P1-7 | 分发与文档 | verify 输出 ok/partial；包体 ≤35MB/≤20MB 不破 |
| P1-11 | 回归：真实 3D 样本（glb/stl/obj 各 ≥5 个，不同来源）全部跑通或明确归类 | P1-7 | `docs/mesh-verify-*.json` | ≥80% ok；失败有明确原因 |

**P1 依赖链**：P1-1 → {P1-2, P1-3, P1-4, P1-5}（四个解析器可并行）→ P1-6（渲染器可与解析并行开发，用假数据先测）→ P1-7 → {P1-8, P1-9} → {P1-10, P1-11}。

**P0 ∥ P1**：两条线完全独立（P0 走 Scene 二维管线，P1 走 MeshScene 三维管线），可分给不同人/会话并行；唯一共享点是 `kurisucad-app` 的打开分发和标签页类型，需要在 P1-7 / P0-5 集成时协调。

### P2：Rhino `.3dm` 与 B-rep 桥接（4–8 周）


- `.3dm`：新增 `rhino-sidecar`（Python + rhino3dm 或 Node + rhino3dm）：
  - 提取曲线、边界、图层 → 生成 Scene NDJSON（二维图纸语义）；
  - NURBS 曲面先做轮廓线/剖切线提取，不引入完整 B-rep；
- STEP/IGES：评估 `opencascade-rs`（Rust 绑定 OCCT）：
  - 若绑定可用 → `occt-sidecar` 直接进 Rust 工作区；
  - 若不可用 → 走“可选外部转换器”路线（FreeCAD headless 转 STEP→glb/stl/dxf）；
- IFC：`ifc_rs`/`cst-ifc-rs` 评估，或 IfcOpenShell Python 侧车；
- 验收：真实 `.3dm`（Rhino 6/7/8）曲线可见；`.stp` 机械件能出线稿/网格预览。

### P3：格式补全与外部转换器适配（持续）

- 3MF（lib3mf 或 three-mf）、Collada、URDF、USD；
- FreeCAD/ODAFileConverter/Blender 外部转换器探测与调用（用户自备，不内置）；
- YJK：收集真实导出样本，确认 DWG/DXF 覆盖度；原生格式不承诺。

### P4：三维与二维融合（远期）

- 同一标签页内二维图纸 + 三维模型叠加（SKP 投影套在 DWG 底图上）；
- 三维剖切面与二维图联动；
- 点云（E57/LAS）评估。

## 5. 社区项目清单（已核实）

| 项目 | 用途 | 许可 | 活跃度 | 备注 |
| --- | --- | --- | --- | --- |
| iamahsanmehmood/openskp | SKP 解析/转换 | MIT | 239★，2026-12 活跃 | Rust crate `openskp` 1.11.0，无外部依赖 |
| mcneel/rhino3dm（原 rhino3dm） | 3DM 读写 | Rhino 许可 | 782★，2026-12 活跃 | Python/JS/.NET，无 Rust 官方版 |
| bschwind/opencascade-rs | OCCT Rust 绑定 | LGPL-2.1 | 277★，2026-11 活跃 | STEP/IGES 内核；需验证绑定完整度 |
| CadQuery/OCP | OCCT Python 绑定 | Apache-2.0 | 640★，2026-12 活跃 | Python 侧车备选 |
| KhronosGroup/glTF（`gltf` crate） | glTF/GLB | MIT/Apache | 1400 万下载 | 三维查看首选 |
| tobj / ply-rs / stl_io | OBJ/PLY/STL | MIT | 数百万下载 | 网格解析标配 |
| IfcOpenShell | IFC 内核 | LGPL-3.0 | 3118★，活跃 | 重型，走可选侧车 |
| MetabuildDev/ifc_rs、cst-ifc-rs | IFC Rust 解析 | MIT | 小体量 | 需评估完整度 |
| assimp/assimp | 40+ 格式导入 | BSD | 1.3 万★，活跃 | C++，可作外部转换器后端 |
| FreeCAD | 参数化建模/转换 | LGPL | 活跃 | headless 转换兜底，不内置 |
| ODAFileConverter | DWG/DXF 版本互转 | 专有免费 | — | 用户自备，绿色包不分发 |

## 6. 风险与待决问题

1. **OpenSKP 成熟度**：项目很新（2026 年初发布），真实 `.skp` 兼容性需拿样本验证；不行就退到“引导用户在 SketchUp 里导出 DXF/DWG”。
2. **OCCT 体积**：OCCT 动态库数百 MB，不可能进绿色包；`opencascade-rs` 若可行也需评估最终体积，可能仍走外部转换器。
3. **Python 运行时**：Rhino/IFC 的 Python 方案与绿色单文件夹冲突；备选是嵌入式 Python（体积 +30MB）或等 Rust 原生实现成熟。
4. **3D 渲染性能**：核显目标机（ThinkPad T450 HD5500）上大网格需要 LOD/视锥剔除/实例化，kurisucad-mesh 设计时就要考虑。
5. **许可**：OCCT 是 LGPL-2.1（动态链接 OK），IfcOpenShell 是 LGPL-3.0（同），rhino3dm 是 Rhino 许可（需确认再分发），OpenSKP/MIT 系无压力。
6. **YJK**：原生格式无公开资料，建议只承诺“YJK 导出的 DWG/DXF/IFC 可打开”，并在文档中说明。

## 7. 验收总则

- 每个新格式都要有 `kurisucad-cli verify` 级别的分类报告（ok / partial / unsupported / parse_failed）；
- 每个格式至少 3 张真实样本（不同版本/来源）验证；
- 新增格式不回归：`cargo test --workspace`、HAOCHEN-TEST、57 张 go-cad testdata 全绿；
- 绿色包体积门禁不变（解压 ≤35MB / zip ≤20MB）；外部转换器一律不进包。

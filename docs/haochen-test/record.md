# 浩辰（GstarCAD）图纸测试记录

topic: HAOCHEN-TEST
触发：测试浩辰/GstarCAD 图纸、复验兼容性或追加测试结论时读这份记录。
复检：每次发版前；无新样本时最长 90 天
沉淀：本目录只保留测试证据与结论；通用支持说明归口 `docs/tianzheng-haochen.md`，此处不复述规则。

## 测试版本与环境

- 日期：2026-12-24
- KURISUcad：v0.3.0（初测提交 `8a2f4b0`）；界面/大图渲染修复在 v0.3.1 发布
- 侧车：`D:\liang.jiwei\Documents\kurisuCAD\gocad.exe`（v0.3.0）
  - sha256：`17b20f04e54cd80546ac6bb841a69815ee09af219a3b84e75ea4b323a98f8589`
- 验证工具：从 v0.3.0 源码构建的 `cv-cli`（`cargo build --release -p cv-cli --bin cv-cli`）
- 原始报告：`verify-20261224.json`
- 渲染图目录：`renders/`

## 测试方法

1. 用 `cv-cli verify` 调侧车解析 4 个桌面 GstarCAD 样本，检查状态、实体数、序列化数、跳过数、图层、图框、代理与第三方类名统计。
2. 用 `cv-cli render --width 1600` 逐个导出 PNG，检查能否成功出图。
3. 保存原始 JSON 与 PNG 作为证据；本记录中的数字均来自该 JSON 与渲染产物。

重跑命令示例：

```bash
cd /c/Users/liang.jiwei/Projects/kurisucad
cargo build --release -p cv-cli --bin cv-cli
CADVIEW_GOCAD='D:\liang.jiwei\Documents\kurisuCAD\gocad.exe' \
  ./target/release/cv-cli.exe verify \
  'D:\liang.jiwei\Desktop\2023610-R#-XBGF.dwg' \
  'D:\liang.jiwei\Desktop\2023610-K1K3#-XBGF.dwg' \
  'D:\liang.jiwei\Desktop\K1.dwg' \
  'D:\liang.jiwei\Desktop\K1K1铺装整合版(1)0_t3(1).dwg' \
  --out docs/haochen-test/verify-20261224.json
```

## 样本

4 个文件均位于 `D:\liang.jiwei\Desktop\`，DWG 版本均为 AC1018，文件内 ProductInformation 标明 `name="GstarCAD"`、公司为苏州浩辰软件股份有限公司，确认为浩辰保存的图纸。

| 文件 | 大小（字节） | 修改时间 | 类型/版本 | sha256 |
| --- | ---: | --- | --- | --- |
| `2023610-R#-XBGF.dwg` | 23805806 | 2026-10-10 09:52:20 | AC1018，GstarCAD | `8d3095ea27a4dc2c1c30878a9e1335acea8ebccb370de8ba705f292f2f5c51cb` |
| `2023610-K1K3#-XBGF.dwg` | 16006534 | 2026-09-09 17:33:33 | AC1018，GstarCAD | `e8d14b3d21098669eeb0c35857a6dac52c0981b8d1930b9b4d6287f91bc9aef9` |
| `K1.dwg` | 1936085 | 2026-09-02 16:30:51 | AC1018，GstarCAD | `0fb6c5e3e4d56f0f93bfc8e2182c1488920b9c6a09c5096d97bc2d8405ce0b1b` |
| `K1K1铺装整合版(1)0_t3(1).dwg` | 18845560 | 2026-08-21 14:27:44 | AC1018，GstarCAD | `3feab3cdad0dc6bf05156bd86d23cad7928bbc7bd2f65825fb647e8c38986dd2` |

## 验证结果

汇总：`total=4`，`ok=4`，`failed=0`。全部能完成解析并有可绘制实体（无静默空图）。

| 文件 | status | entities | serialized | skipped | texts | layers | sheets | proxy_entities | proxy_rendered | elapsed_ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `2023610-R#-XBGF.dwg` | ok | 95550 | 95466 | 84 | 49373 | 2515 | 5 | 0 | 0 | 14339 |
| `2023610-K1K3#-XBGF.dwg` | ok | 55036 | 55011 | 25 | 25458 | 950 | 4 | 0 | 0 | 10079 |
| `K1.dwg` | ok | 19530 | 19495 | 35 | 18444 | 223 | 1 | 0 | 0 | 4819 |
| `K1K1铺装整合版(1)0_t3(1).dwg` | ok | 70340 | 70338 | 2 | 43629 | 1138 | 9 | 0 | 0 | 10220 |

### 按类型统计（by_kind）

- `2023610-R#-XBGF.dwg`：line 37029、polyline 28725、text 12354、hatch 5254、insert 4395、arc 2949、circle 2777、dimension 1512、mtext 270、point 75、leader 49、solid 37、spline 28、ellipse 12、skipped_other 84。
- `2023610-K1K3#-XBGF.dwg`：line 20922、polyline 15278、text 6110、hatch 6066、insert 2271、circle 2105、arc 1537、dimension 375、mtext 136、ellipse 120、point 32、solid 28、leader 25、spline 6、skipped_other 25。
- `K1.dwg`：polyline 7996、text 5600、line 3892、insert 774、hatch 735、arc 228、circle 153、dimension 43、mtext 31、point 30、solid 6、spline 4、leader 3、skipped_other 35。
- `K1K1铺装整合版(1)0_t3(1).dwg`：line 24206、polyline 23565、text 11734、insert 5397、circle 2210、arc 1646、dimension 1171、mtext 176、ellipse 120、leader 36、point 32、solid 30、spline 15、skipped_other 2。

### 第三方类名（CLASSES 统计，不代表存在对应实体）

- `2023610-R#-XBGF.dwg`：共 4 个（AEC 2 个，TCH 2 个：`TCH_DBCONFIG`、`TCH_GROUPIDCONFIG`），实际代理实体 0。
- `2023610-K1K3#-XBGF.dwg`：共 209 个（AEC 207 个，TCH/TDB 2 个：`TCH_DBCONFIG`、`TDBINTERFACERECORD`），实际代理实体 0。
- `K1.dwg`：0 个。
- `K1K1铺装整合版(1)0_t3(1).dwg`：0 个。

## 渲染结果

4 个样本均成功导出 1600px 宽 PNG，渲染图保存在 `renders/`；目视检查出图非空白，线、填充、圆、文字均有内容。

| 文件 | 渲染耗时（ms） | PNG 字节数 | 渲染图 |
| --- | ---: | ---: | --- |
| `2023610-R#-XBGF.dwg` | 34540 | 324451 | `renders/2023610-R#-XBGF.png` |
| `2023610-K1K3#-XBGF.dwg` | 37916 | 195001 | `renders/2023610-K1K3#-XBGF.png` |
| `K1.dwg` | 9381 | 314931 | `renders/K1.png` |
| `K1K1铺装整合版(1)0_t3(1).dwg` | 36902 | 209947 | `renders/K1K1铺装整合版(1)0_t3(1).png` |

## 诊断结论

- 4/4 `ok`，且 `serialized + skipped = entities`，无静默空图。
- 4 个样本 `proxy_entities=0`、`proxy_rendered=0`，未遇到需要解码代理图形的实体。
- 两个总图文件虽在 CLASSES 中声明了 AEC/TCH 类名，但模型空间没有对应自定义实体；K1 与 t3 铺装图 CLASSES 为空。
- `skipped_other` 计数：R# 84、K1K3# 25、K1 35、K1K1 t3 2。
  - K1K1 t3 的 2 个已定位：`BLOCK`（句柄 `0x20`，块名 `*Model_Space`）与 `ENDBLK`（句柄 `0x21`），均为模型空间块边界结构标记，无几何字段；侧车不序列化它们是正确的，不是缺图元。
  - 其余 3 个样本的 `skipped_other` 尚未逐个定位。
- 渲染验证的是侧车出图；KURISUcad 界面的交互测试尚未执行。

## 待验证 / 未覆盖

- GUI 交互：打开、图层开关/独显、距离/面积测量、文字搜索与跳转放大、PNG/SVG/PDF/拆图 PDF 导出、图框跳转、最近文件下拉。
- 除 K1K1 t3 的两个块标记外，其余 `skipped_other` 的具体实体类型与出图影响。
- 与浩辰原图显示结果逐项比对（文字、标注、填充、图层颜色）。
- 更多浩辰垂直产品样本（`GCAD*` 自定义对象、带代理图形或无代理图形的文件）。
- 本记录只覆盖桌面这 4 个样本，不构成对全部浩辰文件的结论。

## 界面问题记录（2026-12-24）

- 用户反馈：打开 K1K1 铺装图后缩放，标注文字显示异常并最终窗口冻结。
- 复现分析：该图块展开后 `flat.polylines=3744229`、`flat.texts=2200963`；原界面每帧遍历全部折线和全部文字，且文字只按字号 5..400px 过滤、不做视口剔除；缩放后百万级文字同时做字形布局导致卡死，字号超过 400px 的文字又被直接丢弃导致标注消失。
- 本地修复（`crates/cv-app`）：新增折线/文字/点空间索引 BVH 按视口查询；文字包围盒投影剔除；字号超上限改为夹取而不是丢弃；大图增加最小可见尺寸 LOD 与文字每帧预算（4000 条）。
- 追加定位：截图里的超大 `P1/P2/P3/P4` 文字来自 INSERT 的 ATTRIB。侧车输出的属性坐标/字高已在父块坐标系中（例如 h=75、插入缩放 30 后仍是 75），旧展平代码又套了一次 `child_xf`，把属性文字放大到 2250（30 倍）并错位。
- 修复：`flatten_entity` 的 attribs 改为只叠加祖先变换 `xf`，不再叠加当前 INSERT 的 `child_xf`；新增单测 `insert_attribs_are_not_scaled_twice`。修复后属性文本最大高度由 900000 降为正常范围，P2 属性高度 2250 -> 75。
- 追加反馈：用户反馈标注文字重复出现（每格同时有静态文字和属性文字，另有 6 对整块重复插入）。
- 修复：展平后新增 `dedupe_texts`，按文字内容 + 位置在 0.8×字高内（字号同量级）去重，字号更大的优先保留；新增单测 `dedupes_near_duplicate_text_labels`。
- 追加反馈：用户反馈刚才死机，稳定性和运行效率仍需提升。
- 优化（稳定/性能）：
  - BVH 构建改为 Morton 空间排序 + 固定叶子批量建树（只扫图元两次、排序一次），实测 K1K1 `flatten` 41.16s -> 11.35s。
  - 文本去重移到展平过程中，K1K1 展平文字 2200963 -> 817921，避免先存百万重复文字；模型空间完全重合的无属性 INSERT 跳过（K1K1 跳过 39 个）。
  - 删除 1085 万个 `snap` 候选点（约 173MB），测量吸附改为按光标附近 BVH 局部查询。
  - 主图框计算移入后台线程（load_scene），避免加载完成瞬间 UI 线程扫描百万图元；加载完释放 NDJSON 字符串内存。
  - 渲染增加每帧预算：交互中最多 6000 折线/350 文字，停下 120ms 后自动补一帧 25000 折线/1500 文字；避免缩放拖动时几万图元把界面拖死。
  - 搜索改为直接遍历展平文字引用，不再克隆整份文本。
  - 展平增加硬上限（折线 400 万、文字 120 万），超限时状态栏/日志提示，防止异常图纸打满内存。
- 追加要求：用户强调重点是不死机，非显示范围不要渲染、分块并继续找提升空间。
- 分块/剔除强化：
  - 实心填充新增 `FlatFill.bbox` 与 `fill_bvh`，绘制前只查询视口相交块并严格剔除视口外填充，按面积优先限制在 200 个/帧（交互中 60）。
  - 折线/文字继续使用 Morton BVH 空间分块查询视口矩形；折线每帧上限降为 6000（交互中 1500），文字 600（交互中 120），点 1500（交互中 400）；交互结束后 120ms 补一帧完整细节。
  - 搜索命中高亮只画视口内且最多 300 个（交互中 80），最多扫描 5000 个命中；测量吸附只在光标附近查询 BVH。
  - 折线绘制的屏幕坐标复用临时缓冲，减少每帧分配。
- 验证：`cargo test -p cv-app --release` 11/11 通过；新 `cadview.exe` 已替换到 `D:\liang.jiwei\Documents\kurisuCAD\cadview.exe`（sha256 `216e60f9...`）。实际界面复测待用户确认。
- 后续潜力：当前仍有完整展平 3475974 条折线、817921 文字；最大优化方向是块实例按需渲染/瓦片缓存（只展开可见视口内的块实例，避免全图展开），以及文字字形缓存/瓦片式离屏底图缓存；需较大改造，本轮先用视口分块剔除与每帧预算保证不卡死。
- 追加要求：继续优化渲染管线，确保视口外图元完全不参与计算，并添加帧间缓存防止重复构建。
- 渲染管线优化：
  - 新增 `FrameCache`/`FrameCacheKey`：缓存已构建的 egui 形状（填充 mesh、折线、点、文字 galley），key 包含视图中心/缩放、画布矩形、主题、图层可见哈希、交互/完整细节档位；命中时直接复用，不再查询 BVH/投影/布局文字/三角化填充。鼠标移动重绘时复用交互档缓存，停止 120ms 后补一帧完整细节并缓存。
  - 视口外完全不参与：折线/文字/点/填充全部先经各自 BVH 视口查询并严格 bbox/点相交剔除；搜索高亮改为通过 `text_bvh` 只查视口内命中（不再遍历全部命中）；测量吸附只查光标附近 BVH。
  - 缓存加载新图时清空；图层开关（哈希变化）、主题/窗口尺寸/缩放平移变化自动失效重建。
- 验证：`cargo test -p cv-app --release` 11/11 通过；新 `cadview.exe` 已替换到 `D:\liang.jiwei\Documents\kurisuCAD\cadview.exe`（sha256 `15aba04e...`）。实际界面复测待用户确认。
- 追加实现：块实例按需展开 / 实例缓存。
  - 预估块展开几何超过 400,000 时启用惰性几何：只全量展平文字（搜索/标注/高亮仍完整）和模型空间直接图元，块内几何不预展开。
  - `LazyGeometry`：为顶层 INSERT 建根 BVH；递归拆分大块（>2000 图元不整块缓存，继续下拆到子块/直接几何段）；视口内命中且屏幕尺寸达到 LOD 阈值的块实例才展开。
  - 块实例缓存 `LazyCache`：key=块句柄+实例变换+部分标记；整块展开结果按块缓存，缓存内图元按世界尺寸降序排序；FIFO 淘汰，上限 384 项/160,000 图元；当前帧活跃项不被淘汰。
  - 绘制按可见实例数量均匀配额出图，避免限额都被第一个块吃掉；帧间缓存继续复用已构建形状。
- K1K1 实测：预估展开几何 3,479,893；`flatten` 11.35s → 6.54s；直接展平折线 3,475,974 → 51,828；文字仍 817,921；截图视口命中 30 个实例，首次查询+展开缓存 111ms，缓存折线 39,151 条。
- 验证：`cargo test -p cv-app --release` 12/12 通过（新增 `lazy_geometry_caches_visible_block_instances`）；新 `cadview.exe` 已替换到 `D:\liang.jiwei\Documents\kurisuCAD\cadview.exe`（sha256 `49dbbc0c...`）。实际界面复测待用户确认。
- 继续优化视口剔除与帧间缓存：
  - 视口范围从 10% 留边收紧为仅多留 8 屏幕像素，减少视口外一圈块实例参与查询/展开。
  - BVH 新增可提前终止遍历 `for_each_in_until` / `for_each_in_where_until`：折线候选、文字候选、填充候选、点、搜索高亮、惰性根块收集达到候选上限后立即停止，不再扫完整个视口/全图。
  - 惰性块实例按帧限时展开：交互中 4ms、停稳后 24ms；未展开完的下一帧继续，不把帧缓存写入半成品，补齐后才缓存帧形状，避免首次进入密集区域卡顿。
- 验证：`cargo test -p cv-app --release` 12/12 通过；新 `cadview.exe` 已替换到 `D:\liang.jiwei\Documents\kurisuCAD\cadview.exe`（sha256 `284eb350...`）。
- 用户反馈：速度快了但画面闪烁，实体一会儿显示一会儿不显示。
- 闪烁根因：
  - `pointer_active` 把任意鼠标微动都判成交互档，导致绘制预算和帧缓存 key 在“交互档/完整档”之间反复切换，图元成批闪现/消失。
  - 惰性块实例按帧限时展开时，绘制配额按已处理项数计算；新实例加入后配额缩小，已绘制图元反而变少。
- 修复：
  - 绘制预算改为固定档（3000 折线/300 文字/120 填充/800 点/128 惰性实例/1800 惰性折线）；帧缓存 key 去掉 `fast`；鼠标移动不再触发细节切换，只有真正拖动/缩放后才用 4ms 限时展开，停稳后 24ms 渐进补齐。
  - 惰性实例配额改为按完整可见实例数固定计算；限时展开跳过的帧只暂不画未展开项，已展开项每帧稳定保留，不出现“先画后消失”；缓存补齐后才写帧缓存。
- 验证：`cargo test -p cv-app --release` 12/12 通过；新 `cadview.exe` 已替换到 `D:\liang.jiwei\Documents\kurisuCAD\cadview.exe`（sha256 `9ee54bd1...`）。
- 用户反馈：该视图拖动时视口内实体仍会一会儿显示一会儿消失（未移出视口）。
- 复现统计（截图视图 center=1638858.15,-4531770.39 scale=0.677）：可见折线 1128（<旧上限3000）、可见文字 575（>旧上限300）、惰性实例 35（缓存折线 50105）。
- 根因：
  - 文字全局 top300 截断：拖动时新文字进入视口就会把旧文字挤出前 300，导致标签闪现。
  - 折线全局 top3000 截断有同样问题。
  - 惰性块实例每项配额按可见实例数 N 计算（1800/N）：拖动时边缘实例增减导致 N 变化，所有实例配额一起变，已显示的线消失/重现。
- 修复：
  - 折线/文字改为固定世界瓦片（384 屏幕像素）内固定配额：折线每瓦片 250、文字每瓦片 100，并按屏幕尺寸 + 索引稳定排序；同一瓦片内选中集合不随其它瓦片进出变化。
  - 惰性块实例改为每实例固定上限（折线 64、填充 16、点 16，最多 96 实例），不再依赖当前可见实例总数；已有实例绘制集合固定不变。
  - 交互限时展开预算 4ms→8ms，减少边缘新实例尚未缓存造成的短暂缺块。
- 验证：`cargo test -p cv-app --release` 12/12 通过；新 `cadview.exe` 已替换到 `D:\liang.jiwei\Documents\kurisuCAD\cadview.exe`（sha256 `7263ea82...`）。
- 录屏分析（用户操作视频，视图缩放约 0.016）：
  - 该视图实际可见待绘制折线 2519 条、文字 69 条、**惰性块实例 1136 个**；旧上限仅 96 个，导致大部分块实例被截断，拖动时入选的 96 个变化 → 成片实体闪现/消失。
  - 旧实现还按实例缓存整棵子树（每个实例一份），存在缓存淘汰和逐帧限时展开，拖动时新进入实例需要重建。
- 修复：
  - 改为 **块定义级本地几何缓存**：同一块定义只展开一份本地坐标几何（`local_cache: (block, part)`），所有实例复用；绘制时按实例变换投影到视口，不再为每个实例复制/淘汰世界坐标几何，也不再渐进缺失。
  - 惰性实例收集上限提高到 4096（覆盖该视图 1136 实例），排序用分数 + key 稳定 tie；不再因截断换实例。
  - 每实例绘制配额只由该实例自身屏幕包围盒尺寸决定（折线 `clamp(score/20, 2..64)`，填充/点 `clamp(score/80, 1..16)`），平移时不变，不依赖其它实例数量。
- 验证：`cargo test -p cv-app --release` 12/12 通过；新 `cadview.exe` 已替换到 `D:\liang.jiwei\Documents\kurisuCAD\cadview.exe`（sha256 `1e365c15...`）。

## 2026-12-25 复验

- 引擎修复后重新 `cv-cli verify` 4 个样本：`status=ok`，`skipped=0`，
  `serialized + skipped = entities`，记录见 `verify-20261225.json`。
- `skipped_other` 已定位：`WIPEOUT`（R# 78、K1K3# 20、K1 33）按遮罩边界输出闭合折线；
  `MULTILEADER`（R# 4、K1K3# 3）输出引线折线与文字；`BLOCK/ENDBLK` 为块结构标记，
  已从实体总数中排除，不再计入 skipped。
- 界面交互抽检（v0.3.2 工作区构建，K1 / K1K3#）：单窗口加载正常，状态栏显示
  `已加载 19528 个实体` 与 `已画 / 跳过 19528 / 0`；第二实例转交文件后在已有窗口新建标签页，
  点击标签可切换回 K1 且标题同步；图层/信息/菜单在可访问性树中可操作。
- 布局抽检（`vendor-engine/testdata/lw_PolyLine2D.dwg`）：模型空间为空但 6 个布局有内容，
  自动进入 `Layout1`，底部「模型 / 布局」标签列出 Layout1/A4/A3/A2/A1/A0。
- 说明：测试中发现测试目录 `engine.json` 的 sha256 未随 `gocad.exe` 更新会导致
  「引擎文件校验失败」；已同步更新该目录的 `engine.json`，打包脚本会自动重算。

## 图案填充（2026-12-26）

- 非实心 HATCH 由「只描边界环 / 单族等距斜线近似」改为按 DWG/DXF 图案定义线
  （`deflines`：角度/原点/偏移/划线表，CAD 保存时已应用填充角度与比例）生成：
  多族平行线、实线/空段/点划线，偶奇规则裁剪到边界环内（支持内孔），块内填充随变换缩放旋转。
- 侧车 `scene` 行新增 `deflines`/`double`/`pattern_type`；DXF 52/53 角度按度读入转弧度、写出转回度
  （与 DWG 位流及渐变角度 460 同口径），修复 DXF 图案定义线尾部重复追加一条的问题。
- 主程序展平与侧车 PNG/SVG/PDF 导出共用同一生成规则；病态密集图案按
  「扫描线数 × 边界顶点数 > 50,000,000」预算跳过该定义线族，避免加载/导出卡死。
- 验证：`cd vendor-engine && go test ./...` 全过（新增 `hatch_pattern_test.go`、`hatch_angle_test.go`）；
  `cargo test --release --workspace` 全过（cv-app 24/24，新增 deflines 划线/块变换测试）；
  真实样本展平：K1 0.46s（381,627 折线）、K1K1_T3 2.49s（2,401,334 折线，修复前 132s）；
  侧车渲染 K1 1600px 1.37s；`lw_example2018` 金标参照图按新图案渲染重新固化（差异率 0%）。
- 文档：README 与 `packaging/使用说明.txt` 更新填充能力说明；通用说明见 `docs/tianzheng-haochen.md`。

## 审查修复（2026-12-26）

来源：外部审查包 `kurisucad-review-20261224`（对照 v0.3.1，已按 v0.4.0 重基）。

- 安全（H1/M1）：侧车 `--width` 严格校验 1..16384，非法值走 `exitBadArgs(2)`；`RenderPNG`
  宽高硬上限 16384，防恶意图纸申请 PB 级内存。验证：`--width 100000/abc/0` 均返回 exit 2，
  正常 `--width 1600` exit 0。
- 展平性能（P0，Rust 补丁重基并保留 v0.4.0 的 `LayerCtx`/`handle`/HATCH `deflines`）：
  直通/惰性两份几何展开收口为 `emit_geometry` + `PrimSink`（A3）；`TextDeduper` 改开放寻址表
  + 链式桶 + Bloom 预筛；BVH 查询改定长栈；Morton 排序改稳定 LSD 基数排序；`cv-render`
  新增无分配 `*_into` / `transform_polyline_in_place` 变体（旧函数保留薄封装）。
- 侧车性能：`ndjsonWriter` 加 1 MiB `bufio` 缓冲（A4）；`extents`/`quantileSheetBounds`
  分位改 `drawing.QuantileAt` 选择（补全缺失实现，含 NaN 退化排序与等价性测试
  `TestQuantileAtMatchesSortIndex`）。
- 可测性（A1/A2）：`flatten.rs` 提成独立 `cv-flatten` crate（依赖 cv-core/scene/render）；
  `titlebar.rs` 的 `work_rect` 补 `#[cfg(windows)]`，`instance::Outcome` 非 Windows 兼容
  `allow(dead_code)`，`cargo check -p cv-app --target x86_64-unknown-linux-gnu` 通过（E0433 消除）。
- 文档：README 修正 crate 数（新增 cv-flatten 后为 9）、图案填充真实绘制说明、渲染后端措辞；
  `README.promo.md` 同步更新版本 v0.4.0、图案填充表述与 9 个 crate。
- P1 续（H2 第一步 / U1）：`cv-scene` 新增 `parse_scene_reader(Read)` 流式入口（与
  `parse_scene` 共用 `parse_scene_values`），`load_scene` 去掉 `read_to_string` 整文件中间层改
  `BufReader`；`FrameCache.shapes` 改 `Arc<Vec<Shape>>`，缓存构建时把 `Shape::Path` 预离散成
  `Arc<Mesh>`（命中时 clone 只增引用计数，避免逐帧深拷贝 `Vec<Pos2>`），缓存 key 增加
  `pixels_per_point`；`Shape::Text` 保持原样不预烘焙 UV。
- 验证：`cargo test --workspace` 全过（18 个测试目标 ok，cv-scene 8/8、cv-app 17/17、
  cv-flatten 16/16、cv-render 14/14 等）；`cargo check -p cv-app --target x86_64-unknown-linux-gnu`
  通过；
  `cd vendor-engine && go test ./...` 11 个包全过（含金标渲染）；`docs/haochen-test/check_HAOCHEN-TEST.py`
  通过；提交 `9556bbf b2eb92a f41fb57 14da0a7 074ec53 c0d1809` 已推送 `origin/main`。

### P2 续（2026-12-26，U4/U6/M5/M2/M4）
- U4 截断提示：`draw_fills` 返回截断标记；`FrameCache` 记录 `fills_truncated` /
  `points_truncated`，状态栏黄色提示「部分填充/点显示已截断（放大查看细节）」。
- U6 字体失败提示：`setup_cjk_font` 返回是否加载成功，失败时状态栏提示
  「未找到系统中文字体，中文可能显示异常」。
- M5 高亮上限文案：搜索计数 `cur/total` 在 `total > 200` 时悬停说明
  「每帧最多高亮视口内前 200 个命中」。
- M2 临时目录：场景临时目录名改为 `cadview-<pid>-<纳秒>`，避免可预测共享路径。
- M4 打包门禁：`scripts/package.ps1` 增加体积断言（解压 ≤35 MB、zip ≤20 MB），
  并把 cv-cli 临时放入包目录用包内 `gocad.exe` + `engine.json` 跑
  `cv-cli verify arc_2004.dwg` 冒烟；实测通过（解压 11.59 MB、zip 5.21 MB，冒烟退出码 0）。
- 验证：`cargo test --workspace` 全过无警告；Linux 交叉 `cargo check` 通过；
  `scripts/package.ps1` 实测打包+冒烟通过。
- 提交：`a5545f1 b03d1f0` 已推送（pushed `b03d1f0`）；P2 续改动见后续提交 `b04ed6d`。

### P2 续 2（2026-12-26，H2 第二步强类型解析）
- `cv-scene` 去掉 `serde_json::Value` 树：实体/行级解析改为强类型结构体
  （`LineProbe` / `MetaLine` / `BlockdefLine` / `LayoutLine` / `RawEntity` / `RawDefLine`），
  配合宽松字段类型（`LooseF64` / `LooseBool` / `LooseI64` / `LooseStr` / `OptU64` / `OptNum` /
  `Arr2Field` / `ScaleRaw` / `ColorRaw` / `PtsRaw` / `NumVec` / `HandleRaw`）保持旧容错语义；
  `parse_scene_reader` 改为 `BufReader::lines()` 逐行流式解析。
- 保留语义：未知行/未知实体 kind 跳过、`skipped_*` 报错、arr2 三类错误文案、`scale` 共享键
  （insert 数组 / hatch 数字）、clip/pts 过滤、颜色越界/负数、linetype 过滤、`h→height` 回退、
  blockdef/layout 内实体出错跳过。
- 测试：新增 `parses_typed_shared_scale_and_tolerance`（cv-scene 9/9）；`cargo test --workspace`
  全过；`cv-cli verify` 57 个内置 testdata + K1 / t3 两个真实样本全部 `ok`
  （K1 19528 实体/18444 文本，t3 42614 实体/61092 文本）；Linux 交叉 `cargo check` 通过；
  `scripts/package.ps1` 重新打包+冒烟通过（11.63 MB / 5.22 MB）。

### P2 收尾（2026-12-26，M6/M3/L4/L6/U3）
- **M6 单实例管道**：管道名在会话 ID 后追加 16 位随机后缀，token 文件写入 `nonce\n后缀`
  两行（旧单行文件向后兼容）；新增 `token_file_parsing_supports_new_and_legacy_format`
  与 `pipe_name_contains_random_suffix` 两个单测。
- **M3 文件关联批处理**：注册时备份、取消时还原改由 PowerShell 读写注册表默认值，
  避免含空格/引号/`&` 的命令串被 cmd 二次解析；实测目录名含 `&`、值含
  `"C:\Program Files\AutoCAD & Co\acad.exe" "%1"` 的备份与还原结果完全一致。
- **L4 版本文案归口**：`AC1032_YEARS` 成为代码内唯一年份来源（版本标签与关于页共用），
  注释提示同步 README 与使用说明。
- **U3 帮助说明**：关于页补充「文字最大绘制 400 px（超大字号封顶）」。
- **L6 记录脱敏**：`docs/haochen-test/verify-20261224.json` 的 `file` 字段改为文件名，
  去除本机绝对路径；`check_HAOCHEN-TEST.py` 仍通过。
- 验证：`cargo test --workspace` 全过（cv-app 19 项）；Linux 交叉 check 通过；
  `scripts/package.ps1` 重新打包+冒烟通过（11.63 MB / 5.23 MB）。

### P2 低优先收尾（2026-12-26，L3/U5）
- **L3**：`FlatPolyline.linetype` 由 `Option<String>` 改为 `Option<Arc<str>>`，
  在 `emit_geometry` 每个实体只分配/转换一次线型名，逐折线（含 HATCH 多段、通用多段）
  改为克隆 `Arc`；绘制侧 `as_deref()` 语义不变。
- **U5**：选中图层标签与信息面板 DWG 版本号去掉每帧多余 `clone()`。
- 验证：`cargo test --workspace` 全过（cv-app 19、cv-flatten 9）；Linux 交叉 check 通过。

### 交互修复（2026-12-26，选中/框选/标亮）
- **选不中修复**：大图惰性块几何（estimated>40 万）此前不参与拾取，点击块内线条无响应；
  `pick_candidates` 现把点击点逆变换到块本地坐标系，在本地缓存做同样命中测试，
  本地距离按实例最小缩放折算回世界距离；新增 `picks_lazy_block_geometry` 回归测试
  （T3_NDJSON 指向真实样本，验证点击拾取与框选都能命中惰性折线）。
- **左键拖拽改框选实体**：原左键拖拽为框选缩放，且 egui 在微小拖动后不触发 clicked()，
  手抖会丢点击；现左键拖拽=框选实体（世界包围盒相交，含惰性块，截断 500），
  Shift+拖拽保留框选缩放，<6px 微拖在 drag_stopped 补做点击拾取。
- **多选**：`TabState.selected` 由单值改 `Vec<Selection>`；点击/重叠菜单=单选，
  框选=多选；悬浮工具条与图层命令（隐藏/仅显示/灰显并标亮）作用于所有选中对象涉及的图层。
- **标亮重构**：新增 `highlighted_layers` 位图，灰显模式下标亮层实时取 `highlight_color`，
  换色立即生效；「清除标亮」清空标亮位图并退出灰显；图层面板新增莫兰迪色系 6 色预置。
- **选中高亮美化**：折线改柔和光晕+清晰描边，点改圆环+十字，外框改圆角细描边+四角标记，
  标签改深色半透明圆角底+白字；惰性块选择同样可高亮（经实例变换）。
- 验证：`cargo test --workspace` 68 项全过（含惰性拾取回归）；`cargo fmt --check` 通过；
  Linux 交叉 check 通过；`scripts/package.ps1` 重新打包+冒烟通过（11.65 MB / 5.24 MB）。

### 交互深化（2026-12-26，AutoCAD 风格选择/图层状态/字体）
- **框选改为 AutoCAD 语义**：左→右=窗口选择（蓝框，仅选中完全在框内的对象），
  右→左=交叉选择（绿框，相交即选中）；`pick_marquee` 增加 `MarqueeMode`（Window/Crossing），
  用 `bbox_contained`/`bbox_intersects` 判定；惰性块同样按模式过滤。
- **选中高亮改为 AutoCAD 风格**：去掉外包框与标签，实体以虚线呈现 + 蓝色夹点（顶点/中点）；
  点用虚线十字+夹点，文字用插入点夹点+虚线基线与高度；SELECTION_COLOR 改 AutoCAD 蓝。
- **重叠选择菜单悬停预览**：拾取菜单项悬停时画布上对应实体即时高亮切换（`pick_hover`）。
- **灰显与标亮解耦**：灰显=独立模式（未标亮层按灰色），标亮=按层设显示色（每层可不同色）；
  线型/线宽覆盖新增（9 线型 + 9 线宽）；标亮图层重画置顶；左侧窗格新增“已调整图层”摘要；
  新增图层状态预设保存/加载（data/layer-presets.json，按图层名跨文件复用）。
- **字体库扩充**：预设 sans/mono/cjk 三类字体（Windows/Linux/macOS 路径），
  Proportional=[sans,内置,cjk]、Monospace=[mono,内置,cjk]；SHX/simplex/txt 等工程字体按等宽渲染，
  CJK 字形自动回退到 cjk 字体。
- 验证：`cargo test --workspace` 68 项全过（含惰性拾取/框选回归）；`cargo fmt --check` 通过；
  Linux 交叉 check 通过；`scripts/package.ps1` 重新打包+冒烟通过（11.73 MB / 5.27 MB）。

## 回滚

本记录是新增测试留档，不影响程序数据；回滚命令如下（已在临时副本上实跑验证）：

```bash
# 还原记录正文到初版快照
cp docs/haochen-test/archive/record-20261224-1200.md docs/haochen-test/record.md
# 如需彻底移除本次测试记录（保留仓库代码不受影响）
rm -rf docs/haochen-test
```

## 验收

```bash
python docs/haochen-test/check_HAOCHEN-TEST.py
```

退出码：0 = 过；1 = 破；2 = 未查。期望输出：`过：4/4 样本 ok...`。

## 归口

- 通用支持说明与导出 T3 步骤：`docs/tianzheng-haochen.md`（不在本记录复制规则）。
- 本主题唯一权威测试记录：本文件（topic `HAOCHEN-TEST`）。

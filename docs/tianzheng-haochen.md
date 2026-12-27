# 天正与浩辰图纸支持说明

## 现状

| 图纸类型 | 支持情况 |
| --- | --- |
| 普通 DWG / DXF（含浩辰 CAD 保存的图） | 直接打开，模型空间实体正常显示 |
| 含天正对象（`TCH_*` / `TDb*` / `TArch`）的 DWG | 检测到后状态栏黄色提示；若保存了**代理图形**（PROXYGRAPHICS），按只读预览显示；否则请导出 T3 或 DXF |
| 天正 / 浩辰 导出为 T3 的 DWG/DXF | 所有对象已炸成标准实体，正常显示、测量、搜索、导出 |
| 浩辰垂直产品（建筑/机械等）的自定义对象 | 与天正同理：有代理图形则只读显示，否则请在浩辰中导出为标准 DWG/DXF 或炸开对象 |

## 实测样本

- 用户提供的浩辰保存总图 `2023610-R#-XBGF.dwg`（AC1018，23.8 MB，95,550 实体，2,515 图层，
  5 个图框）：`kurisucli verify` 判定 ok，能够正常渲染；CLASSES 段含
  `TCH_DBCONFIG / TCH_GROUPIDCONFIG`（天正配置类）与 AEC 跟踪类名，实体均为标准图元。
  多图框分散在不同坐标区，程序初始按图元最多的主图框取景，其余图框可在信息面板点击跳转。

## 程序里能看到的诊断信息

- 右侧「信息面板」：实体总数下方会显示「天正/代理」数量，以及
  「第三方类名（CLASSES）」列表（从 DWG CLASSES 段读出的 `TCH_*`、`TDb*`、`GCAD*`
  等类名），方便判断这张图用了哪些自定义对象。
- 状态栏：
  - 检测到天正类对象：`含天正对象，请导 T3 或 DXF`
  - 有代理对象但没带代理图形：`含代理对象但未保存代理图形，请导 T3 或 DXF`
- `kurisucli verify` 的 `by_kind` 里能看到 `proxy` / `proxy_empty` / `proxy_entities` /
  `proxy_rendered` / `tch_classes` 统计。

## 兼容性补齐记录（2026-12-25）

- 4 个浩辰样本复验：`skipped_other` 已全部定位并处理——`WIPEOUT` 按裁剪/图像边界输出闭合折线，
  `MULTILEADER` 输出引线折线与文字，`BLOCK / ENDBLK` 属于块结构标记不计入实体总数。
  复验结果 4/4 `ok`，`skipped=0`，`serialized + skipped = entities`。
- 图纸空间布局：侧车按 `LAYOUT` 对象导出布局名称与图纸空间块内容（DXF 按 `*Paper_Space` 块兜底，
  pre-R13 按 `PspaceSpace` 存档），主程序在底部「模型 / 布局」标签切换。
- 代理图形：`pxSubentColor` 的 ACI 索引色按调色板还原为 RGB；状态栏区分
  「代理图形可显示」与「含代理对象但未保存代理图形」。

## 块参照裁切（XCLIP）与图层状态（2026-12-25）

- **XCLIP 块参照裁切**：浩辰/天正图纸大量使用块参照空间裁剪（`ACAD_FILTER` 扩展字典 →
  `SPATIAL` → `SPATIAL_FILTER` 对象）。`kurisuengine.exe` 现在按 LibreDWG dwg2.spec 解码
  `SPATIAL_FILTER`，从扩展字典图关联到 INSERT，并在场景 NDJSON 的 `insert` 行输出
  `clip` 世界坐标裁剪多边形；侧车渲染（PNG/SVG/PDF）、图框检测和主程序交互渲染
  （含惰性块实例缓存）都会把块内几何/文字裁剪到该多边形内。铺装填充块不再溢出到
  建筑、道路等非铺装区域。
- **图层开关/冻结/打印标志**：`LAYER` 记录 R2000+ 的 `flag0` 位包（frozen / off /
  frozen_in_new / locked / plotflag）此前未解析，所有图层都被当成可见；现在按位解析并
  在场景 `layer` 行输出 `off`/`frozen`/`plot`，主程序初始按 `!frozen && !off` 显示，
  侧车渲染跳过关闭/冻结图层；DXF 负颜色索引同样识别为 off。
- **块内 0 层/ByBlock 继承**：块内 0 层实体继承 INSERT 所在图层，显式颜色缺省时继承
  INSERT 的 ByBlock 颜色；INSERT 所在图层隐藏时整棵块子树跳过。主程序展平（普通与
  惰性块缓存）和 Go 侧车渲染统一按该规则处理。
- **矢量展开预算**：侧车矢量/PDF 展开预算由 2,000,000 提升到 8,000,000 实体，避免
  块实例很多的大图（如 K1K1 铺装整合版，完整展开约 313 万图元）后半模型空间被静默截断。
- **参考实现**：LibreDWG `src/dwg2.spec` 的 `DWG_OBJECT (SPATIAL_FILTER)`、
  `DWG_TABLE (LAYER)` 与 `COMMON_TABLE_FLAGS` 定义。

## 代理图形（Proxy Graphics）是怎么显示的

天正/浩辰保存图纸时若开启「保存代理图形」，DWG 的自定义对象里会带一段
ODA 规范第 29 章的图形分块流（直线/多段线/圆/圆弧/文字等）。
`kurisuengine.exe` 会把它解码成普通图元，按对象所在图层显示（带真彩覆盖色），
但这份预览**不能编辑、文字不一定可搜索**；需要精确内容请导出 T3。

## 怎么导出 T3

- **天正**：打开图纸，在「文件布图」菜单里选「图形导出」或「整图导出」，
  格式选 **T3**（同时可选 DWG 或 DXF）；也可用天正自带批量导出工具。
- **浩辰**：另存为时选 AutoCAD 标准 DWG/DXF（高版本），或对自定义对象执行
  「分解 / 输出为 AutoCAD 格式」；浩辰建筑等产品菜单里也有导出标准图的入口。
- 导出后把新文件拖进 KURISUcad 即可正常查看、测量、搜索、导出 PDF。

## 社区可借鉴方案（MIT）

- [daugf2527/maiyulao-cad](https://github.com/daugf2527/maiyulao-cad)：
  `rust/cadpeek_rs/src/domains/tarch.rs` / `tarch_binary.rs` 对 `TCH_*` 二进制对象做了
  局部兜底解码（轴网/墙/门窗/柱/标高/文字/标注），MIT 许可；
  后续若真实天正样本证明代理图形不够用，可移植其解码逻辑。
- [hwdemtv/tianzheng-dwg-parse](https://github.com/hwdemtv/tianzheng-dwg-parse)：
  基于 AutoCAD `accoreconsole` 转 DXF + ezdxf 的解析技能。
- [rusiye/cad-to-t3](https://github.com/rusiye/cad-to-t3)：TCH 转 T3 的转换前后检查脚本。
- [CHMOSE023/MiniCAD](https://github.com/CHMOSE023/MiniCAD)（MIT，193★）：C++ 实现，含较完整的
  `TCH_*` 原生对象解码（`src/Import/Tch*.h`：墙/门窗/柱/楼梯/尺寸/表格/符号/给排水/暖通等）
  以及代理图形解码（`src/Import/ProxyGraphics.h`），可作为后续移植的主要参考。
- [XiaoGuai23/cad-operations-skill](https://github.com/XiaoGuai23/cad-operations-skill)：
  其 `hvac/tianzheng_proxy.py` 是 `ACAD_PROXY_ENTITY` 私有位流分析与重建的 Python 参考（针对 PROXYGRAPHICS=0）。
- 本次收集到的真实样本（Yzm889/TianZheng-ai-plugin 的验收 DWG 含 `TCH_AXIS_LABEL / TCH_WALL / TCH_DIMENSION2` 等 CLASSES 类名但实体已为标准图元；CadButEaas 的 `报告厅5.dxf` 是 T3 风格中文建筑图）已纳入社区样本回归，见 `docs/community-samples-verify-20261222.json`。


## 图案填充（HATCH，2026-12-26）

- 非实心图案填充不再只描边界：侧车场景 JSON 输出 `deflines`（角度/原点/偏移/划线表），
  主程序展平与侧车 PNG/SVG/PDF 导出都按真实图案定义线生成多族平行划线、实段/空段/点划线，
  按偶奇规则（含内孔）裁剪到边界环内，并随块变换一起缩放旋转。
- DXF 组码 52/53 角度读取转弧度、写出转回角度（与 DWG 位流及渐变角度口径一致），
  并修复 DXF 图案定义线尾部重复追加一条的问题。
- 极端密集的病态图案（扫描线数 × 边界顶点数超过 50,000,000 预算）跳过该定义线族，
  避免加载/导出卡顿。

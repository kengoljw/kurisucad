<p align="center">
  <img src="docs/img/icon.png" alt="KURISUcad 图标：粉青渐变圆角方块 + 白色 Constantia 斜体 A 与右下角 CAD（与 KURISUpdf 同系列）" height="108">
</p>

<h1 align="center">KURISUcad</h1>

<p align="center"><strong>图纸打开就看，尺寸量得准，绿色一个文件夹带走。</strong></p>

**功能总览**：Windows 10/11 上的 DWG/DXF 看图与测量小工具。免安装、免登录、不联网，解压一个文件夹就能用。

- **看**：DWG R9–R2018+ 与 DXF（ASCII / 二进制）直接打开；线、弧、多段线、文字、块引用、实体与**图案填充**按图层颜色绘制；模型空间与布局、多标签、图层开关/独显/灰显标亮。
- **量**：距离、连续长度、面积周长、三点角度、三点半径直径，端点自动吸附，标注留在画布上。
- **找与导出**：文字查找高亮跳转；当前视图或框选窗口导出 PNG/PDF，整图 PNG/SVG/PDF，按图框拆多页 PDF。
- **工程化**：侧车 `gocad.exe` 负责解析/渲染，主程序 `cadview.exe` 负责界面；`cv-cli verify` 无界面批量校验；`scripts/package.ps1` 一键打包并带冒烟与体积门禁。

<p align="center">
  <a href="https://github.com/kengoljw/kurisucad/releases/latest"><img src="https://img.shields.io/github/v/release/kengoljw/kurisucad?label=stable" alt="stable release"></a>
  <a href="https://github.com/kengoljw/kurisucad/stargazers"><img src="https://img.shields.io/github/stars/kengoljw/kurisucad?style=flat&amp;label=Stars" alt="GitHub Stars"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue" alt="License: Apache-2.0"></a>
  <a href="https://github.com/kengoljw/kurisucad/releases/latest"><img src="https://img.shields.io/badge/Windows-10%2F11%20x64-blue" alt="Windows 10/11 x64"></a>
  <a href="https://github.com/kengoljw/kurisucad/releases/latest"><img src="https://img.shields.io/badge/%E7%BB%BF%E8%89%B2%E7%89%88-%E5%85%8D%E5%AE%89%E8%A3%85-brightgreen" alt="绿色版，免安装"></a>
</p>

甲方发来一张 DWG，你只想先看看它长什么样：不用装 AutoCAD，不用登录账号，也不用把图纸传到谁的云上。

kurisucad 把这件事做成一个绿色文件夹。解压，双击 `cadview.exe`，图纸就开了：模型空间里的线、弧、多段线、文字、块引用、实心填充按图层颜色画出来；滚轮以光标为中心缩放，左键拖个框直接放大到那块；关掉某个图层，那一层的实体立刻消失；拿不准的距离，点两下鼠标，端点自动吸附，旁边显示距离、ΔX、ΔY 和角度。

<p align="center">
  <a href="docs/img/plan-light.png"><img src="docs/img/plan-light.png" width="900" alt="在 KURISUcad 里打开一张 DWG 图纸"></a>
</p>

<p align="center"><sub>浅栗色主题：左侧图层、中央模型空间、右侧图纸信息；尺寸线、填充、块引用和文字按图层颜色显示。</sub></p>

## 打开就能看

DWG R9–R2018+（AC1004–AC1032）和 DXF（ASCII / 二进制）都能直接打开。AutoCAD 2018 引入 AC1032 后未再更换 DWG 格式，2019–2027+ 的存盘同为 AC1032，所以能一路开到 2027；若将来出现 AC1033+ 新格式，会明确提示「版本高于当前支持」而不是报损坏。解析交给随包的 `gocad.exe` 侧车，界面用 Rust + egui 写、绘制走 glow（OpenGL）后端，几何离散在 CPU（逐帧只做投影与剔除），不依赖 WebView2，也不依赖 VC 运行库。

加载时一次把块引用、块属性、文字都展开成世界坐标：之后每帧只做投影和剔除，大坐标（测量坐标 x≈3.5e6 那种）先减锚点在 f64 里算完再转 f32，不会抖。圆、椭圆、带凸度的多段线按约 64 段离散；线型统一细线，亮背景上过亮的颜色自动压暗，深色主题下黑线转浅栗白。

## 量出来的数，是算出来的

测量与标注支持五种测量工具和文字标注：距离（`M`，两点）、连续长度（`L`，折线总长）、面积/周长（`A`，多边形）、角度（`G`，三点、中间点为顶点）、半径/直径（`R`，三点定圆，同时给出周长和面积）以及文字标注（`T`）。光标在 10 像素内自动吸附端点、线段中点和最近点并画出方框标记，橡皮筋虚线实时跟随；距离、角度、半径测量在点数足够后自动落盘为画布标注，面积/折线双击完成、右键退一点。所有测量结果和文字标注保留在画布上，可随时「清除全部标注」，状态栏也显示最近一次结果。

状态栏一直显示光标的世界坐标、视图中心和缩放比例，量完不用再切窗口。

## 图层、查找、导出

左侧图层面板可拖动右边缘调整宽度（自动记住），勾选开关图层，也可以「全部开 / 全部关」；双击图层名独显该层，再双击恢复。在画布上单击对象即可选中：选中对象以亮橙色描边、节点标记、外框和“已选…”标签高亮显示，并在对象旁弹出悬浮工具条，可直接「隐藏此层 / 仅显示 / 灰显并标亮 / 清除选择」；同一位置有多个重叠对象时弹出选择菜单，列出类型、图层、句柄和特征摘要供点选。画布右键菜单也可执行这些图层操作。每层色块可单独指定显示颜色；点「灰显」进入标准式样，把不需要的图层统一灰显，只让标亮图层按指定标亮色显示；「清除标亮」一键恢复原色。右侧信息面板列出版本、单位、实体总数、按类型统计（含未绘制的 `skipped_*` 类型，方便判断还原度），并分列实体总数 / 已画 / 跳过数量；存在跳过实体时状态栏常驻黄色提示、天正/代理计数与图框清单；**点击图框名可跳到该图框**，多图框图纸加载时自动按图元最多的主图框取景。图层名与文字支持 GBK 码页解码。

工具栏查找框输入文字，命中文字高亮并显示 `n/m`，上一个/下一个跳到对应位置。导出有多条路：「导出当前视图 PNG」截取所见画面；**导出当前视图/窗口 PDF** 可导出当前视图或到画布上拖动框选一个窗口，对话框里预设 A0–A4 标准图幅（横/纵向）和 1:1～1:5000 标准比例尺，实时显示窗口出图尺寸并判断是否超出图幅，提供「自动匹配图幅与比例」辅助和一键导出；整图 PNG / SVG / PDF 以及按图框切成多页并带书签的「拆图 PDF」走侧车渲染。当前处于图纸空间布局时，PNG/SVG/PDF 导出/打印自动作用于当前布局（包含视口内投影的模型空间内容），布局文件名自动带布局名；「拆图 PDF」按模型空间图框多页输出。打开、关闭标签页和重载等常用操作在「文件」菜单、标签右键和画布右键里都能找到。

## 绿色版，一个文件夹

发布包只有两个可执行文件：`cadview.exe`（约 6.1 MB）和 `gocad.exe`（约 5.4 MB），zip 约 5.2 MB，解压后约 11.6 MB。

- 不写注册表，不要管理员，不联网，不做自动更新
- 静态链接 C 运行库，目标机不用装 VC++ Redist
- 只读 U 盘 / 只读目录也能跑：配置和日志自动改写到 `%TEMP%\cadview-<pid>`，退出清理
- 正常情况用程序目录下 `data\`：`cadview.toml`（主题、面板开关、窗口尺寸）、`recent.txt`（最近 10 个文件）、`logs\cadview-YYYYMMDD.log`
- 单实例命名管道 `\\.\pipe\cadview-<会话ID>-<随机后缀>`：再点一次图纸，文件交给已开的窗口，不弹第二个；后缀与握手随机数写在用户目录的 token 文件里（旧版无后缀管道仍可连接）
- 随包附带 `注册文件关联.bat` / `取消文件关联.bat`（只写当前用户 HKCU），不运行就不会动注册表

## 深色也好看

<p align="center">
  <img src="docs/img/plan-dark.png" width="900" alt="深栗色主题下的同一张图纸">
</p>

浅栗色和深栗色两套主题沿用自 [kurisupdf](https://github.com/kengoljw/kurisupdf)：自绘标题栏 `KURISUcad — 文件名`、矢量图标工具栏、可调侧栏和状态栏，界面代码里不出现硬编码色值。

## 引擎是 go-cad 侧车

DWG/DXF 解码没有重写，用的是 Apache-2.0 的 [unitedrhino/go-cad](https://github.com/unitedrhino/go-cad)，锁定在 commit `37ad047`，源码以 `vendor-engine/` 形式随仓库，`cmd/cadscene` 是我们自己加的约 500 行 Go 输出场景 NDJSON。`engine.json` 记录锁定的 commit 和 schema，启动时校验，不匹配会在「关于」窗口和日志里报出来。

侧车协议写死：参数直接 argv，路径只收绝对路径；stdout 只放数据，错误和日志走 stderr 一行一个 JSON；退出码 `0` 成功 / `2` 参数错 / `3` 不支持 / `4` 解析失败 / `5` 空图 / `6` 写盘失败；主进程默认 120 秒超时并杀进程树。

铁律是**不许静默空图**：侧车退出 0 但实体数为 0 也算失败。`cv-cli verify` 把每张图分类成 `ok / empty_silent / empty / parse_failed / unsupported / timeout / engine_missing`，并输出 JSON 报告——内置 57 张 go-cad testdata 全部 `ok`，另外一张真实的浩辰/天正相关总图样本 `2023610-R#-XBGF.dwg`（AC1018，23.8 MB，95,550 实体，2,515 图层，5 个图框，含 `TCH_DBCONFIG / TCH_GROUPIDCONFIG` 类名）也能正常打开、按主图框取景并显示；从工作目录收集的 13 个真实项目样本也全部解析成功（含 39 MB、17,627 实体的 DXF，约 5.6 秒），记录在 [`docs/P1-verify-20261221.json`](docs/P1-verify-20261221.json)；从 GitHub 收集的 44 个社区样本（覆盖 AC1014–AC1032、CC0/公开教学图、含天正 CLASSES 类名的 DWG 与 T3 风格中文建筑 DXF）也全部解析成功，记录在 [`docs/community-samples-verify-20261222.json`](docs/community-samples-verify-20261222.json)。

## 出了事，它会说在哪

状态栏用中文说明：`这张图纸解析失败，可能加密或损坏`、`这张图纸没有可显示的实体`、`不支持这个文件类型或版本`。检测到类名以 `TCH` 开头的对象，状态栏显示黄色提示「含天正对象，请导 T3 或 DXF」。

「关于」窗口（工具栏 `?`）显示应用版本、侧车自检结果（engine / commit / schema / 支持版本）、数据目录和许可。日志在 `data\logs\cadview-YYYYMMDD.log`，启动、解析成功/失败、导出、切主题、首帧耗时都会记一行——本机 debug 版首帧约 360 ms。

## 支持什么，不支持什么

| 格式 | 状态 |
| --- | --- |
| DWG R9–R2018+（AC1004–AC1032；2018–2027+ 同格式） | 支持，模型空间；支持块参照 XCLIP 裁剪、图层开关/冻结状态 |
| DXF ASCII / 二进制 | 支持，模型空间 |
| 天正 TCH / 浩辰等第三方自定义对象 | 检测并提示；带代理图形时按只读预览显示，否则请导 T3 或 DXF（详见 [天正与浩辰支持说明](docs/tianzheng-haochen.md)） |
| 加密或损坏图纸 | 给出明确失败文案，不显示空窗口 |
| DWF / DGN / RVT / SKP | 不支持 |
| STEP / STL / GLB 等三维 | v1 不做 |
| 图纸空间 / 布局 | 支持；底部「模型 / 布局」标签切换，布局图元按图纸空间坐标显示，视口内投影显示模型空间内容 |

二维实体覆盖：`line / polyline（含凸度）/ arc / circle / ellipse / spline / point / text / mtext / insert / solid / hatch`（实心填充用 lyon 三角化上色，图案填充按 DWG/DXF 图案定义线绘制多族平行划线、划线/点序列，偶奇规则裁剪到边界环内）、`dimension`（优先展开匿名块）、`mline`、`leader`、`multileader`（引线与文字）、`wipeout`（遮罩边界）、`viewport`（视口框 + 视口内模型投影）、`attrib`。仍会跳过的主要是无边界路径的图案填充、`ray / xline` 和未知动态类；极端密集的病态图案（扫描线数×边界顶点数超预算）会跳过该族以免界面卡顿。

## 模型空间与图纸空间布局

有图纸空间内容的图纸会在左侧图层面板底部出现「模型 / 布局」标签栏（宽度与图层面板一致），点一下就在模型空间和各个布局（Layout）之间切换；面板收窄或布局名较多放不下时，自动收进下拉菜单点选。每个布局单独展平和取景，互不干扰；模型空间为空、只有布局内容的图纸打开时会直接进入第一个布局。布局里的视口按视口的视图中心和视图高度，把模型空间内容投影并裁剪到视口框内显示（大图块实例同样按需展开），布局本身和视口框照常按图层绘制。布局里的文字同样可以查找，测量、图层样式、缩放平移都照常使用；导出和打印当前布局时自动包含视口内模型内容。

## 多标签、常用命令与右键菜单

同一窗口可以同时打开多份图纸：打开对话框支持多选，拖入多个文件时各开一个标签页，再次打开同一个文件会切到已有标签。标签栏可点击切换，点 `×` 或中键关闭，右键提供「关闭当前 / 关闭其它 / 关闭全部 / 重新加载 / 复制文件路径」。每个标签独立保留视图位置与缩放、图层开关、查找和测量状态；解析在后台进行，切到别的标签也不会丢结果。

工具栏提供纯图标菜单按钮（文件 / 视图 / 工具 / 导出 / 帮助 / 最近，悬停显示文字提示）和常用图标按钮。画布右键菜单汇总选中对象图层操作、手型、距离/折线/面积/角度/半径测量、文字标注、清除标注、适应窗口、放大缩小、全屏、图层面板、信息面板、主题切换、查找、复制光标坐标、打开/重新加载/关闭标签以及导出。标题栏右键有窗口菜单（还原/最大化、最小化、全屏、关闭）。帮助窗口内容可滚动，提供右上角关闭按钮和底部「关闭」按钮，按 Esc 或再次按 F1 也能关闭。

## 快捷键

| 操作 | 方式 |
| --- | --- |
| 打开 | `Ctrl+O`（可多选）/ 工具栏「打开」/ 拖入文件 / 命令行参数 |
| 新建空白标签页 | `Ctrl+N` / 菜单「文件」 |
| 关闭当前标签页 | `Ctrl+W` / 标签 `×` / 标签右键 / 中键 |
| 切换标签页 | `Ctrl+Tab` / `Ctrl+Shift+Tab` / 点击标签 |
| 重新加载当前图纸 | `F5` / 标签右键 / 菜单「文件」 |
| 平移 | 中键拖动 / 空格+左键 / 右键拖动 / 方向键 / `H` 手型工具（开启后左键拖动平移） |
| 缩放 | 滚轮（以光标为中心） / `+` `-` / `Ctrl+=` `Ctrl+-` / 左键拖拽框选（手型工具开启时不框选） |
| 适应全图 | 双击画布 / `F` / `Home` / 工具栏「适应窗口」 |
| 测量距离 / 折线长度 / 面积周长 | `M` / `L` / `A` |
| 三点角度 / 三点半径直径 | `G` / `R` |
| 文字标注 | `T` |
| 选中对象 / 图层快捷操作 | 画布单击对象，图层面板顶部或画布右键菜单 |
| 取消测量、清除选择或关闭帮助 | `Esc` |
| 查找 | `Ctrl+F`，`F3` 下一个 / `Shift+F3` 上一个 |
| 全屏 | `F11`，`Esc` 退出 |
| 复制光标坐标 | 画布右键菜单 |
| 帮助与关于（开/关） | `F1` / 工具栏 `?` |

## 天正与浩辰

普通 DWG/DXF（包括浩辰 CAD 保存的图）直接支持。天正对象（`TCH_*` / `TDb*`）和浩辰垂直产品的自定义对象是 ARX 私有对象：保存时带了**代理图形**（PROXYGRAPHICS）的，侧车会解码代理图形流按只读预览显示；没带的，状态栏会提示「含天正对象，请导 T3 或 DXF」。右侧信息面板会列出 DWG CLASSES 段里的第三方类名和代理对象数量，方便判断。导出 T3 的步骤与可借鉴的 MIT 社区实现见 [docs/tianzheng-haochen.md](docs/tianzheng-haochen.md)。

## 下载

前往 [Releases](https://github.com/kengoljw/kurisucad/releases/latest) 下载 `cadview-v0.4.0-win64.zip`，解压到任意目录，双击 `cadview.exe`。不需要安装；需要 Windows 10 / 11（64 位）。

## 从源码构建

需要 Rust（stable，MSVC 工具链）和 Go 1.25+：

```bash
# 侧车（纯静态，只依赖 kernel32.dll）
cd vendor-engine
CGO_ENABLED=0 GOOS=windows GOARCH=amd64 go build -trimpath -ldflags "-s -w" -o ../gocad.exe ./cmd/cadscene/

# 主程序（release，静态 CRT）
cargo build --release -p cv-app --bin cadview

# 一键打包到 dist\cadview-v0.4.0-win64.zip
powershell -ExecutionPolicy Bypass -File scripts\package.ps1
```

仓库结构：`crates/` 下 9 个 Rust crate（`cv-core` 数据模型、`cv-scene` NDJSON 解析、`cv-engine` 侧车调度、`cv-render` 几何离散、`cv-flatten` 展平、`cv-measure` 测量、`cv-search` 查找、`cv-app` 界面、`cv-cli` 无界面验证），`vendor-engine/` 是 go-cad 子树加 `cmd/cadscene`，`packaging/` 是使用说明、第三方声明和文件关联脚本。

## 许可

本仓库代码以 [Apache-2.0](LICENSE) 发布。第三方组件：go-cad（Apache-2.0，`vendor-engine/LICENSE`）、Rust 依赖（MIT / Apache-2.0）、界面图标路径取自 Tabler Icons / Lucide / Phosphor Icons（许可全文在 `packaging/LICENSES/`）。完整声明见 [`packaging/THIRD_PARTY_NOTICES.txt`](packaging/THIRD_PARTY_NOTICES.txt)，使用说明见 [`packaging/使用说明.txt`](packaging/使用说明.txt)。

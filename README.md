<p align="center">
  <img src="docs/img/icon.png" alt="KURISUcad 图标：粉青渐变圆角方块 + 白色 Constantia 斜体 A 与右下角 CAD（与 KURISUpdf 同系列）" height="108">
</p>

<h1 align="center">KURISUcad</h1>

<p align="center"><strong>图纸打开就看，尺寸量得准，绿色一个文件夹带走。</strong></p>

<p align="center">
  <a href="https://github.com/kengoljw/kurisucad/releases/latest"><img src="https://img.shields.io/github/v/release/kengoljw/kurisucad?label=stable" alt="stable release"></a>
  <a href="https://github.com/kengoljw/kurisucad/actions/workflows/ci.yml"><img src="https://github.com/kengoljw/kurisucad/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/kengoljw/kurisucad/stargazers"><img src="https://img.shields.io/github/stars/kengoljw/kurisucad?style=flat&amp;label=Stars" alt="GitHub Stars"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue" alt="License: Apache-2.0"></a>
  <a href="https://github.com/kengoljw/kurisucad/releases/latest"><img src="https://img.shields.io/badge/Windows-10%2F11%20x64-blue" alt="Windows 10/11 x64"></a>
  <a href="https://github.com/kengoljw/kurisucad/releases/latest"><img src="https://img.shields.io/badge/%E7%BB%BF%E8%89%B2%E7%89%88-%E5%85%8D%E5%AE%89%E8%A3%85-brightgreen" alt="绿色版，免安装"></a>
</p>

甲方发来一张 DWG，你只想先看看它长什么样：不用装 AutoCAD，不用登录账号，也不用把图纸传到谁的云上。KURISUcad 把这件事做成一个绿色文件夹——解压，双击 `kurisucad.exe`，图纸就开了。

## 功能一览

- **打开就能看**：DWG R9–R2018+（AC1004–AC1032）与 DXF（ASCII / 二进制）直接打开；线、弧、多段线（含凸度）、圆、椭圆、样条、文字、块引用、属性、实体与**图案填充**按图层颜色绘制；模型空间与图纸空间布局、多标签页。SketchUp `.skp` 与三维网格（glTF / OBJ / STL / PLY）也直接打开。
- **量得准**：距离、连续长度、面积周长、三点角度、三点半径直径、文字标注；光标 10 像素内自动吸附端点 / 中点 / 最近点并画方框标记，橡皮筋虚线实时跟随，标注留在画布上。
- **找得到**：`Ctrl+F` 查找图内文字并高亮跳转（`n/m` 计数）；左侧图层面板支持开关、独显、灰显标亮、按层改色；右侧信息面板列出版本、单位、实体统计与跳过原因。
- **看得广**：SketchUp `.skp` 转二维线稿（顶 / 前 / 侧 / 轴测四种投影，菜单随时切换，沿用主界面同一套缩放平移与图层面板）；三维网格 `.gltf` / `.glb` / `.obj` / `.stl` / `.ply` 走独立 3D 线框查看器，轨道相机转着看，线框 / 点云 / 线框加点可切。
- **导得出**：当前视图或框选窗口导出 PNG / PDF（预设 A0–A4 图幅与标准比例尺），整图 PNG / SVG / PDF，按图框拆多页带书签的 PDF——图纸空间（布局）里的 A3 / A4 / A2 图框也能拆，首页附整图全览，书签取标题栏图号与图名。
- **跑得动**：绿色版两个 exe，不写注册表、不要管理员、不联网、不自动更新；只读 U 盘 / 只读目录也能跑；单实例，重复打开图纸交给已开的窗口。

## 截图

<p align="center">
  <a href="docs/img/plan-light.png"><img src="docs/img/plan-light.png" width="900" alt="在 KURISUcad 里打开一张 DWG 图纸（浅栗色主题）"></a>
</p>

<p align="center"><sub>浅栗色主题：左侧图层、中央模型空间、右侧图纸信息；尺寸线、填充、块引用和文字按图层颜色显示。</sub></p>

<p align="center">
  <a href="docs/img/plan-dark.png"><img src="docs/img/plan-dark.png" width="900" alt="深栗色主题下的同一张图纸"></a>
</p>

<p align="center"><sub>深栗色主题沿用自 <a href="https://github.com/kengoljw/kurisupdf">kurisupdf</a>，两套主题随时切换。</sub></p>

## 快速上手

| 操作 | 方式 |
| --- | --- |
| 打开图纸 | `Ctrl+O`（可多选）/ 拖入文件 / 命令行参数（DWG / DXF / SKP / GLTF / GLB / OBJ / STL / PLY） |
| 平移 | 中键拖动 / 空格+左键 / 右键拖动 / 方向键 / `H` 手型 |
| 缩放 | 滚轮（以光标为中心）/ `+` `-` / 左键拖框放大 |
| 适应全图 | 双击画布 / `F` / `Home` |
| 测量 | `M` 距离 · `L` 折线长度 · `A` 面积周长 · `G` 三点角度 · `R` 半径直径 · `T` 文字标注 |
| 查找 | `Ctrl+F`，`F3` 下一个 / `Shift+F3` 上一个 |
| 标签页 | `Ctrl+Tab` 切换 · `Ctrl+W` 关闭 · `F5` 重载 |
| 帮助 / 关于 | `F1` |

画布右键菜单汇总了选中对象的图层操作、各类测量、标注、适应窗口、主题切换、查找、复制坐标和导出；标题栏右键有窗口菜单（还原 / 最大化 / 最小化 / 全屏 / 关闭）。

## 支持的格式

| 格式 | 状态 |
| --- | --- |
| DWG R9–R2018+（AC1004–AC1032；2018 年后未再换格式，2019–2027+ 同格式） | 支持，模型空间与布局 |
| DXF ASCII / 二进制 | 支持 |
| SketchUp `.skp`（VFF，常见 SketchUp 2017–2025） | 支持，转二维线稿（顶 / 前 / 侧 / 轴测四种投影） |
| 三维网格 `.gltf` / `.glb` / `.obj` / `.stl` / `.ply` | 支持，3D 线框查看器（轨道相机，线框 / 点云） |
| 天正 TCH / 浩辰等第三方自定义对象 | 带代理图形时按只读预览显示，否则提示导出 T3 / DXF（见 [docs/tianzheng-haochen.md](docs/tianzheng-haochen.md)） |
| 加密或损坏图纸 | 给出明确失败文案，不显示空窗口 |
| DWF / DGN / RVT、Rhino `.3dm`、B-rep / 参数化 CAD（STEP / IGES / IFC） | 暂不支持，分阶段推进（见 [docs/ROADMAP.md](docs/ROADMAP.md)） |

## 下载

前往 [Releases](https://github.com/kengoljw/kurisucad/releases/latest) 下载 `kurisucad-v0.5.0-win64.zip`，解压到任意目录，双击 `kurisucad.exe`。发布包只有两个可执行文件（`kurisucad.exe` 约 7.6 MB + `kurisuengine.exe` 约 5.4 MB），zip 约 5.8 MB；不需要安装，Windows 10 / 11（64 位）即可。

## 从源码构建

需要 Rust（stable，MSVC 工具链）和 Go 1.25+：

```bash
# 侧车（纯静态，只依赖 kernel32.dll）
cd vendor-engine
CGO_ENABLED=0 GOOS=windows GOARCH=amd64 go build -trimpath -ldflags "-s -w" -o ../kurisuengine.exe ./cmd/cadscene/

# 主程序（release，静态 CRT）
cargo build --release -p kurisucad-app --bin kurisucad

# 一键打包到 dist\kurisucad-v0.5.0-win64.zip（含冒烟验证与体积门禁）
powershell -ExecutionPolicy Bypass -File scripts\package.ps1
```

仓库结构：`crates/` 下 11 个 Rust crate（`kurisucad-core` 数据模型、`kurisucad-scene` NDJSON 解析、`kurisucad-engine` 侧车调度、`kurisucad-render` 几何离散、`kurisucad-flatten` 展平、`kurisucad-measure` 测量、`kurisucad-search` 查找、`kurisucad-skp` SketchUp 线稿、`kurisucad-mesh` 三维网格、`kurisucad-app` 界面、`kurisucad-cli` 无界面验证），`vendor-engine/` 是 go-cad 子树加 `cmd/cadscene`，`packaging/` 是使用说明、第三方声明和文件关联脚本。

DWG/DXF 解码没有重写，用的是 Apache-2.0 的 [unitedrhino/go-cad](https://github.com/unitedrhino/go-cad)，锁定在 commit `37ad047`，`engine.json` 记录锁定的 commit 和 schema，启动时校验。侧车协议写死：参数直接 argv、路径只收绝对路径、stdout 只放数据、错误走 stderr 一行一个 JSON、退出码 `0/2/3/4/5/6` 分别对应成功 / 参数错 / 不支持 / 解析失败 / 空图 / 写盘失败。铁律是**不许静默空图**：`kurisucli verify` 把每张图分类成 `ok / empty_silent / empty / parse_failed / unsupported / timeout / engine_missing` 并输出 JSON 报告——内置 57 张 go-cad testdata 全部 `ok`，另有多组真实项目样本与社区样本的验证记录（见 [`docs/P1-verify-20261221.json`](docs/P1-verify-20261221.json)、[`docs/community-samples-verify-20261222.json`](docs/community-samples-verify-20261222.json)、[`docs/haochen-test/`](docs/haochen-test/)）。

## 许可

本仓库代码以 [Apache-2.0](LICENSE) 发布。第三方组件：go-cad（Apache-2.0，`vendor-engine/LICENSE`）、Rust 依赖（MIT / Apache-2.0）、界面图标路径取自 Tabler Icons / Lucide / Phosphor Icons（许可全文在 `packaging/LICENSES/`）。完整声明见 [`packaging/THIRD_PARTY_NOTICES.txt`](packaging/THIRD_PARTY_NOTICES.txt)，使用说明见 [`packaging/使用说明.txt`](packaging/使用说明.txt)。

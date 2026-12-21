# cadview（kurisucad）开发环境

绿色版 CAD 看图软件：Rust 主程序 + go-cad 侧车。上游文档见 `Y:\hermes\data\work\deliverables\cad-viewer-green-20261217\`。

## 环境（已就绪）

| 组件 | 版本 | 说明 |
| --- | --- | --- |
| Rust | rustc 1.99.1 stable-x86_64-pc-windows-msvc | 文档写 1.96.0，本机已更新 |
| Go | go1.27.3 windows/amd64 | 编侧车 |
| Git | 2.43.0 | — |
| 网络 | GitHub 可达 | go-cad HEAD = `37ad047`，与文档锁定 commit 一致 |

## 目标机兼容性（含 ThinkPad T450）

最终软件需在 T450（2015，Broadwell 平台，核显 Intel HD Graphics 5500）上可用。

**硬件事实**
- CPU：Broadwell-U（i5-5200U/5300U、i7-5600U），支持 SSE4.2/AVX2/FMA，不支持 AVX-512。
- 核显：HD 5500 —— **无 DX12 驱动、无 Vulkan 驱动**，仅支持 DX11.2 与 OpenGL 4.3。

**已落实的兼容配置（已编译验证）**
| 项 | 决策 | 验证 |
| --- | --- | --- |
| 渲染后端 | eframe 用 `glow`（OpenGL），弃用默认 `wgpu` | wgpu-hal 30 仅 dx12/vulkan/gles，无 dx11；T450 核显跑不了。glow 走 OpenGL 4.3，最稳。`cargo tree` 确认 wgpu 不在依赖树 |
| CRT | `+crt-static`（.cargo/config.toml） | cadview.exe 的 DLL 依赖无 msvcp/vcruntime/ucrtbase，仅系统 DLL + OPENGL32.dll，不依赖 VC Redist |
| CPU 指令集 | 默认 SSE2 baseline，不加 `target-cpu=native` | 默认 MSVC target 即 SSE2，T450 兼容；绝不在构建机开 native（会引入 AVX2/AVX-512 崩老机） |
| 侧车 | `CGO_ENABLED=0` 纯静态 | gocad.exe 仅依赖 kernel32.dll |
| 运行时 | egui 而非 Tauri | 不依赖 WebView2（老机可能没装） |

**T450 实测配置（用户 2026-12-20 确认）**
- 操作系统：**Windows 10（64 位）** —— 满足向下工具链要求，现有两个 exe 可直接运行。
- 内存：**8 GB** —— 文档口径「10 MB 图纸峰值 ≤600 MB」留有充分余量。

**工具链系统要求（已核对）**
- Rust 1.78+ 的 `windows-msvc` target 最低支持 Win10：产物 import `api-ms-win-core-synch-l1-2-0`（WaitOnAddress 等 Win8+ API set），Win7 无法加载。
- Go 1.23+ 要求 Win10（Go 1.22 是最后支持 Win7/8/8.1 的版本）；本机 Go 1.27 远高于此。
- 结论：两个 exe 的底线都是 Win10 64 位；T450 正好满足。

**屏幕注意（P5 验收关注）**
- T450 常见 1366×768 / 1600×900；图层面板 + 信息面板 + 画布需窄屏可用布局。

## 目录结构

```
kurisucad/
├─ Cargo.toml            # workspace（9 个 Rust crate）
├─ engine.json           # 锁定的侧车版本（commit/schema）
├─ gocad.exe             # 侧车（go build 产物，不入库）
├─ vendor-engine/        # go-cad 子树 @ 37ad047 + cmd/cadscene
└─ crates/
   ├─ cv-core    # 数据模型与几何
   ├─ cv-scene   # NDJSON 解析与 schema 校验
   ├─ cv-engine  # 侧车定位/退出码映射/engine.json 校验
   ├─ cv-render  # 视口/LOD/三角化
   ├─ cv-measure # 距离/面积/吸附
   ├─ cv-search  # 文本索引
   ├─ cv-export  # PNG/SVG/PDF 导出
   ├─ cv-app     # egui 应用（glow 后端，含 cadview 主程序）
   └─ cv-cli     # 无界面验证 CLI（回归门禁）
```

## 常用命令

```bash
# Rust 构建 / 测试
cargo build
cargo test

# 侧车构建（在 vendor-engine 内，纯静态，兼容老机）
cd vendor-engine && CGO_ENABLED=0 GOOS=windows GOARCH=amd64 go build -trimpath -ldflags "-s -w" -o ../gocad.exe ./cmd/cadscene/

# 运行主程序（glow/OpenGL 后端）
./target/debug/cadview.exe <图纸.dwg|dxf>

# 门禁 CLI
./target/debug/cv-cli doctor                       # 侧车自检 + engine.json 校验
./target/debug/cv-cli verify a.dwg b.dwg --out r.json   # 批量验证（非全过则退出码 1）
./target/debug/cv-cli render in.dwg --out out.pdf [--width 2048] [--sheets]

# 侧车协议
gocad.exe version --json
gocad.exe scene <input.dwg> --out <scene.ndjson>
gocad.exe render <input.dwg> --out <file.png|svg|pdf> [--width 2048] [--sheets]
```

退出码：0 成功 / 2 参数错 / 3 不支持格式 / 4 解析失败 / 5 空图 / 6 写盘失败。
错误走 stderr 一行 JSON。

## 当前状态

- [x] 侧车 `cmd/cadscene`：scene / render（PNG/SVG/PDF）全通；实体支持
      line/polyline(含凸度)/arc/circle/ellipse/point/text/mtext/spline/insert/solid/hatch，
      DIMENSION（匿名块）、MLINE、ATTRIB 一并输出；blockdef 输出块内实体供 Rust 展开；
      meta 包围盒取 0.5%–99.5% 分位
- [x] go-cad 内置 testdata 57 张 DWG 经 `cv-cli verify` 全部 ok（57/57）
- [x] cv-engine：侧车定位、启动、120s 超时杀进程、退出码映射中文文案、engine.json 校验
- [x] cv-cli：verify（防静默空图，非全过退出码 1）/ doctor / render
- [x] cadview 主程序（egui 0.38 + glow）：打开/拖放/命令行、后台解析、绘制、
      平移缩放、双击适应、图层面板、信息面板、测量（M）、查找（Ctrl+F）、导出 PNG/SVG/PDF
- [x] 性能与测量：加载时一次展平（块/属性/文字转世界坐标，圆约 64 段），每帧只投影剔除；
      测量支持端点吸附（10px 容差、吸附标记）、橡皮筋预览、距离/ΔX/ΔY/角度；状态栏显示光标坐标
- [x] 界面与 kurisuPDF 统一：浅/深栗色主题（theme.rs，配置存 data/cadview.toml）、
      矢量图标（icons.rs）、自绘标题栏 KURISUcad + 窗口按钮（titlebar.rs）、
      图标工具栏、220px 可调侧栏、同风格状态栏
- [x] T450 兼容基线：glow(OpenGL) 后端 + 静态 CRT（无 VC 运行时依赖）
- [x] 打包脚本 `scripts/package.ps1`：产出 `dist/cadview-v0.2-win64.zip`
      （zip ≈ 4.7 MB ≤ 20 MB；解压后 ≈ 10.6 MB ≤ 35 MB；含 LICENSES、声明、使用说明）
- [x] Rust 9 个 crate 编译通过，单元测试全绿（17 项）
- [ ] 用户 5 张真图 + 天正件验证未开始（验收单见交付目录 ACCEPTANCE-CHECKLIST.md）
- [x] 天正对象检测（实体类名含 TCH）→ 状态栏黄色提示「含天正对象，请导 T3 或 DXF」
- [x] 绿色运行时目录：data/logs/cadview-YYYYMMDD.log（本地时间）、cache/、tmp/；
      只读目录自动降级 %TEMP%\cadview-<pid> 并在退出时清理
- [ ] 图纸空间 / 布局、PDF 图纸查看（P4 二档）未做
- [x] 配置落盘 data/cadview.toml（主题）与 data/recent.txt 最近文件（工具栏「最近」下拉，最多 10 条）
- [x] 单实例命名管道 `\\.\pipe\cadview-<会话ID>`：二次启动把文件路径转交已开窗口后退出
- [x] HATCH 实心填充用 lyon even-odd 三角化半透明绘制
- [x] 导出拆图 PDF（`gocad.exe render --sheets`）；方向键平移、+/- 缩放、Home 适应
- [x] 配置保存主题 + 图层面板/信息面板开关 + 窗口尺寸；打包附「注册文件关联.bat / 取消文件关联.bat」
- [x] 关于窗口（工具栏 ? 图标）：版本、引擎自检（commit/schema/支持版本）、数据目录、许可
- [x] 冷启动日志：首帧完成耗时写入 logs（debug 实测约 360 ms）
- [x] 交互补齐：左键拖拽框选缩放；图层名双击独显；面积/周长测量（measure_area，逐点、右键退点）
- [x] 侧车补全 LEADER（引线）折线输出；标题栏/任务栏显示当前文件名
- [x] 外部真图语料验证：Y: 盘 CAD 项目样本 21/21 解析成功（含 39 MB DXF，5.6 s）；
      报告见 docs/P1-verify-20261221.json

## 下一步

1. 用户真图语料（20 份，含 1 张天正件）跑 `cv-cli verify`，确认 ≥18/20 与防静默口径。
2. 天正 TCH 私有对象检测 → 状态栏提示「含天正对象，请导 T3 或 DXF」。
3. 绿色细节：data/cadview.toml、data/logs/、只读目录降级临时目录、单实例管道。
4. P5：真机验收单 + 使用说明核对 + 发布 zip。

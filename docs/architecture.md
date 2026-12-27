# 架构与构建

KurisuCAD 的仓库结构、侧车协议、构建命令与 CI 门禁。产品定位与使用方法见 [README](../README.md)。

## 仓库结构

```
crates/            Rust 侧（11 个 crate）
vendor-engine/     go-cad 子树 + cmd/cadscene（侧车主程序）
packaging/         使用说明、第三方声明、文件关联脚本
scripts/           package.ps1（构建 + 冒烟 + 体积门禁）
docs/              路线、支持说明、测试记录
```

`crates/` 下的 crate：

| crate | 职责 |
| --- | --- |
| `kurisucad-core` | 数据模型与几何（`Scene` / `MeshScene`、单位换算） |
| `kurisucad-scene` | NDJSON 场景解析与 schema 校验 |
| `kurisucad-engine` | 侧车定位、启动、超时、退出码与错误码映射 |
| `kurisucad-render` | 几何离散、绘制批次、LOD、视口适配 |
| `kurisucad-flatten` | 按视口裁剪与块惰性展平 |
| `kurisucad-measure` | 距离 / 折线长 / 面积周长 / 角度 / 半径测量 |
| `kurisucad-search` | 文本索引与命中高亮 |
| `kurisucad-skp` | SketchUp 线稿提取（`.skp → Scene`） |
| `kurisucad-mesh` | 三维网格解析（glTF / OBJ / STL / PLY） |
| `kurisucad-app` | 界面（egui / winit） |
| `kurisucad-cli` | 无界面验证 CLI（`kurisucli`，回归门禁用） |

## 侧车协议

`kurisuengine.exe` 由 `vendor-engine/cmd/cadscene` 构建（纯静态，只依赖 `kernel32.dll`）。协议写死：

- 参数直接 argv，路径只收绝对路径；
- `stdout` 只放数据，错误走 `stderr`，一行一个 JSON；
- 退出码 `0 / 2 / 3 / 4 / 5 / 6` 分别对应 成功 / 参数错 / 不支持 / 解析失败 / 空图 / 写盘失败。

`engine.json` 记录锁定的 go-cad commit 与 schema 版本，`kurisuengine.exe` 的 SHA-256 在打包时注入同一文件，启动时校验；不匹配就报明确文案，**不许静默空图**。

## 不许静默空图

`kurisucli verify` 把每张图分类成 `ok / empty_silent / empty / parse_failed / unsupported / timeout / engine_missing` 并输出 JSON 报告。验证记录：

- 内置 go-cad testdata 57 张：[`docs/P1-verify-20261221.json`](P1-verify-20261221.json)
- 社区样本：[`docs/community-samples-verify-20261222.json`](community-samples-verify-20261222.json)
- 浩辰图纸测试：[`docs/haochen-test/`](haochen-test/)（记录与渲染证据，唯一权威）

## 从源码构建

需要 Rust（stable，MSVC 工具链）和 Go 1.25+：

```powershell
# 侧车（纯静态，只依赖 kernel32.dll）
cd vendor-engine
$env:CGO_ENABLED = "0"; $env:GOOS = "windows"; $env:GOARCH = "amd64"
go build -trimpath -ldflags "-s -w" -o ../kurisuengine.exe ./cmd/cadscene/
cd ..

# 主程序（release，静态 CRT）
cargo build --release -p kurisucad-app --bin kurisucad

# 验证 CLI（release）
cargo build --release -p kurisucad-cli --bin kurisucli
```

一键打包到 `dist\kurisucad-v*-win64.zip`（含冒烟验证与体积门禁）：

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package.ps1
```

`package.ps1` 的流程：构建侧车 → 构建主程序 → 构建验证 CLI → 组装 `dist\kurisucad\` → 注入 `engine.json` 的 SHA-256 → 写 `kurisucli verify` 报告 → `kurisucli verify arc_2004.dwg` 冒烟 → 体积门禁（解压后 ≤35 MB / zip ≤20 MB）→ 打 zip。

## CI 门禁

`.github/workflows/ci.yml` 两个 job：

**Windows（构建与回归）**：构建侧车 → 构建主程序与 CLI → `cargo test --workspace --all-features` → `go test ./internal/...` → `package.ps1`（打包 + 冒烟 + 体积门禁）→ `kurisucli verify` 验证样本 → 上传 `dist\kurisucad-v*-win64.zip` 与 `dist\kurisucad\`。

**Linux（交叉检查与静态检查）**：`cargo check --target x86_64-unknown-linux-gnu` → `cargo test --workspace --all-features` → `cargo fmt --all -- --check` → `cargo clippy`（告警不阻断）→ HAOCHEN-TEST 判据（`docs/haochen-test/check_HAOCHEN-TEST.py`）。

临时诊断测试（如 `kurisucad-flatten` 的 `diag_lazy`）依赖本机 `%TEMP%` 里的真实样本，样本缺失时跳过，不进 CI 门禁。

## 引擎选型

DWG/DXF 解码没有重写，用的是 Apache-2.0 的 [unitedrhino/go-cad](https://github.com/unitedrhino/go-cad)，锁定在 commit `37ad047`。理由与边界见 [ROADMAP](ROADMAP.md)。
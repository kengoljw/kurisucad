//! kurisucad-cli：无界面验证 CLI，出 JSON 报告（回归门禁用，DEV-DESIGN §3 F1）。
//!
//! 用法：`kurisucli verify <file.dwg> ...` —— 逐个调侧车 `kurisuengine.exe scene`，
//! 用 kurisucad-scene 解析结果并分类：
//!   - ok          解析成功且实体数 > 0
//!   - empty_silent 侧车退出 0 但实体数 == 0（防静默空图，必须判失败）
//!   - empty       侧车退出 5（空图）
//!   - parse_failed / unsupported / timeout / engine_missing / not_found / error

use clap::{Parser, Subcommand};
use kurisucad_engine::{ErrorKind, RenderOptions};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Parser)]
#[command(name = "kurisucli", version, about = "kurisucad 无界面验证 CLI")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 批量验证图纸，输出 JSON 报告。
    Verify {
        /// 图纸文件路径（DWG/DXF）。
        #[arg(required = true)]
        files: Vec<String>,
        /// 单文件解析超时（秒），默认 120。
        #[arg(long, default_value_t = 120)]
        timeout: u64,
        /// 报告写到文件（同时仍打印到 stdout）。
        #[arg(long)]
        out: Option<String>,
    },
    /// 侧车自检：打印 version 与锁定清单校验结果。
    Doctor,
    /// 诊断报告（C-R3）——输出版本、引擎 sha、实体数、内存使用、最近错误等。
    Diag,
    /// 调用侧车导出 PNG/SVG/PDF。
    Render {
        input: String,
        out: String,
        #[arg(long)]
        width: Option<u32>,
        #[arg(long)]
        sheets: bool,
        /// 输出图纸空间布局（按布局名）；省略渲染模型空间。
        #[arg(long)]
        layout: Option<String>,
        #[arg(long, default_value_t = 120)]
        timeout: u64,
        /// 渲染模式（仅对网格文件生效）：solid / wireframe / mixed，默认 solid。
        #[arg(long, default_value = "solid")]
        mesh_mode: String,
        /// 相机 yaw（弧度，仅网格）。
        #[arg(long)]
        mesh_yaw: Option<f64>,
        /// 相机 pitch（弧度，仅网格）。
        #[arg(long)]
        mesh_pitch: Option<f64>,
        /// 相机距离（仅网格；省略则自动取景）。
        #[arg(long)]
        mesh_distance: Option<f64>,
    },
    /// 仅测试 openskp 可用性的 .skp 探测工具（开发用）。
    SkpProbe {
        /// .skp 文件路径
        #[arg(required = true)]
        file: String,
    },
    /// 网格文件（glTF/OBJ/STL/PLY）解析探测：打印顶点/面/材质/包围盒。
    MeshProbe {
        /// 网格文件路径（.glb/.gltf/.obj/.stl/.ply）
        #[arg(required = true)]
        file: String,
        /// 是否输出三角形/顶点明细（默认仅摘要）。
        #[arg(long, default_value_t = false)]
        verbose: bool,
    },
}

fn sidecar() -> Result<PathBuf, String> {
    kurisucad_engine::locate_sidecar().ok_or_else(|| {
        "找不到侧车 kurisuengine.exe（请放在主程序同目录，或设置环境变量 KURISUCAD_ENGINE）"
            .to_string()
    })
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Command::Verify {
            files,
            timeout,
            out,
        } => {
            let report = verify(&files, Duration::from_secs(timeout));
            let text = serde_json::to_string_pretty(&report).unwrap_or_default();
            if let Some(path) = out {
                if let Err(e) = std::fs::write(&path, &text) {
                    eprintln!("写报告失败：{e}");
                }
            }
            println!("{text}");
            let all_ok = report
                .get("ok")
                .and_then(|v| v.as_u64())
                .zip(report.get("total").and_then(|v| v.as_u64()))
                .map(|(ok, total)| ok == total)
                .unwrap_or(false);
            if !all_ok {
                std::process::exit(1);
            }
        }
        Command::Doctor => {
            let exe = match sidecar() {
                Ok(p) => p,
                Err(msg) => {
                    println!("{}", json!({"ok": false, "error": msg}));
                    std::process::exit(1);
                }
            };
            match kurisucad_engine::run_version(&exe) {
                Ok(info) => println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "sidecar": exe.to_string_lossy(),
                        "info": info,
                    }))
                    .unwrap_or_default()
                ),
                Err(e) => {
                    println!(
                        "{}",
                        json!({"ok": false, "sidecar": exe.to_string_lossy(), "error": e.to_string()})
                    );
                    std::process::exit(1);
                }
            }
        }
        Command::Diag => {
            let exe = match sidecar() {
                Ok(p) => p,
                Err(msg) => {
                    println!("{}", json!({"ok": false, "error": msg}));
                    std::process::exit(1);
                }
            };
            match kurisucad_engine::run_diag(&exe) {
                Ok(info) => println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "sidecar": exe.to_string_lossy(),
                        "info": info,
                    }))
                    .unwrap_or_default()
                ),
                Err(e) => {
                    println!(
                        "{}",
                        json!({"ok": false, "sidecar": exe.to_string_lossy(), "error": e.to_string()})
                    );
                    std::process::exit(1);
                }
            }
        }
        Command::SkpProbe { file } => {
            let path = Path::new(&file);
            if !path.is_file() {
                eprintln!("文件不存在: {}", path.display());
                std::process::exit(1);
            }
            match openskp::SkpFile::open(path) {
                Ok(skp) => match skp.parse(&openskp::ParseOptions::default()) {
                    Ok(model) => {
                        // 统计全局包围盒（遍历顶层定义中的 face/edge 边界）
                        let mut min = [f64::INFINITY; 3];
                        let mut max = [f64::NEG_INFINITY; 3];
                        let (mut n_edges, mut n_faces, mut n_inst, mut n_arcs, mut n_texts) =
                            (0usize, 0usize, 0usize, 0usize, 0usize);
                        let (mut n_soft, mut n_hidden_edges) = (0usize, 0usize);
                        for def in model.definitions.values() {
                            n_edges += def.edges.len();
                            n_faces += def.faces.len();
                            n_inst += def.instances.len();
                            n_arcs += def.arcs.len();
                            n_texts += def.texts.len();
                            for e in def.edges.values() {
                                if e.soft || e.smooth {
                                    n_soft += 1;
                                }
                                if e.hidden {
                                    n_hidden_edges += 1;
                                }
                            }
                            for v in def.vertices.values() {
                                min[0] = min[0].min(v.x);
                                min[1] = min[1].min(v.y);
                                min[2] = min[2].min(v.z);
                                max[0] = max[0].max(v.x);
                                max[1] = max[1].max(v.y);
                                max[2] = max[2].max(v.z);
                            }
                            // 圆弧曲线（curve_id → ArcCurve）采样端点与中点，纳入包围盒
                            for arc in def.arcs.values() {
                                let r = arc.radius();
                                let two_pi = 2.0 * std::f64::consts::PI;
                                let sweep = if arc.is_full_circle() {
                                    two_pi
                                } else {
                                    arc.end_angle - arc.start_angle
                                };
                                let n = (sweep.abs() / (two_pi / 16.0)).ceil() as i32 + 1;
                                for i in 0..=n.max(2) {
                                    let t =
                                        arc.start_angle + sweep * (i as f64) / (n.max(1) as f64);
                                    let (c, s) = (t.cos(), t.sin());
                                    let p = [
                                        arc.center[0] + r * (arc.x_axis[0] * c + arc.y_axis[0] * s),
                                        arc.center[1] + r * (arc.x_axis[1] * c + arc.y_axis[1] * s),
                                        arc.center[2] + r * (arc.x_axis[2] * c + arc.y_axis[2] * s),
                                    ];
                                    min[0] = min[0].min(p[0]);
                                    min[1] = min[1].min(p[1]);
                                    min[2] = min[2].min(p[2]);
                                    max[0] = max[0].max(p[0]);
                                    max[1] = max[1].max(p[1]);
                                    max[2] = max[2].max(p[2]);
                                }
                            }
                        }
                        let size = path.metadata().map(|m| m.len()).unwrap_or(0);
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&json!({
                                "ok": true,
                                "file": file,
                                "size_bytes": size,
                                "version": model.version,
                                "definitions": model.definitions.len(),
                                "layers": model.layers.len(),
                                "edges": n_edges,
                                "soft_edges": n_soft,
                                "hidden_edges": n_hidden_edges,
                                "faces": n_faces,
                                "instances": n_inst,
                                "arcs": n_arcs,
                                "texts": n_texts,
                                "bbox_min": min,
                                "bbox_max": max,
                                "bbox_size": [max[0]-min[0], max[1]-min[1], max[2]-min[2]],
                            }))
                            .unwrap_or_default()
                        );
                    }
                    Err(e) => {
                        eprintln!("openskp 解析失败: {}", e);
                        std::process::exit(1);
                    }
                },
                Err(e) => {
                    eprintln!("openskp 打开失败: {}", e);
                    std::process::exit(1);
                }
            }
        }
        Command::Render {
            input,
            out,
            width,
            sheets,
            layout,
            timeout,
            mesh_mode,
            mesh_yaw,
            mesh_pitch,
            mesh_distance,
        } => {
            // 网格文件（glTF/OBJ/STL/PLY）：不走侧车，纯 Rust 离屏渲染
            let ext = Path::new(&input)
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            let is_mesh = matches!(ext.as_str(), "gltf" | "glb" | "obj" | "stl" | "ply");
            if is_mesh {
                let mode: kurisucad_engine::MeshRenderMode = mesh_mode.parse().unwrap_or_default();
                let opts = kurisucad_engine::MeshRenderOptions {
                    width,
                    mode,
                    yaw: mesh_yaw,
                    pitch: mesh_pitch,
                    distance: mesh_distance,
                };
                let start = Instant::now();
                match kurisucad_engine::run_mesh_render(Path::new(&input), Path::new(&out), &opts) {
                    Ok(()) => {
                        println!(
                            "{}",
                            serde_json::json!({
                                "ok": true,
                                "out": out,
                                "mesh": true,
                                "mode": mesh_mode,
                                "elapsed_ms": start.elapsed().as_millis() as u64
                            })
                        );
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                }
                return;
            }
            let exe = match sidecar() {
                Ok(p) => p,
                Err(msg) => {
                    eprintln!("{msg}");
                    std::process::exit(1);
                }
            };
            let opts = RenderOptions {
                width,
                sheets,
                layout,
                ..Default::default()
            };
            let start = Instant::now();
            match kurisucad_engine::run_render(
                &exe,
                Path::new(&input),
                Path::new(&out),
                &opts,
                Duration::from_secs(timeout),
            ) {
                Ok(()) => {
                    println!(
                        "{}",
                        json!({"ok": true, "out": out, "elapsed_ms": start.elapsed().as_millis() as u64})
                    );
                }
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
        }
        Command::MeshProbe { file, verbose } => {
            probe_mesh(Path::new(&file), verbose);
        }
    }
}

fn verify(files: &[String], timeout: Duration) -> Value {
    let exe = match sidecar() {
        Ok(p) => p,
        Err(msg) => {
            return json!({
                "total": files.len(),
                "ok": 0,
                "failed": files.len(),
                "error": msg,
                "results": [],
            });
        }
    };

    let tmp = std::env::temp_dir().join(format!("kurisucad-verify-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp);

    let mut results: Vec<Value> = Vec::with_capacity(files.len());
    let mut ok = 0usize;

    for (i, file) in files.iter().enumerate() {
        let path = Path::new(file);
        let display = file.clone();

        if !path.is_file() {
            results.push(json!({
                "file": display,
                "status": "not_found",
                "message": "文件不存在",
            }));
            continue;
        }

        let scene_path = tmp.join(format!("scene-{i}.ndjson"));
        let _ = std::fs::remove_file(&scene_path);
        let started = Instant::now();

        let row = match kurisucad_engine::run_scene(&exe, path, &scene_path, timeout) {
            Ok(()) => {
                let elapsed = started.elapsed().as_millis() as u64;
                match std::fs::read_to_string(&scene_path) {
                    Ok(text) => {
                        let _ = std::fs::remove_file(&scene_path);
                        match kurisucad_scene::parse_scene(&text) {
                            Ok(scene) => {
                                // serialized = 实际输出的实体行数（新侧车提供）；旧场景回退为解析出的实体数
                                let serialized =
                                    if scene.stats.serialized == 0 && !scene.entities.is_empty() {
                                        scene.entities.len() as u64
                                    } else {
                                        scene.stats.serialized
                                    };
                                let entities = scene.stats.entities.max(serialized);
                                if serialized == 0 && scene.layouts.is_empty() {
                                    // 防静默空图：退出 0 但 0 个可绘制实体也必须判失败。
                                    json!({
                                        "file": display,
                                        "status": "empty_silent",
                                        "message": format!("解析成功但 0 个可绘制实体（跳过 {}）", scene.stats.skipped),
                                        "elapsed_ms": elapsed,
                                        "entities": entities,
                                        "skipped": scene.stats.skipped,
                                    })
                                } else {
                                    ok += 1;
                                    json!({
                                        "file": display,
                                        "status": "ok",
                                        "elapsed_ms": elapsed,
                                        "dwg": scene.meta.dwg,
                                        "units": scene.meta.units,
                                        "entities": entities,
                                        "serialized": serialized,
                                        "skipped": scene.stats.skipped,
                                        "texts": scene.stats.texts,
                                        "layers": scene.layers.len(),
                                        "sheets": scene.sheets.len(),
                                        "layouts": scene.layouts.len(),
                                        "by_kind": scene.stats.by_kind,
                                        "tch_classes": scene.stats.tch_classes,
                                        "proxy_entities": scene.stats.proxy_entities,
                                        "proxy_rendered": scene.stats.proxy_rendered,
                                    })
                                }
                            }
                            Err(e) => json!({
                                "file": display,
                                "status": "scene_invalid",
                                "message": e.to_string(),
                                "elapsed_ms": elapsed,
                            }),
                        }
                    }
                    Err(e) => json!({
                        "file": display,
                        "status": "scene_missing",
                        "message": e.to_string(),
                        "elapsed_ms": elapsed,
                    }),
                }
            }
            Err(e) => {
                let elapsed = started.elapsed().as_millis() as u64;
                let status = match e.kind {
                    ErrorKind::Missing => "engine_missing",
                    ErrorKind::Timeout => "timeout",
                    ErrorKind::ParseFailed => "parse_failed",
                    ErrorKind::Unsupported => "unsupported",
                    ErrorKind::Empty => "empty",
                    ErrorKind::WriteFailed => "write_failed",
                    ErrorKind::BadArgs => "bad_args",
                    ErrorKind::Io => "error",
                };
                json!({
                    "file": display,
                    "status": status,
                    "message": e.message,
                    "detail": e.detail,
                    "elapsed_ms": elapsed,
                })
            }
        };
        results.push(row);
    }

    let _ = std::fs::remove_dir_all(&tmp);
    let total = files.len();
    json!({
        "total": total,
        "ok": ok,
        "failed": total - ok,
        "results": results,
    })
}

/// 网格文件解析探测：打印元数据、节点/网格/原元/材质统计与包围盒。
fn probe_mesh(path: &Path, verbose: bool) {
    let label = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("<unknown>");
    let size = path.metadata().map(|m| m.len()).unwrap_or(0);

    if !path.is_file() {
        eprintln!("mesh-probe: 文件不存在: {}", path.display());
        std::process::exit(1);
    }

    // 若无 parser feature，则直接打印"未启用"，避免依赖（不依赖编译特性。
    let started = Instant::now();
    match kurisucad_mesh::import(path, kurisucad_mesh::FeaturesHint::default()) {
        Ok(scene) => {
            let elapsed = started.elapsed().as_millis() as u64;
            let b = &scene.bounds;
            let center = b.center();
            let size3 = b.size();
            let mut verts = 0usize;
            let mut tris = 0usize;
            let mut nodes_with_mesh = 0usize;
            for m in &scene.meshes {
                for p in &m.primitives {
                    verts += p.positions.len();
                    if p.indices.is_empty() {
                        tris += p.positions.len() / 3;
                    } else {
                        tris += p.indices.len() / 3;
                    }
                }
            }
            for n in &scene.nodes {
                if n.mesh.is_some() {
                    nodes_with_mesh += 1;
                }
            }

            let mut report = json!({
                "ok": true,
                "file": label,
                "size_bytes": size,
                "format": scene.meta.format,
                "version": scene.meta.version,
                "units": scene.meta.units,
                "elapsed_ms": elapsed,
                "nodes": scene.nodes.len(),
                "nodes_with_mesh": nodes_with_mesh,
                "meshes": scene.meshes.len(),
                "primitives": scene.meshes.iter().map(|m| m.primitives.len()).sum::<usize>(),
                "vertices": verts,
                "triangles": tris,
                "materials": scene.materials.len(),
                "layers": scene.layers.len(),
                "bounds_min": b.min,
                "bounds_max": b.max,
                "bounds_center": center,
                "bounds_size": size3,
            });

            if verbose {
                let mut nodes = Vec::new();
                for (i, n) in scene.nodes.iter().enumerate() {
                    let mut children = Vec::new();
                    for c in &n.children {
                        children.push(
                            scene
                                .nodes
                                .get(*c)
                                .map(|x| x.name.clone())
                                .unwrap_or_default(),
                        );
                    }
                    let mut prims = Vec::new();
                    if let Some(mid) = n.mesh {
                        if let Some(m) = scene.meshes.get(mid) {
                            for (pi, p) in m.primitives.iter().enumerate() {
                                prims.push(json!({
                                    "index": pi,
                                    "mode": format!("{:?}", p.mode),
                                    "verts": p.positions.len(),
                                    "tris": if p.indices.is_empty() { p.positions.len() / 3 } else { p.indices.len() / 3 },
                                    "material": p.material,
                                }));
                            }
                        }
                    }
                    nodes.push(json!({
                        "index": i,
                        "name": n.name,
                        "layer": n.layer,
                        "visible": n.visible,
                        "mesh": n.mesh,
                        "children": children,
                        "primitives": prims,
                    }));
                }
                report["nodes_detail"] = json!(nodes);
            }

            println!(
                "{}",
                serde_json::to_string_pretty(&report).unwrap_or_default()
            );
        }
        Err(e) => {
            eprintln!("mesh-probe: {e}");
            println!(
                "{}",
                json!({"ok": false, "file": label, "size_bytes": size, "error": e.to_string()})
            );
            std::process::exit(1);
        }
    }
}

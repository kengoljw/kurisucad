//! 大图不冻结自动验收（C-R1）。
//!
//! 设置环境变量 `KURISU_BENCH=<输出 JSON 路径>` 启动主程序并传入一张大图后：
//! 1. 等后台解析/展平完成，记录「首帧」UI 构建耗时（加载完成那一帧）；
//! 2. 放大到局部视图（模拟 K1K1 铺装图放大查看），逐帧模拟拖动平移，记录每帧耗时；
//! 3. 写出 JSON 并按阈值（默认首帧 < 2000 ms、拖动帧平均/P95 < 16 ms）以退出码 0/1 结束。
//!
//! 环境变量：`KURISU_BENCH_FRAMES`（拖动帧数，默认 40）、
//! `KURISU_BENCH_MAX_FIRST_MS`（默认 2000）、`KURISU_BENCH_MAX_DRAG_MS`（默认 16）。

use crate::CadviewApp;
use eframe::egui;
use std::path::PathBuf;
use std::time::Instant;

pub(crate) struct BenchState {
    out: PathBuf,
    started: Instant,
    max_first_ms: f64,
    max_drag_ms: f64,
    drag_target: usize,
    first_ms: Option<f64>,
    drag_ms: Vec<f64>,
    load_ms: Option<f64>,
    done: bool,
}

impl BenchState {
    pub(crate) fn from_env(out: PathBuf) -> Self {
        let env_f64 = |k: &str, d: f64| {
            std::env::var(k)
                .ok()
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(d)
        };
        let drag_target = std::env::var("KURISU_BENCH_FRAMES")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(40)
            .max(3);
        BenchState {
            out,
            started: Instant::now(),
            max_first_ms: env_f64("KURISU_BENCH_MAX_FIRST_MS", 2000.0),
            max_drag_ms: env_f64("KURISU_BENCH_MAX_DRAG_MS", 16.0),
            drag_target,
            first_ms: None,
            drag_ms: Vec::new(),
            load_ms: None,
            done: false,
        }
    }

    /// 帧开始：拖动阶段每帧平移视图（与中键/手型拖动一致），并保持交互态计时。
    pub(crate) fn begin_frame(&mut self, app: &mut CadviewApp) {
        if self.done || self.first_ms.is_none() || self.drag_ms.len() >= self.drag_target {
            return;
        }
        if let Some(doc) = app.tabs.get_mut(app.active_tab) {
            let s = doc.view.scale.max(1e-12);
            doc.view.center[0] -= 12.0 / s;
            doc.view.center[1] += 6.0 / s;
            doc.last_interaction = Instant::now();
        }
    }

    /// 帧结束：记录首帧/拖动帧耗时，达到目标帧数后写 JSON 并退出。
    pub(crate) fn end_frame(
        &mut self,
        app: &mut CadviewApp,
        ctx: &egui::Context,
        frame_start: Instant,
    ) {
        if self.done {
            return;
        }
        let elapsed_ms = frame_start.elapsed().as_secs_f64() * 1000.0;
        if self.first_ms.is_none() {
            let ready = app
                .tabs
                .get(app.active_tab)
                .map_or(false, |t| !t.loading && t.flat.is_some());
            if !ready {
                return;
            }
            self.load_ms = Some(self.started.elapsed().as_secs_f64() * 1000.0);
            self.first_ms = Some(elapsed_ms);
            // 放大到局部视图：模拟在 K1K1 类大图上放大后拖动查看细节。
            let vp = if app.canvas_rect.width() > 1.0 && app.canvas_rect.height() > 1.0 {
                [
                    app.canvas_rect.width() as f64,
                    app.canvas_rect.height() as f64,
                ]
            } else {
                [1280.0, 800.0]
            };
            if let Some(doc) = app.tabs.get_mut(app.active_tab) {
                if let Some(scene) = &doc.scene {
                    let mut v = kurisucad_render::fit_view(scene, vp);
                    v.scale *= 6.0;
                    doc.view = v;
                    doc.needs_fit = false;
                    doc.pending_fit_bbox = None;
                    doc.last_interaction = Instant::now();
                }
            }
            ctx.request_repaint();
            return;
        }
        if self.drag_ms.len() < self.drag_target {
            self.drag_ms.push(elapsed_ms);
            ctx.request_repaint();
            if self.drag_ms.len() >= self.drag_target {
                self.finish(app);
            }
        }
    }

    fn finish(&mut self, app: &CadviewApp) {
        self.done = true;
        let first_ms = self.first_ms.unwrap_or(f64::MAX);
        let avg_ms = self.drag_ms.iter().sum::<f64>() / self.drag_ms.len().max(1) as f64;
        let mut sorted = self.drag_ms.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let p95_idx = ((sorted.len().saturating_sub(1)) as f64 * 0.95).ceil() as usize;
        let p95_ms = sorted.get(p95_idx.min(sorted.len().saturating_sub(1))).copied().unwrap_or(0.0);
        let max_ms = sorted.last().copied().unwrap_or(0.0);
        let pass = first_ms < self.max_first_ms && avg_ms < self.max_drag_ms && p95_ms < self.max_drag_ms;
        let (entities, flat_polys, flat_texts) = app
            .tabs
            .get(app.active_tab)
            .map(|t| {
                (
                    t.scene.as_ref().map(|s| s.stats.entities).unwrap_or(0),
                    t.flat.as_ref().map(|f| f.polylines.len()).unwrap_or(0),
                    t.flat.as_ref().map(|f| f.texts.len()).unwrap_or(0),
                )
            })
            .unwrap_or((0, 0, 0));
        let report = serde_json::json!({
            "entities": entities,
            "flat_polylines": flat_polys,
            "flat_texts": flat_texts,
            "load_ms": self.load_ms.unwrap_or(0.0),
            "first_frame_ms": first_ms,
            "drag_frames": self.drag_ms.len(),
            "drag_avg_ms": avg_ms,
            "drag_p95_ms": p95_ms,
            "drag_max_ms": max_ms,
            "thresholds": {
                "first_frame_ms": self.max_first_ms,
                "drag_frame_ms": self.max_drag_ms,
            },
            "pass": pass,
            "drag_frame_ms_list": self.drag_ms,
        });
        let text = serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into());
        if let Some(parent) = self.out.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        let write_res = std::fs::write(&self.out, &text);
        let status = if pass { "PASS" } else { "FAIL" };
        println!(
            "BENCH {status}: entities={entities} polys={flat_polys} texts={flat_texts} \
             load={:.0}ms first_frame={first_ms:.2}ms drag_avg={avg_ms:.2}ms \
             drag_p95={p95_ms:.2}ms drag_max={max_ms:.2}ms frames={}",
            self.load_ms.unwrap_or(0.0),
            self.drag_ms.len()
        );
        match write_res {
            Ok(()) => println!("BENCH report: {}", self.out.display()),
            Err(e) => println!("BENCH report write failed ({}): {e}", self.out.display()),
        }
        std::process::exit(if pass { 0 } else { 1 });
    }
}

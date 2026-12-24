//! cadview 主程序（egui / eframe 0.38，glow/OpenGL 后端）。
//!
//! 界面与 kurisuPDF 统一：栗色浅/深主题、矢量图标、自绘标题栏（KURISUcad）、
//! 图标工具栏、220px 可调侧栏与同风格状态栏。
//!
//! 功能：打开 DWG/DXF（按钮/拖放/命令行）、后台调侧车解析、模型空间绘制
//! （块展开、图层颜色、文字）、平移缩放、图层面板、信息面板、测量、查找、
//! 导出 PNG/SVG/PDF。
//!
//! 兼容性：glow（OpenGL）后端 + 静态 CRT，目标机含 ThinkPad T450（Win10 x64，8GB）。

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[allow(dead_code)]
mod icons;
#[allow(dead_code)]
mod icons_data;
mod flatten;
mod instance;
mod runtime;
mod theme;
#[allow(dead_code)]
mod titlebar;
#[allow(dead_code)]
mod winbar;

use cv_core::{Scene, Text, View};
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Stroke, Vec2};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

const APP_NAME: &str = "KURISUcad";
const ICON_BTN: f32 = 24.0;
/// 视口内按屏幕瓦片分配固定配额，拖动平移时同一瓦片内绘制集合稳定，不闪现。
const RENDER_TILE_PX: f64 = 384.0;
const POLY_TILE_QUOTA: usize = 250;
const TEXT_TILE_QUOTA: usize = 100;


fn main() -> eframe::Result<()> {
    let initial_file = std::env::args()
        .skip(1)
        .find(|a| !a.starts_with('-'))
        .map(PathBuf::from);

    // 单实例：已有窗口就把文件路径转交过去并退出，否则本进程建管道监听。
    let forward = initial_file
        .as_ref()
        .map(|p| p.to_string_lossy().to_string());
    let (instance_rx, forwarded) = match instance::acquire(forward.as_deref()) {
        instance::Outcome::Forwarded => (None, true),
        instance::Outcome::Server(rx) => (Some(rx), false),
        instance::Outcome::Unavailable => (None, false),
    };
    if forwarded {
        return Ok(());
    }

    let rt = runtime::Runtime::init();
    let cfg = rt.load_config();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_inner_size([cfg.width, cfg.height])
        .with_min_inner_size([640.0, 480.0])
        // 标题栏自绘（栗色），窗口边框由 titlebar 模块接管（与 kurisuPDF 一致）
        .with_decorations(false)
        // 拖文件进来走自己的 WM_DROPFILES：winit 的 OLE 拖放会在拖曳悬停期间持续重绘
        .with_drag_and_drop(false);
    if let Some(icon) = app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        // 强制 glow（OpenGL）后端：T450 的 Broadwell 核显无 DX12/Vulkan 驱动，
        // wgpu 后端不可靠；glow 走 OpenGL，Intel 老驱动兼容性最好。
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let res = eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            setup_cjk_font(&cc.egui_ctx);
            Ok(Box::new(CadviewApp::new(
                rt,
                cfg,
                initial_file,
                instance_rx,
                cc.egui_ctx.clone(),
            )))
        }),
    );
    instance::cleanup_token();
    res
}

/// 加载系统中文 TrueType 字体（不内嵌字体，控制体积）。找不到则用 egui 默认字体。
fn setup_cjk_font(ctx: &egui::Context) {
    let candidates = [
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyh.ttf",
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\simsun.ttc",
        r"C:\Windows\Fonts\Deng.ttf",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            if bytes.is_empty() {
                continue;
            }
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "cjk".to_string(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts.families.entry(fam).or_default().push("cjk".into());
            }
            ctx.set_fonts(fonts);
            return;
        }
    }
}

/// 应用图标（与 kurisuPDF 同一设计语言：渐变圆角方块 + 白色粗体等宽字母）。
/// 内嵌图标只解码一次，窗口图标与纹理共用同一份 RGBA。
fn icon_rgba() -> Option<&'static (Vec<u8>, u32, u32)> {
    static ICON: std::sync::OnceLock<Option<(Vec<u8>, u32, u32)>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        let img = image::load_from_memory(include_bytes!("../../../assets/icon.png"))
            .ok()?
            .to_rgba8();
        let (w, h) = img.dimensions();
        Some((img.into_raw(), w, h))
    })
    .as_ref()
}

fn app_icon() -> Option<egui::IconData> {
    let (rgba, w, h) = icon_rgba()?;
    Some(egui::IconData {
        rgba: rgba.clone(),
        width: *w,
        height: *h,
    })
}

fn load_icon_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let (rgba, w, h) = icon_rgba()?;
    let color = egui::ColorImage::from_rgba_unmultiplied(
        [*w as usize, *h as usize],
        rgba,
    );
    Some(ctx.load_texture("app_icon", color, egui::TextureOptions::LINEAR))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FrameCacheKey {
    center: [u64; 2],
    scale: u64,
    rect: [u32; 4],
    dark: bool,
    layers_hash: u64,
}

/// 帧间缓存：同一视图/图层/主题/细节档位下复用已构建的 egui 形状，
/// 避免每次重绘都重新查询 BVH、投影、布局文字和三角化填充。
struct FrameCache {
    key: FrameCacheKey,
    shapes: Vec<egui::Shape>,
}

fn hash_layers(visible: &[bool]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    visible.hash(&mut h);
    h.finish()
}

struct LoadResult {
    path: PathBuf,
    res: Result<(Scene, flatten::FlatScene, Option<[f64; 4]>), String>,
}

struct ExportResult {
    path: PathBuf,
    res: Result<(), String>,
}

struct CadviewApp {
    rt: runtime::Runtime,
    dark: bool,
    theme_applied: Option<bool>,
    frame_ready: bool,
    title_sent: bool,

    scene: Option<Scene>,
    flat: Option<flatten::FlatScene>,
    file: Option<PathBuf>,
    view: View,
    layers_visible: Vec<bool>,
    cursor_world: Option<[f64; 2]>,

    loading: bool,
    load_rx: Option<Receiver<LoadResult>>,
    exporting: bool,
    export_rx: Option<Receiver<ExportResult>>,
    /// 文件对话框在后台线程弹出（不阻塞当前帧），结果经通道取回。
    open_dialog_rx: Option<Receiver<Option<PathBuf>>>,
    export_dialog_rx: Option<Receiver<(&'static str, bool, Option<PathBuf>)>>,
    view_png_dialog_rx: Option<Receiver<Option<PathBuf>>>,
    view_png_save_rx: Option<Receiver<Result<PathBuf, String>>>,
    instance_rx: Option<Receiver<String>>,
    recent: Vec<String>,

    first_frame_logged: bool,
    win_size: (f32, f32),
    last_size_save: std::time::Instant,
    about_open: bool,
    engine_info: Option<Result<cv_engine::EngineInfo, String>>,
    icon_tex: Option<egui::TextureHandle>,

    error: Option<String>,
    status: String,
    show_layers: bool,
    show_info: bool,
    needs_fit: bool,
    /// 下一次取景目标（初始加载时取主图框；空则适应全图）
    pending_fit_bbox: Option<[f64; 4]>,
    /// 图层面板收窄（true = 收窄成图标条）
    layers_collapsed: bool,
    /// 图纸信息面板收窄
    info_collapsed: bool,
    /// 手型平移工具（H 键切换）
    hand_tool: bool,
    // 测量（0=关 1=两点距离 2=面积/周长）
    measure_kind: u8,
    measure_pts: Vec<[f64; 2]>,
    // 框选缩放起点（屏幕坐标）
    box_start: Option<Pos2>,
    // 最近一次视图/指针交互时间：交互中降低绘制细节以保证流畅，停下后再补全
    last_interaction: std::time::Instant,
    // 同一视图的已构建绘制形状缓存（防重复构建）
    frame_cache: Option<FrameCache>,
    // 当前搜索命中文字下标集合，用于视口 BVH 直接查高亮
    search_hit_set: HashSet<usize>,

    // 查找
    search_query: String,
    search_hits: Vec<cv_search::Hit>,
    search_current: usize,
    focus_search: bool,
}

impl CadviewApp {
    fn new(
        rt: runtime::Runtime,
        cfg: runtime::Config,
        initial_file: Option<PathBuf>,
        instance_rx: Option<Receiver<String>>,
        ctx: egui::Context,
    ) -> Self {
        let recent = rt.load_recent();
        let mut app = CadviewApp {
            rt,
            dark: cfg.dark,
            theme_applied: None,
            frame_ready: false,
            title_sent: false,
            scene: None,
            flat: None,
            file: None,
            view: View::default(),
            layers_visible: Vec::new(),
            cursor_world: None,
            loading: false,
            load_rx: None,
            exporting: false,
            export_rx: None,
            open_dialog_rx: None,
            export_dialog_rx: None,
            view_png_dialog_rx: None,
            view_png_save_rx: None,
            instance_rx,
            recent,
            first_frame_logged: false,
            win_size: (cfg.width, cfg.height),
            last_size_save: std::time::Instant::now(),
            about_open: false,
            engine_info: None,
            icon_tex: None,
            error: None,
            status: String::from("就绪"),
            show_layers: cfg.show_layers,
            show_info: cfg.show_info,
            needs_fit: false,
            pending_fit_bbox: None,
            layers_collapsed: false,
            info_collapsed: false,
            hand_tool: false,
            measure_kind: 0,
            measure_pts: Vec::new(),
            box_start: None,
            last_interaction: std::time::Instant::now(),
            frame_cache: None,
            search_hit_set: HashSet::new(),
            search_query: String::new(),
            search_hits: Vec::new(),
            search_current: 0,
            focus_search: false,
        };
        let _ = &ctx;
        if let Some(path) = initial_file {
            app.start_load(path, &ctx);
        }
        app
    }

    fn save_cfg(&mut self) {
        let cfg = runtime::Config {
            dark: self.dark,
            show_layers: self.show_layers,
            show_info: self.show_info,
            width: self.win_size.0,
            height: self.win_size.1,
        };
        if let Err(e) = self.rt.save_config(&cfg) {
            if self.error.is_none() {
                self.error = Some(e);
            }
        }
    }

    fn toggle_theme(&mut self) {
        self.dark = !self.dark;
        self.save_cfg();
        self.rt.log(&format!(
            "切换主题：{}",
            if self.dark { "深色" } else { "浅色" }
        ));
    }

    fn start_load(&mut self, path: PathBuf, ctx: &egui::Context) {
        if self.loading {
            return;
        }
        if !path.is_file() {
            self.error = Some(format!("文件不存在：{}", path.display()));
            return;
        }
        self.loading = true;
        self.error = None;
        self.status = format!("正在解析 {}…", path.display());
        self.rt.log(&format!("开始解析 {}", path.display()));
        let (tx, rx) = channel();
        self.load_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = load_scene(&path);
            let _ = tx.send(LoadResult {
                path: path.clone(),
                res,
            });
            ctx.request_repaint();
        });
    }

    /// 打开图纸对话框（后台线程弹出，完成后经通道交回主线程）。
    fn start_open_dialog(&mut self, ctx: &egui::Context) {
        if self.open_dialog_rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        self.open_dialog_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .add_filter("CAD 图纸", &["dwg", "dxf"])
                .pick_file();
            let _ = tx.send(picked);
            ctx.request_repaint();
        });
    }

    /// 导出格式的保存对话框在后台线程弹出；确定后再启动导出线程。
    fn start_export(&mut self, fmt: &'static str, sheets: bool, ctx: &egui::Context) {
        if self.exporting || self.export_dialog_rx.is_some() {
            return;
        }
        if cv_engine::locate_sidecar().is_none() {
            self.error = Some("找不到侧车 gocad.exe，无法导出".into());
            return;
        }
        let Some(file) = self.file.clone() else {
            return;
        };
        let default_name = format!(
            "{}.{fmt}",
            file.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "drawing".into())
        );
        let (tx, rx) = channel();
        self.export_dialog_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let out = rfd::FileDialog::new()
                .set_file_name(&default_name)
                .add_filter(fmt.to_uppercase(), &[fmt])
                .save_file();
            let _ = tx.send((fmt, sheets, out));
            ctx.request_repaint();
        });
    }

    /// 保存路径已选定：后台线程执行侧车导出。
    fn begin_export(
        &mut self,
        file: PathBuf,
        out: PathBuf,
        fmt: &'static str,
        sheets: bool,
        ctx: &egui::Context,
    ) {
        let Some(exe) = cv_engine::locate_sidecar() else {
            self.error = Some("找不到侧车 gocad.exe，无法导出".into());
            return;
        };
        self.exporting = true;
        self.status = format!("正在导出 {} {fmt}…", out.display());
        let (tx, rx) = channel();
        self.export_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let opts = cv_engine::RenderOptions {
                width: None,
                sheets,
            };
            let res = cv_engine::run_render(&exe, &file, &out, &opts, cv_engine::DEFAULT_TIMEOUT)
                .map_err(|e| e.to_string());
            let _ = tx.send(ExportResult {
                path: out.clone(),
                res,
            });
            ctx.request_repaint();
        });
    }

    /// 导出当前视图 PNG（所见即所得）：保存对话框在后台线程弹出，确定后经 egui 截屏接口抓取渲染结果。
    fn start_view_png_export(&mut self, ctx: &egui::Context) {
        if self.view_png_dialog_rx.is_some() || self.view_png_save_rx.is_some() {
            return;
        }
        let default_name = match &self.file {
            Some(f) => format!(
                "{}-view.png",
                f.file_stem()
                    .map(|x| x.to_string_lossy().to_string())
                    .unwrap_or_else(|| "drawing".into())
            ),
            None => "view.png".to_string(),
        };
        let (tx, rx) = channel();
        self.view_png_dialog_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let out = rfd::FileDialog::new()
                .set_file_name(&default_name)
                .add_filter("PNG", &["png"])
                .save_file();
            let _ = tx.send(out);
            ctx.request_repaint();
        });
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.open_dialog_rx {
            if let Ok(picked) = rx.try_recv() {
                self.open_dialog_rx = None;
                if let Some(p) = picked {
                    self.start_load(p, ctx);
                }
            }
        }
        if let Some(rx) = &self.export_dialog_rx {
            if let Ok((fmt, sheets, out)) = rx.try_recv() {
                self.export_dialog_rx = None;
                if let (Some(out), Some(file)) = (out, self.file.clone()) {
                    self.begin_export(file, out, fmt, sheets, ctx);
                }
            }
        }
        if let Some(rx) = &self.view_png_dialog_rx {
            if let Ok(picked) = rx.try_recv() {
                self.view_png_dialog_rx = None;
                if let Some(path) = picked {
                    self.status = format!("正在导出当前视图 {}…", path.display());
                    self.rt.log(&format!("导出当前视图 PNG {}", path.display()));
                    let (tx, rx) = channel();
                    self.view_png_save_rx = Some(rx);
                    let ctx_done = ctx.clone();
                    ctx.request_screenshot(move |image| {
                        let res = (|| -> Result<(), String> {
                            let [w, h] = image.resolution();
                            let mut raw = Vec::with_capacity(w * h * 4);
                            for c in image.pixels() {
                                raw.extend_from_slice(&[c.r(), c.g(), c.b(), c.a()]);
                            }
                            let img = image::RgbaImage::from_raw(w as u32, h as u32, raw)
                                .ok_or_else(|| "截屏像素尺寸无效".to_string())?;
                            img.save(&path).map_err(|e| format!("保存 PNG 失败：{e}"))
                        })();
                        let _ = tx.send(res.map(|_| path));
                        ctx_done.request_repaint();
                    });
                }
            }
        }
        if let Some(rx) = &self.view_png_save_rx {
            if let Ok(res) = rx.try_recv() {
                self.view_png_save_rx = None;
                match res {
                    Ok(path) => {
                        self.error = None;
                        self.status = format!("已导出当前视图 {}", path.display());
                        self.rt.log(&format!("当前视图导出成功 {}", path.display()));
                    }
                    Err(e) => {
                        self.status = String::from("导出失败");
                        self.rt.log(&format!("当前视图导出失败：{e}"));
                        self.error = Some(e);
                    }
                }
            }
        }
        if let Some(rx) = &self.load_rx {
            if let Ok(msg) = rx.try_recv() {
                self.load_rx = None;
                self.loading = false;
                match msg.res {
                    Ok((scene, flat, main_sheet)) => {
                        let n = scene.entities.len();
                        let truncated = flat.truncated;
                        let bad_inserts = flat.bad_inserts;
                        let deduped_inserts = flat.deduped_inserts;
                        let limited = flat.limited;
                        let lazy_mode = flat.lazy.is_some();
                        let flat_polys = flat.polylines.len();
                        let flat_texts = flat.texts.len();
                        let loaded_path = msg.path.clone();
                        self.layers_visible = {
                            let mut v: Vec<bool> =
                                scene.layers.iter().map(|l| !l.frozen).collect();
                            if v.is_empty() {
                                v.push(true);
                            }
                            v
                        };
                        self.flat = Some(flat);
                        self.scene = Some(scene);
                        self.frame_cache = None;
                        self.file = Some(msg.path);
                        self.pending_fit_bbox = main_sheet;
                        self.needs_fit = true;
                        self.measure_pts.clear();
                        self.search_query.clear();
                        self.search_hits.clear();
                        self.search_hit_set.clear();
                        self.search_current = 0;
                        self.error = None;
                        self.recent = self.rt.add_recent(&loaded_path);
                        if let Some(name) = loaded_path.file_name() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
                                "{APP_NAME} — {}",
                                name.to_string_lossy()
                            )));
                        }
                        self.status = if limited {
                            format!("已加载 {n} 个实体（超大图纸已限制部分图元显示，放大查看细节）")
                        } else if lazy_mode {
                            format!("已加载 {n} 个实体（块实例按需展开）")
                        } else if truncated > 0 {
                            format!("已加载 {n} 个实体（{truncated} 个嵌套块引用超过深度已截断）")
                        } else if bad_inserts > 0 {
                            format!("已加载 {n} 个实体（{bad_inserts} 个块引用句柄无效已跳过）")
                        } else {
                            format!("已加载 {n} 个实体")
                        };
                        if truncated > 0 || bad_inserts > 0 || limited {
                            self.rt.log(&format!(
                                "展平提示：截断块引用 {truncated}，无效块句柄 {bad_inserts}，触发展平上限 {limited}"
                            ));
                        }
                        self.rt.log(&format!(
                            "解析成功 {} 实体={} 文本={} 展平折线={} 展平文字={} 跳过重复块={} 惰性块={}",
                            loaded_path.display(),
                            n,
                            self.scene.as_ref().map(|s| s.stats.texts).unwrap_or(0),
                            flat_polys,
                            flat_texts,
                            deduped_inserts,
                            lazy_mode
                        ));
                    }
                    Err(e) => {
                        self.rt.log(&format!("解析失败 {}: {e}", msg.path.display()));
                        self.error = Some(e);
                        self.status = String::from("加载失败");
                    }
                }
            }
        }
        if let Some(rx) = &self.export_rx {
            if let Ok(msg) = rx.try_recv() {
                self.export_rx = None;
                self.exporting = false;
                match msg.res {
                    Ok(()) => {
                        self.error = None;
                        self.status = format!("已导出 {}", msg.path.display());
                        self.rt.log(&format!("导出成功 {}", msg.path.display()));
                    }
                    Err(e) => {
                        self.rt.log(&format!("导出失败 {}: {e}", msg.path.display()));
                        self.error = Some(e);
                        self.status = String::from("导出失败");
                    }
                }
            }
        }
    }

    fn run_search(&mut self) {
        // 搜索索引改扫展平后的全部文字：块内文字与块属性（ATTRIB）也能搜到。
        let hits = match &self.flat {
            Some(flat) => cv_search::search_iter(
                flat.texts.iter().map(|ft| &ft.text),
                &self.search_query,
            ),
            None => Vec::new(),
        };
        self.search_hit_set.clear();
        for h in &hits {
            self.search_hit_set.insert(h.text_index);
        }
        self.search_hits = hits;
        self.search_current = 0;
        let idx = self.search_hits.first().map(|h| h.text_index);
        let target = idx.and_then(|i| {
            self.flat
                .as_ref()
                .and_then(|f| f.texts.get(i))
                .map(|ft| ft.text.clone())
        });
        if let Some(t) = target {
            self.focus_on_text(&t);
        }
    }

    /// 把视图对准某条文字：必要时放大到文字可读（高度约 16px）。
    fn focus_on_text(&mut self, t: &cv_core::Text) {
        self.view.center = t.at;
        if t.height > 0.0 {
            let min_scale = (16.0 / t.height).min(1e6);
            if self.view.scale < min_scale {
                self.view.scale = min_scale;
            }
        }
    }

    fn jump_search(&mut self, delta: isize) {
        if self.search_hits.is_empty() {
            return;
        }
        let n = self.search_hits.len();
        let cur = self.search_current as isize;
        let next = ((cur + delta) % n as isize + n as isize) % n as isize;
        self.search_current = next as usize;
        let hit_index = self.search_hits[self.search_current].text_index;
        let target = self
            .flat
            .as_ref()
            .and_then(|f| f.texts.get(hit_index))
            .map(|ft| ft.text.clone());
        if let Some(t) = target {
            self.focus_on_text(&t);
        }
    }

    /// 自绘标题栏（与 kurisuPDF 一致）：图标 + 应用名 + 拖拽 + 最小化/最大化/关闭。
    fn title_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.icon_tex.is_none() {
            self.icon_tex = load_icon_texture(ctx);
        }
        let icon_tex = self.icon_tex.clone();
        let h = 30.0;
        egui::Panel::top("titlebar")
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::symmetric(8, 0)),
            )
            .show(ui, |ui| {
                ui.set_height(h);
                let bar = ui.available_rect_before_wrap();
                let btn_w = 34.0;
                let buttons = egui::Rect::from_min_max(
                    egui::pos2(bar.right() - btn_w * 3.0, bar.top()),
                    egui::pos2(bar.right(), bar.top() + h),
                );
                let accent = ui.visuals().selection.bg_fill;
                let icon_rect = egui::Rect::from_center_size(
                    egui::pos2(bar.left() + 12.0, bar.top() + h * 0.5),
                    egui::vec2(16.0, 16.0),
                );
                if let Some(tex) = &icon_tex {
                    ui.painter().image(
                        tex.id(),
                        icon_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                } else {
                    icons::paint(ui.painter(), icon_rect, "file", accent);
                }
                let title = match &self.file {
                    Some(f) => format!(
                        "{}  —  {}",
                        APP_NAME,
                        f.file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_default()
                    ),
                    None => APP_NAME.to_string(),
                };
                ui.painter().text(
                    egui::pos2(bar.left() + 26.0, bar.top() + h * 0.5),
                    egui::Align2::LEFT_CENTER,
                    title,
                    egui::FontId::proportional(13.5),
                    ui.visuals().text_color(),
                );

                let drag_area =
                    egui::Rect::from_min_max(bar.min, egui::pos2(buttons.left(), bar.bottom()));
                let resp = ui.interact(
                    drag_area,
                    ui.scope_id().with("titlebar_drag"),
                    egui::Sense::click_and_drag(),
                );
                if resp.double_clicked() {
                    let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
                } else if resp.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }

                let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                for (i, (name, _tip)) in [
                    ("minus", "最小化"),
                    ("window_max", if maxed { "还原" } else { "最大化" }),
                    ("close", "关闭"),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = egui::Rect::from_min_size(
                        egui::pos2(buttons.left() + i as f32 * btn_w, buttons.top()),
                        egui::vec2(btn_w, h),
                    );
                    let id = ui.scope_id().with(("winbtn", i));
                    let resp = ui.interact(r, id, egui::Sense::click());
                    let hovered = resp.hovered();
                    if hovered {
                        let fill = if i == 2 {
                            egui::Color32::from_rgb(0xC0, 0x39, 0x2B)
                        } else {
                            ui.visuals().widgets.hovered.bg_fill
                        };
                        ui.painter().rect_filled(r, 0.0, fill);
                    }
                    let color = if hovered {
                        if i == 2 {
                            egui::Color32::WHITE
                        } else {
                            ui.visuals().text_color()
                        }
                    } else {
                        ui.visuals().text_color()
                    };
                    icons::paint(ui.painter(), r.shrink(10.0), name, color);
                    if resp.clicked() {
                        match i {
                            0 => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                            1 => {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed))
                            }
                            _ => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                        }
                    }
                }
            });
    }
}

fn load_scene(path: &Path) -> Result<(Scene, flatten::FlatScene, Option<[f64; 4]>), String> {
    let exe = cv_engine::locate_sidecar().ok_or_else(|| {
        "找不到侧车 gocad.exe（请放在主程序同目录，或设置环境变量 CADVIEW_GOCAD）".to_string()
    })?;
    let tmp = std::env::temp_dir().join(format!("cadview-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).map_err(|e| format!("创建临时目录失败：{e}"))?;
    let out = tmp.join("scene.ndjson");
    let _ = std::fs::remove_file(&out);
    cv_engine::run_scene(&exe, path, &out, cv_engine::DEFAULT_TIMEOUT)
        .map_err(|e| e.to_string())?;
    let text = std::fs::read_to_string(&out).map_err(|e| format!("读取场景失败：{e}"))?;
    let scene = cv_scene::parse_scene(&text).map_err(|e| format!("场景格式错误：{e}"))?;
    drop(text);
    // 读完即删临时场景文件（图纸文字不留在临时目录）。
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_dir(&tmp);
    if scene.stats.serialized == 0 && scene.entities.is_empty() {
        return Err(if scene.stats.skipped > 0 {
            format!(
                "这张图纸没有可显示的实体（{} 个实体类型暂不支持）",
                scene.stats.skipped
            )
        } else {
            "这张图纸没有可显示的实体".to_string()
        });
    }
    let flat = flatten::flatten(&scene);
    // 主图框选择也放在后台线程，避免加载完成瞬间在 UI 线程扫描百万图元造成卡顿。
    let main_sheet = pick_main_sheet(&scene, &flat);
    Ok((scene, flat, main_sheet))
}

/// 画布坐标系下的图层颜色适配（浅色/深色主题各自保证可读）。
fn adapt_color(rgb: [u8; 3], dark: bool) -> Color32 {
    let (r, g, b) = (rgb[0] as f32, rgb[1] as f32, rgb[2] as f32);
    let lum = 0.299 * r + 0.587 * g + 0.114 * b;
    if dark {
        if lum < 60.0 {
            // 黑/白线在深色画布上统一为浅栗白
            Color32::from_rgb(0xE8, 0xDA, 0xC8)
        } else {
            let k = 1.12;
            Color32::from_rgb(
                (r * k).min(255.0) as u8,
                (g * k).min(255.0) as u8,
                (b * k).min(255.0) as u8,
            )
        }
    } else if lum > 200.0 {
        Color32::from_rgb(0x33, 0x24, 0x1A)
    } else if lum < 40.0 {
        Color32::from_rgb(0x33, 0x24, 0x1A)
    } else {
        let k = 0.84;
        Color32::from_rgb((r * k) as u8, (g * k) as u8, (b * k) as u8)
    }
}

fn vsep(ui: &mut egui::Ui) {
    ui.add_space(2.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 18.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 0.0, ui.visuals().widgets.noninteractive.bg_stroke.color);
    ui.add_space(2.0);
}

impl eframe::App for CadviewApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.title_sent {
            self.title_sent = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(APP_NAME.to_owned()));
        }
        if !self.frame_ready {
            self.frame_ready = true;
            titlebar::enable_custom_frame(&ctx);
        }
        if self.theme_applied != Some(self.dark) {
            theme::apply(&ctx, self.dark);
            winbar::tint(theme::panel_rgb(self.dark), theme::text_rgb(self.dark));
            self.theme_applied = Some(self.dark);
        }
        if !self.first_frame_logged {
            self.first_frame_logged = true;
            self.rt
                .log(&format!("首帧完成 {} ms", self.rt.elapsed_ms()));
        }
        if let Some(r) = ctx.input(|i| i.viewport().inner_rect) {
            let sz = (r.width(), r.height());
            if (sz.0 - self.win_size.0).abs() > 2.0
                || (sz.1 - self.win_size.1).abs() > 2.0
            {
                if self.last_size_save.elapsed() > std::time::Duration::from_millis(800) {
                    self.win_size = sz;
                    self.last_size_save = std::time::Instant::now();
                    self.save_cfg();
                }
            }
        }

        self.poll_background(&ctx);
        if self.instance_rx.is_some() {
            // 空闲时也要定期醒来轮询管道消息（第二实例转交文件路径）。
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        if let Some(rx) = &self.instance_rx {
            let mut incoming: Vec<String> = Vec::new();
            while let Ok(p) = rx.try_recv() {
                if !p.is_empty() {
                    incoming.push(p);
                }
            }
            for p in incoming {
                self.start_load(PathBuf::from(p), &ctx);
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }

        // 拖放打开
        let mut dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        dropped.extend(titlebar::take_dropped_files());
        if let Some(p) = dropped.into_iter().next() {
            self.start_load(p, &ctx);
        }

        // 快捷键
        let typing = ctx.egui_wants_keyboard_input();
        if !typing {
            ctx.input(|i| {
                if i.key_pressed(egui::Key::F) || i.key_pressed(egui::Key::Home) {
                    self.pending_fit_bbox = None;
                    self.needs_fit = true;
                }
                if i.key_pressed(egui::Key::H) {
                    self.hand_tool = !self.hand_tool;
                    if self.hand_tool {
                        self.measure_kind = 0;
                        self.measure_pts.clear();
                    }
                }
                if i.key_pressed(egui::Key::Escape) {
                    self.hand_tool = false;
                }
                // 方向键平移（每次约 80 像素）
                let step = 80.0 / self.view.scale;
                if i.key_pressed(egui::Key::ArrowLeft) {
                    self.view.center[0] -= step;
                }
                if i.key_pressed(egui::Key::ArrowRight) {
                    self.view.center[0] += step;
                }
                if i.key_pressed(egui::Key::ArrowUp) {
                    self.view.center[1] += step;
                }
                if i.key_pressed(egui::Key::ArrowDown) {
                    self.view.center[1] -= step;
                }
                if i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals) {
                    self.view.zoom_at(1.25, [0.0, 0.0]);
                }
                if i.key_pressed(egui::Key::Minus) {
                    self.view.zoom_at(0.8, [0.0, 0.0]);
                }
                if i.key_pressed(egui::Key::M) {
                    self.measure_kind = if self.measure_kind == 1 { 0 } else { 1 };
                    self.measure_pts.clear();
                }
                if i.key_pressed(egui::Key::Escape) {
                    self.measure_pts.clear();
                    self.measure_kind = 0;
                }
                if i.modifiers.command && i.key_pressed(egui::Key::O) {
                    self.start_open_dialog(&ctx);
                }
                if i.modifiers.command && i.key_pressed(egui::Key::F) {
                    self.focus_search = true;
                }
            });
        }

        // ===== 自绘标题栏 =====
        self.title_bar(ui, &ctx);

        // ===== 工具栏（图标组，与 kurisuPDF 同风格） =====
        let has_scene = self.scene.is_some();
        let can_export =
            has_scene && !self.exporting && self.export_dialog_rx.is_none() && !self.loading;
        egui::Panel::top("toolbar")
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::symmetric(6, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);

                    if icons::button(ui, "open", "打开 DWG/DXF  (Ctrl+O)", true, false, ICON_BTN)
                        .clicked()
                    {
                        self.start_open_dialog(&ctx);
                    }
                    if !self.recent.is_empty() {
                        let recent = self.recent.clone();
                        let mut picked: Option<PathBuf> = None;
                        ui.menu_button("最近", |ui| {
                            for p in &recent {
                                let name = std::path::Path::new(p)
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or(p);
                                if ui.button(format!("{name}    {p}")).clicked() {
                                    picked = Some(PathBuf::from(p));
                                    ui.close();
                                }
                            }
                        });
                        if let Some(p) = picked {
                            self.start_load(p, &ctx);
                        }
                    }
                    if icons::button(
                        ui,
                        "fit_page",
                        "适应窗口  (F / 双击画布)",
                        has_scene,
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        self.pending_fit_bbox = None;
                        self.needs_fit = true;
                    }
                    vsep(ui);

                    if icons::button(
                        ui,
                        "sidebar",
                        "图层面板",
                        true,
                        self.show_layers,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        self.show_layers = !self.show_layers;
                        self.save_cfg();
                    }
                    if icons::button(ui, "list", "信息面板", true, self.show_info, ICON_BTN)
                        .clicked()
                    {
                        self.show_info = !self.show_info;
                        self.save_cfg();
                    }
                    vsep(ui);

                    let hand_tip = if self.hand_tool {
                        "手型平移（已开启，按 H 关闭）"
                    } else {
                        "手型平移（按 H 开启，Esc 关闭）"
                    };
                    if icons::button(
                        ui,
                        "mode_hand",
                        hand_tip,
                        self.scene.is_some(),
                        self.hand_tool,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        self.hand_tool = !self.hand_tool;
                        if self.hand_tool {
                            self.measure_kind = 0;
                            self.measure_pts.clear();
                        }
                    }
                    vsep(ui);

                    if icons::button(
                        ui,
                        "measure_len",
                        "测量两点距离  (M)",
                        has_scene,
                        self.measure_kind == 1,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        self.measure_kind = if self.measure_kind == 1 { 0 } else { 1 };
                        self.measure_pts.clear();
                    }
                    if icons::button(
                        ui,
                        "measure_area",
                        "面积/周长测量：逐点点击，围成多边形；右键退一点，Esc 退出",
                        has_scene,
                        self.measure_kind == 2,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        self.measure_kind = if self.measure_kind == 2 { 0 } else { 2 };
                        self.measure_pts.clear();
                    }
                    vsep(ui);

                    icons::paint(
                        ui.painter(),
                        egui::Rect::from_min_size(
                            ui.cursor().min + egui::vec2(2.0, 4.0),
                            egui::vec2(18.0, 18.0),
                        ),
                        "search",
                        ui.visuals().text_color(),
                    );
                    ui.add_space(20.0);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.search_query)
                            .desired_width(130.0)
                            .font(FontId::proportional(13.0))
                            .hint_text("查找文字 (Ctrl+F)"),
                    );
                    if self.focus_search {
                        resp.request_focus();
                        self.focus_search = false;
                    }
                    if resp.changed() {
                        self.run_search();
                    }
                    if icons::button(
                        ui,
                        "prev",
                        "上一个命中",
                        !self.search_hits.is_empty(),
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        self.jump_search(-1);
                    }
                    if icons::button(
                        ui,
                        "next",
                        "下一个命中",
                        !self.search_hits.is_empty(),
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        self.jump_search(1);
                    }
                    if !self.search_hits.is_empty() {
                        ui.label(
                            egui::RichText::new(format!(
                                "{}/{}",
                                self.search_current + 1,
                                self.search_hits.len()
                            ))
                            .size(12.0),
                        );
                    }
                    vsep(ui);

                    if icons::button(
                        ui,
                        "export",
                        "导出当前视图 PNG（所见即所得）",
                        has_scene,
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        self.start_view_png_export(&ctx);
                    }
                    if icons::button(ui, "photo", "导出 PNG 整图", can_export, false, ICON_BTN)
                        .clicked()
                    {
                        self.start_export("png", false, &ctx);
                    }
                    if icons::button(ui, "file", "导出 SVG 整图", can_export, false, ICON_BTN)
                        .clicked()
                    {
                        self.start_export("svg", false, &ctx);
                    }
                    if icons::button(ui, "pdf", "导出 PDF 整图", can_export, false, ICON_BTN)
                        .clicked()
                    {
                        self.start_export("pdf", false, &ctx);
                    }
                    if icons::button(
                        ui,
                        "pages",
                        "导出拆图 PDF（按图框多页）",
                        can_export,
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        self.start_export("pdf", true, &ctx);
                    }
                    vsep(ui);

                    let theme_icon = if self.dark { "theme_light" } else { "theme_dark" };
                    let theme_tip = if self.dark { "切换到浅色主题" } else { "切换到深色主题" };
                    if icons::button(ui, theme_icon, theme_tip, true, false, ICON_BTN).clicked() {
                        self.toggle_theme();
                    }
                    if icons::button(ui, "help", "帮助与关于  (F1)", true, false, ICON_BTN).clicked()
                    {
                        self.about_open = true;
                        if self.engine_info.is_none() {
                            self.engine_info = Some(match cv_engine::locate_sidecar() {
                                Some(exe) => cv_engine::run_version(&exe).map_err(|e| e.to_string()),
                                None => Err("找不到侧车 gocad.exe".to_string()),
                            });
                        }
                    }
                });
            });

        // ===== 底部状态栏 =====
        egui::Panel::bottom("statusbar")
            .exact_size(26.0)
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::symmetric(8, 3)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(f) = &self.file {
                        ui.label(
                            egui::RichText::new(
                                f.file_name()
                                    .map(|s| s.to_string_lossy().to_string())
                                    .unwrap_or_default(),
                            )
                            .size(12.0),
                        );
                        ui.separator();
                    }
                    if self.loading || self.exporting {
                        ui.spinner();
                    }
                    if let Some(err) = &self.error {
                        ui.colored_label(ui.visuals().error_fg_color, err);
                    } else {
                        ui.label(egui::RichText::new(&self.status).size(12.0));
                    }
                    if let Some(scene) = &self.scene {
                        let tch = scene
                            .stats
                            .by_kind
                            .get("tch_entities")
                            .copied()
                            .unwrap_or(0);
                        if tch > 0 {
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                "含天正对象，请导 T3 或 DXF",
                            );
                        }
                        if scene.stats.skipped > 0 {
                            let types: Vec<&str> = scene
                                .stats
                                .by_kind
                                .iter()
                                .filter(|(k, v)| k.starts_with("skipped_") && **v > 0)
                                .map(|(k, _)| k.trim_start_matches("skipped_"))
                                .collect();
                            let tip = if types.is_empty() {
                                String::new()
                            } else {
                                format!("（类型：{}）", types.join("、"))
                            };
                            let txt = format!(
                                "已跳过 {} 个实体类型暂不支持{}",
                                scene.stats.skipped, tip
                            );
                            let resp = ui.add(
                                egui::Label::new(
                                    egui::RichText::new(txt)
                                        .size(12.0)
                                        .color(ui.visuals().warn_fg_color),
                                )
                                .sense(egui::Sense::click()),
                            );
                            if resp.clicked() {
                                self.show_info = true;
                            }
                        }
                        if self.measure_kind == 1 && self.measure_pts.len() == 2 {
                            let d = cv_measure::distance(self.measure_pts[0], self.measure_pts[1]);
                            ui.colored_label(
                                ui.visuals().error_fg_color,
                                format!("距离 {d:.3}"),
                            );
                        } else if self.measure_kind == 2 && self.measure_pts.len() >= 3 {
                            let len = cv_measure::polyline_length(&self.measure_pts, true);
                            let area = cv_measure::polygon_area(&self.measure_pts);
                            ui.colored_label(
                                ui.visuals().error_fg_color,
                                format!("周长 {len:.3}  面积 {area:.3}"),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(format!("缩放 {:.3} px/单位", self.view.scale))
                                    .size(12.0),
                            );
                            ui.separator();
                            ui.label(
                                egui::RichText::new(format!(
                                    "中心 ({:.2}, {:.2})",
                                    self.view.center[0], self.view.center[1]
                                ))
                                .size(12.0),
                            );
                            if let Some(w) = self.cursor_world {
                                ui.separator();
                                ui.label(
                                    egui::RichText::new(format!("光标 ({:.2}, {:.2})", w[0], w[1]))
                                        .size(12.0),
                                );
                            }
                        });
                    }
                });
            });

        // ===== 左侧图层面板 =====
        let mut toggle_all = None;
        let mut isolate: Option<usize> = None;
        if self.show_layers && self.scene.is_some() {
            let panel_w = if self.layers_collapsed { 44.0 } else { 220.0 };
            egui::Panel::left("layers")
                .resizable(!self.layers_collapsed)
                .default_size(panel_w)
                .size_range(if self.layers_collapsed { 44.0..=44.0 } else { 180.0..=360.0 })
                .show(ui, |ui| {
                    if self.layers_collapsed {
                        ui.add_space(4.0);
                        ui.vertical_centered(|ui| {
                            if icons::button(ui, "layers", "展开图层面板", true, false, 30.0)
                                .clicked()
                            {
                                self.layers_collapsed = false;
                            }
                        });
                    } else {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.strong("图层");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("全部开").clicked() {
                                    toggle_all = Some(true);
                                }
                                if ui.small_button("全部关").clicked() {
                                    toggle_all = Some(false);
                                }
                                if ui.small_button("收窄").clicked() {
                                    self.layers_collapsed = true;
                                }
                            });
                        });
                        ui.add_space(2.0);
                        ui.separator();
                        egui::ScrollArea::vertical().show(ui, |ui| {
                        if let Some(scene) = &self.scene {
                            for (i, layer) in scene.layers.iter().enumerate() {
                                let vis = self.layers_visible.get(i).copied().unwrap_or(true);
                                ui.horizontal(|ui| {
                                    let mut v = vis;
                                    if ui.checkbox(&mut v, "").changed() {
                                        if let Some(slot) = self.layers_visible.get_mut(i) {
                                            *slot = v;
                                        }
                                    }
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(12.0, 12.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        rect,
                                        2.0,
                                        adapt_color(layer.color, self.dark),
                                    );
                                    let resp = ui
                                        .add(egui::Label::new(if layer.name.is_empty() {
                                            format!("图层 {i}")
                                        } else {
                                            layer.name.clone()
                                        }).sense(egui::Sense::click()))
                                        .on_hover_text("双击图层名：独显该层（再次双击恢复全部）");
                                    if resp.double_clicked() {
                                        isolate = Some(i);
                                    }
                                });
                            }
                        }
                        });
                    }
                });
            }
        if let Some(v) = toggle_all {
            for slot in &mut self.layers_visible {
                *slot = v;
            }
        }
        if let Some(idx) = isolate {
            let only_this = self
                .layers_visible
                .iter()
                .enumerate()
                .all(|(j, v)| if j == idx { *v } else { !*v });
            for (j, slot) in self.layers_visible.iter_mut().enumerate() {
                *slot = if only_this { true } else { j == idx };
            }
        }

        // ===== 右侧信息面板 =====
        if self.show_info && self.scene.is_some() {
            let info_w = if self.info_collapsed { 44.0 } else { 230.0 };
            egui::Panel::right("info")
                .resizable(!self.info_collapsed)
                .default_size(info_w)
                .size_range(if self.info_collapsed { 44.0..=44.0 } else { 180.0..=340.0 })
                .show(ui, |ui| {
                    if self.info_collapsed {
                        ui.add_space(4.0);
                        ui.vertical_centered(|ui| {
                            if icons::button(ui, "info", "展开图纸信息", true, false, 30.0)
                                .clicked()
                            {
                                self.info_collapsed = false;
                            }
                        });
                    } else {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.strong("图纸信息");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("收窄").clicked() {
                                    self.info_collapsed = true;
                                }
                            });
                        });
                        ui.add_space(2.0);
                        ui.separator();
                        egui::ScrollArea::vertical().show(ui, |ui| {
                        if let Some(scene) = &self.scene {
                            egui::Grid::new("info-grid")
                                .num_columns(2)
                                .striped(true)
                                .show(ui, |ui| {
                                    ui.label("版本");
                                    let vlabel = dwg_version_label(&scene.meta.dwg);
                                    ui.label(if vlabel.is_empty() {
                                        scene.meta.dwg.clone()
                                    } else {
                                        format!("{} · {}", scene.meta.dwg, vlabel)
                                    });
                                    ui.end_row();
                                    ui.label("单位");
                                    let unit_disp: &str = match scene.meta.units.as_str() {
                                        "" | "unit" => "未声明",
                                        "mm" => "毫米 (mm)",
                                        "m" => "米 (m)",
                                        "inch" | "in" => "英寸 (in)",
                                        other => other,
                                    };
                                    ui.label(unit_disp);
                                    ui.end_row();
                                    ui.label("实体数");
                                    ui.label(scene.stats.entities.to_string());
                                    ui.end_row();
                                    ui.label("已画 / 跳过");
                                    ui.label(format!(
                                        "{} / {}",
                                        scene.stats.serialized, scene.stats.skipped
                                    ));
                                    ui.end_row();
                                    ui.label("文本数");
                                    ui.label(scene.stats.texts.to_string());
                                    ui.end_row();
                                    ui.label("图层数");
                                    ui.label(scene.layers.len().to_string());
                                    ui.end_row();
                                    ui.label("图框数");
                                    ui.label(scene.sheets.len().to_string());
                                    ui.end_row();
                                    let tch = scene
                                        .stats
                                        .by_kind
                                        .get("tch_entities")
                                        .copied()
                                        .unwrap_or(0);
                                    if tch > 0 || scene.stats.proxy_entities > 0 {
                                        ui.label("天正/代理");
                                        ui.label(format!(
                                            "{} 个{}",
                                            tch.max(scene.stats.proxy_entities),
                                            if scene.stats.proxy_rendered > 0 {
                                                format!("（可显示 {}）", scene.stats.proxy_rendered)
                                            } else {
                                                String::new()
                                            }
                                        ));
                                        ui.end_row();
                                    }
                                });
                            if !scene.stats.tch_classes.is_empty() {
                                ui.separator();
                                ui.strong("第三方类名（CLASSES）");
                                for c in &scene.stats.tch_classes {
                                    ui.label(egui::RichText::new(c).size(12.0));
                                }
                            }
                            if !scene.stats.by_kind.is_empty() {
                                ui.separator();
                                ui.strong("按类型");
                                egui::Grid::new("kind-grid")
                                    .num_columns(2)
                                    .striped(true)
                                    .show(ui, |ui| {
                                        for (k, v) in &scene.stats.by_kind {
                                            ui.label(k);
                                            ui.label(v.to_string());
                                            ui.end_row();
                                        }
                                    });
                            }
                            if !scene.sheets.is_empty() {
                                ui.separator();
                                ui.strong("图框（点击跳转）");
                                for s in &scene.sheets {
                                    if ui
                                        .selectable_label(
                                            false,
                                            format!(
                                                "{} [{}]",
                                                s.name,
                                                s.bbox
                                                    .iter()
                                                    .map(|v| format!("{v:.0}"))
                                                    .collect::<Vec<_>>()
                                                    .join(", ")
                                            ),
                                        )
                                        .clicked()
                                    {
                                        self.pending_fit_bbox = Some(s.bbox);
                                    }
                                }
                            }
                        }
                        });
                    }
                });
            }

        // ===== 中央画布 =====
        egui::CentralPanel::default().show(ui, |ui| {
            let bg = ui.visuals().extreme_bg_color;
            let (response, painter) =
                ui.allocate_painter(ui.available_size(), egui::Sense::click_and_drag());
            let rect = response.rect;
            painter.rect_filled(rect, 0.0, bg);

            let vp = [rect.width() as f64, rect.height() as f64];
            if let Some(b) = self.pending_fit_bbox.take() {
                self.view = cv_render::fit_bbox(b, vp);
                self.needs_fit = false;
                self.last_interaction = std::time::Instant::now();
            } else if self.needs_fit {
                if let Some(scene) = &self.scene {
                    self.view = cv_render::fit_view(scene, vp);
                }
                self.needs_fit = false;
                self.last_interaction = std::time::Instant::now();
            }

            // 平移：中键拖动，或空格+左键拖动，或手型工具+左键拖动
            let space_down = ui.input(|i| i.key_down(egui::Key::Space));
            let panning = response.dragged_by(egui::PointerButton::Middle)
                || (space_down && response.dragged_by(egui::PointerButton::Primary))
                || (self.hand_tool && response.dragged_by(egui::PointerButton::Primary))
                || (self.measure_kind != 2 && response.dragged_by(egui::PointerButton::Secondary));
            if panning {
                let d = response.drag_delta();
                self.view.center[0] -= d.x as f64 / self.view.scale;
                self.view.center[1] += d.y as f64 / self.view.scale;
                self.last_interaction = std::time::Instant::now();
            }

            // 缩放：滚轮以光标为中心；双击适应全图
            // 正在拖动时忽略滚轮，避免与平移/框选同时触发
            if response.hovered() && !response.dragged() {
                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                if scroll.abs() > 0.01 {
                    if let Some(pos) = response.hover_pos() {
                        let anchor = [
                            (pos.x - rect.center().x) as f64,
                            (pos.y - rect.center().y) as f64,
                        ];
                        let factor = (scroll as f64 * 0.003).exp().clamp(0.5, 2.0);
                        self.view.zoom_at(factor, anchor);
                        self.last_interaction = std::time::Instant::now();
                    }
                }
            }
            if response.double_clicked() && self.measure_kind == 0 {
                self.pending_fit_bbox = None;
                self.needs_fit = true;
                self.last_interaction = std::time::Instant::now();
            }

            // 框选缩放（左键拖拽矩形；空格平移与测量模式除外）
            if self.measure_kind == 0 {
                if !space_down
                    && response.drag_started()
                    && ui.input(|i| i.pointer.primary_down())
                {
                    self.box_start = response.interact_pointer_pos();
                }
                if let Some(start) = self.box_start {
                    if let Some(cur) = response.interact_pointer_pos() {
                        let min = Pos2::new(start.x.min(cur.x), start.y.min(cur.y));
                        let max = Pos2::new(start.x.max(cur.x), start.y.max(cur.y));
                        let br = Rect::from_min_max(min, max);
                        let accent = ui.visuals().selection.bg_fill;
                        painter.rect_filled(br, 0.0, accent.gamma_multiply(0.12));
                        painter.rect_stroke(
                            br,
                            0.0,
                            Stroke::new(1.0, accent),
                            egui::StrokeKind::Middle,
                        );
                    }
                    if response.drag_stopped() {
                        if let Some(cur) = response.interact_pointer_pos() {
                            let min = Pos2::new(start.x.min(cur.x), start.y.min(cur.y));
                            let max = Pos2::new(start.x.max(cur.x), start.y.max(cur.y));
                            if max.x - min.x > 6.0 && max.y - min.y > 6.0 {
                                let to_rel = |p: Pos2| {
                                    [
                                        (p.x - rect.center().x) as f64,
                                        (p.y - rect.center().y) as f64,
                                    ]
                                };
                                let w1 = self.view.screen_to_world(to_rel(min));
                                let w2 = self.view.screen_to_world(to_rel(max));
                                let ww = (w2[0] - w1[0]).abs().max(1e-9);
                                let hh = (w2[1] - w1[1]).abs().max(1e-9);
                                self.view.center =
                                    [(w1[0] + w2[0]) / 2.0, (w1[1] + w2[1]) / 2.0];
                                self.view.scale = ((rect.width() as f64 / ww)
                                    .min(rect.height() as f64 / hh))
                                    .clamp(1e-3, 1e5);
                                self.last_interaction = std::time::Instant::now();
                            }
                        }
                        self.box_start = None;
                    }
                }
            } else {
                self.box_start = None;
            }

            // 光标世界坐标与测量端点吸附（容差 10 屏幕像素）
            let mut hover_world: Option<[f64; 2]> = None;
            let mut snap_pt: Option<[f64; 2]> = None;
            if let Some(pos) = response.hover_pos() {
                if rect.contains(pos) {
                    let rel = [
                        (pos.x - rect.center().x) as f64,
                        (pos.y - rect.center().y) as f64,
                    ];
                    let w = self.view.screen_to_world(rel);
                    hover_world = Some(w);
                    if self.measure_kind != 0 {
                        if let Some(flat) = &self.flat {
                            let tol = 10.0 / self.view.scale;
                            snap_pt = find_snap(flat, w, tol);
                        }
                    }
                }
            }
            self.cursor_world = hover_world;

            // 测量点击
            if self.measure_kind != 0 && response.clicked() {
                if let Some(w) = snap_pt.or(hover_world) {
                    if self.measure_kind == 1 {
                        if self.measure_pts.len() >= 2 {
                            self.measure_pts.clear();
                        }
                        self.measure_pts.push(w);
                    } else {
                        if self.measure_pts.len() >= 32 {
                            self.measure_pts.clear();
                        }
                        self.measure_pts.push(w);
                    }
                }
            }
            if self.measure_kind == 2 && response.secondary_clicked() {
                self.measure_pts.pop();
            }

            if let (Some(scene), Some(flat)) = (&self.scene, &self.flat) {
                let clip_painter = painter.with_clip_rect(rect);
                let center = rect.center();
                let view = self.view;
                let cull = rect.expand(8.0);

                // 视口范围（略扩 10% 留边），后续折线/文字/填充/点都只查这些块。
                let half_w = rect.width() as f64 / 2.0 / view.scale.max(1e-12);
                let half_h = rect.height() as f64 / 2.0 / view.scale.max(1e-12);
                // 只比视口多留 8 屏幕像素给线宽/字形边缘，避免 10% 留边把
                // 视口外一圈大量块实例也拉进查询与缓存。
                let margin_world = 8.0 / view.scale.max(1e-12);
                let vis_minx = view.center[0] - half_w - margin_world;
                let vis_maxx = view.center[0] + half_w + margin_world;
                let vis_miny = view.center[1] - half_h - margin_world;
                let vis_maxy = view.center[1] + half_h + margin_world;
                let vis_bbox = [vis_minx, vis_miny, vis_maxx, vis_maxy];

                // 只在真正拖动/缩放后的短时间内限制新块实例展开耗时；
                // 绘制预算固定不变，避免鼠标微动导致细节档反复切换、图元闪现。
                let recent_interaction =
                    self.last_interaction.elapsed() < std::time::Duration::from_millis(120);
                let fast_render = recent_interaction;
                let max_fills = 120usize;
                let max_points = 800usize;

                // 帧间缓存：同一视图/图层/主题/细节档位时直接复用已构建形状，
                // 鼠标移动、状态栏刷新等重绘不再重复 BVH 查询/投影/文字布局/填充三角化。
                let cache_key = FrameCacheKey {
                    center: [view.center[0].to_bits(), view.center[1].to_bits()],
                    scale: view.scale.to_bits(),
                    rect: [
                        rect.min.x.to_bits(),
                        rect.min.y.to_bits(),
                        rect.width().to_bits(),
                        rect.height().to_bits(),
                    ],
                    dark: self.dark,
                    layers_hash: hash_layers(&self.layers_visible),
                };
                let cache_hit = self
                    .frame_cache
                    .as_ref()
                    .map_or(false, |c| c.key == cache_key);
                if !cache_hit {
                    let mut shapes: Vec<egui::Shape> = Vec::new();
                    let scene_w =
                        (scene.meta.extmax[0] - scene.meta.extmin[0]).abs().max(1e-9);
                    let scene_h =
                        (scene.meta.extmax[1] - scene.meta.extmin[1]).abs().max(1e-9);
                    let visible_w = rect.width() as f64 / view.scale.max(1e-12);
                    let visible_h = rect.height() as f64 / view.scale.max(1e-12);
                    let zoom_factor = (scene_w / visible_w.max(1e-9))
                        .max(scene_h / visible_h.max(1e-9))
                        .max(1.0);
                    let geom_complexity = flat.polylines.len()
                        + flat
                            .lazy
                            .as_ref()
                            .map(|l| l.estimated_prims.min(10_000_000) as usize)
                            .unwrap_or(0);
                    let min_poly_px = if geom_complexity >= 500_000 {
                        (12.0 / (zoom_factor / 4.0).sqrt()).clamp(1.5, 12.0)
                    } else {
                        0.5
                    };
                    let rgb_of = |l: u16, c: Option<[u8; 3]>| -> [u8; 3] {
                        c.unwrap_or_else(|| {
                            scene
                                .layers
                                .get(l as usize)
                                .map(|x| x.color)
                                .unwrap_or([255, 255, 255])
                        })
                    };

                    // 块定义级本地几何缓存：同一块只展开一份本地几何，
                    // 视口内所有实例直接复用，按各自位置变换绘制；实例逐个绘制、不截断，
                    // 因此拖动时不会因“可见实例数变化”导致实体忽隐忽现。
                    let max_lazy_instances = 4096usize;
                    let lazy_items: Vec<flatten::LazyDrawItem> = match &flat.lazy {
                        Some(lazy) => {
                            let items = lazy.collect_visible(
                                scene,
                                vis_bbox,
                                view.scale,
                                min_poly_px,
                                max_lazy_instances,
                            );
                            for it in &items {
                                lazy.ensure_local(scene, it.key.block, it.key.part);
                            }
                            items
                        }
                        None => Vec::new(),
                    };

                    // 实心填充（HATCH solid）：先画填充，再画线；只处理视口相交块
                    draw_fills(
                        &mut shapes,
                        center,
                        &view,
                        scene,
                        flat,
                        vis_bbox,
                        max_fills,
                        self.dark,
                        &|l| self.layer_visible(l),
                        &rgb_of,
                    );
                    // 惰性块几何中的实心填充（本地几何 + 实例变换）
                    if !lazy_items.is_empty() {
                        if let Some(lazy) = &flat.lazy {
                            let cache = lazy.local_cache.borrow();
                            for item in &lazy_items {
                                let part = if item.key.part == 1 { 1u8 } else { 0u8 };
                                let Some(entry) = cache.get(&(item.key.block, part)) else {
                                    continue;
                                };
                                let xf = flatten::xf_from_bits(&item.key.xf);
                                let quota = lazy_item_quota(item.score, 80.0, 1, 16);
                                let mut item_drawn = 0usize;
                                for fill in &entry.fills {
                                    if item_drawn >= quota {
                                        break;
                                    }
                                    let wb = xf_bbox(&fill.bbox, &xf);
                                    if wb[2] < vis_minx
                                        || wb[0] > vis_maxx
                                        || wb[3] < vis_miny
                                        || wb[1] > vis_maxy
                                        || !self.layer_visible(fill.layer)
                                    {
                                        continue;
                                    }
                                    let world_loops: Vec<Vec<[f64; 2]>> = fill
                                        .loops
                                        .iter()
                                        .map(|lp| lp.iter().map(|p| xf.apply(*p)).collect())
                                        .collect();
                                    let world_fill = flatten::FlatFill {
                                        layer: fill.layer,
                                        color: fill.color,
                                        bbox: wb,
                                        loops: world_loops,
                                    };
                                    if draw_fill_one(
                                        &mut shapes,
                                        center,
                                        &view,
                                        &world_fill,
                                        self.dark,
                                        &rgb_of,
                                    ) {
                                        item_drawn += 1;
                                    }
                                }
                            }
                        }
                    }

                    // 折线（BVH 视口分块查询：视口外的块和项直接跳过，不参与投影）
                    // 按固定世界瓦片收集候选：每片配额固定，平移时同一瓦片内的
                    // 选中图元集合不随其它瓦片进出而改变，避免图元闪现/消失。
                    let tile_world = (RENDER_TILE_PX / view.scale.max(1e-12)).max(1e-9);
                    let mut poly_tiles: HashMap<(i64, i64), Vec<(f32, u32)>> = HashMap::new();
                    let mut poly_scanned = 0usize;
                    flat.poly_bvh.for_each_in_where(
                        vis_bbox,
                        |b| {
                            ((b[2] - b[0]) * view.scale)
                                .max((b[3] - b[1]) * view.scale)
                                >= min_poly_px
                        },
                        |idx| {
                            if poly_scanned >= 200_000 {
                                return;
                            }
                            poly_scanned += 1;
                            let pl = &flat.polylines[idx];
                            if !self.layer_visible(pl.layer)
                                || pl.bbox[2] < vis_minx
                                || pl.bbox[0] > vis_maxx
                                || pl.bbox[3] < vis_miny
                                || pl.bbox[1] > vis_maxy
                            {
                                return;
                            }
                            let screen_w = (pl.bbox[2] - pl.bbox[0]) * view.scale;
                            let screen_h = (pl.bbox[3] - pl.bbox[1]) * view.scale;
                            let score = screen_w.max(screen_h);
                            if score < min_poly_px {
                                return;
                            }
                            let tcx = (pl.bbox[0] + pl.bbox[2]) * 0.5;
                            let tcy = (pl.bbox[1] + pl.bbox[3]) * 0.5;
                            let key = (
                                (tcx / tile_world).floor() as i64,
                                (tcy / tile_world).floor() as i64,
                            );
                            poly_tiles
                                .entry(key)
                                .or_default()
                                .push((score as f32, idx as u32));
                        },
                    );
                    let mut poly_candidates: Vec<(f32, u32)> = Vec::new();
                    let mut tile_keys: Vec<(i64, i64)> = poly_tiles.keys().copied().collect();
                    tile_keys.sort_unstable();
                    for key in tile_keys {
                        let mut bucket = poly_tiles.remove(&key).unwrap_or_default();
                        if bucket.len() > POLY_TILE_QUOTA {
                            bucket.select_nth_unstable_by(POLY_TILE_QUOTA, |a, b| {
                                b.0.total_cmp(&a.0).then(a.1.cmp(&b.1))
                            });
                            bucket.truncate(POLY_TILE_QUOTA);
                        }
                        bucket.sort_unstable_by(|a, b| {
                            b.0.total_cmp(&a.0).then(a.1.cmp(&b.1))
                        });
                        poly_candidates.extend(bucket);
                    }
                    let mut screen_scratch: Vec<Pos2> = Vec::with_capacity(64);
                    for (_, idx) in poly_candidates {
                        let pl = &flat.polylines[idx as usize];
                        emit_flat_polyline(
                            &mut shapes,
                            &mut screen_scratch,
                            center,
                            &view,
                            cull,
                            scene,
                            pl,
                            &|l| self.layer_visible(l),
                            &|l, c| self.layer_color(scene, l, c),
                        );
                    }

                    // 惰性块几何折线（本地几何 + 实例变换；按实例屏幕尺寸固定配额）
                    if !lazy_items.is_empty() {
                        if let Some(lazy) = &flat.lazy {
                            let cache = lazy.local_cache.borrow();
                            for item in &lazy_items {
                                let part = if item.key.part == 1 { 1u8 } else { 0u8 };
                                let Some(entry) = cache.get(&(item.key.block, part)) else {
                                    continue;
                                };
                                let xf = flatten::xf_from_bits(&item.key.xf);
                                let quota = lazy_item_quota(item.score, 20.0, 2, 64);
                                let max_scan = (quota * 8).max(32).min(entry.polylines.len());
                                let mut item_drawn = 0usize;
                                for pl in entry.polylines.iter().take(max_scan) {
                                    if item_drawn >= quota {
                                        break;
                                    }
                                    let wb = xf_bbox(&pl.bbox, &xf);
                                    if wb[2] < vis_minx
                                        || wb[0] > vis_maxx
                                        || wb[3] < vis_miny
                                        || wb[1] > vis_maxy
                                    {
                                        continue;
                                    }
                                    let sw = ((wb[2] - wb[0]) * view.scale)
                                        .max((wb[3] - wb[1]) * view.scale);
                                    if sw < min_poly_px {
                                        continue;
                                    }
                                    if emit_xformed_polyline(
                                        &mut shapes,
                                        &mut screen_scratch,
                                        center,
                                        &view,
                                        cull,
                                        scene,
                                        pl,
                                        &xf,
                                        &|l| self.layer_visible(l),
                                        &|l, c| self.layer_color(scene, l, c),
                                    ) {
                                        item_drawn += 1;
                                    }
                                }
                            }
                        }

                        // 惰性块几何中的点（本地几何 + 实例变换）
                        if let Some(lazy) = &flat.lazy {
                            let cache = lazy.local_cache.borrow();
                            for item in &lazy_items {
                                let part = if item.key.part == 1 { 1u8 } else { 0u8 };
                                let Some(entry) = cache.get(&(item.key.block, part)) else {
                                    continue;
                                };
                                let xf = flatten::xf_from_bits(&item.key.xf);
                                let quota = lazy_item_quota(item.score, 80.0, 1, 16);
                                let mut item_drawn = 0usize;
                                for pt in &entry.points {
                                    if item_drawn >= quota {
                                        break;
                                    }
                                    let world = xf.apply(pt.at);
                                    if world[0] < vis_minx
                                        || world[0] > vis_maxx
                                        || world[1] < vis_miny
                                        || world[1] > vis_maxy
                                        || !self.layer_visible(pt.layer)
                                    {
                                        continue;
                                    }
                                    let s = view.world_to_screen(world);
                                    let p = center + Vec2::new(s[0], s[1]);
                                    if rect.expand(8.0).contains(p) {
                                        item_drawn += 1;
                                        let color = self.layer_color(scene, pt.layer, pt.color);
                                        shapes.push(egui::Shape::line_segment(
                                            [p - Vec2::new(4.0, 0.0), p + Vec2::new(4.0, 0.0)],
                                            Stroke::new(1.0, color),
                                        ));
                                        shapes.push(egui::Shape::line_segment(
                                            [p - Vec2::new(0.0, 4.0), p + Vec2::new(0.0, 4.0)],
                                            Stroke::new(1.0, color),
                                        ));
                                    }
                                }
                            }
                        }
                    }

                    // 点（视口内 + 每帧数量预算）
                    let mut drawn_points = 0usize;
                    flat.point_bvh.for_each_in_until(vis_bbox, |idx| {
                        if drawn_points >= max_points {
                            return false;
                        }
                        let pt = &flat.points[idx];
                        if !self.layer_visible(pt.layer)
                            || pt.at[0] < vis_minx
                            || pt.at[0] > vis_maxx
                            || pt.at[1] < vis_miny
                            || pt.at[1] > vis_maxy
                        {
                            return true;
                        }
                        let s = view.world_to_screen(pt.at);
                        let p = center + Vec2::new(s[0], s[1]);
                        if rect.expand(8.0).contains(p) {
                            drawn_points += 1;
                            let color = self.layer_color(scene, pt.layer, pt.color);
                            shapes.push(egui::Shape::line_segment(
                                [p - Vec2::new(4.0, 0.0), p + Vec2::new(4.0, 0.0)],
                                Stroke::new(1.0, color),
                            ));
                            shapes.push(egui::Shape::line_segment(
                                [p - Vec2::new(0.0, 4.0), p + Vec2::new(0.0, 4.0)],
                                Stroke::new(1.0, color),
                            ));
                        }
                        true
                    });

                    // 文字（BVH 视口分块 + 最小可读字号 + 每帧预算）
                    let min_text_px = if flat.texts.len() >= 200_000 { 12.0 } else { 5.0 };
                    // 文字同样按固定屏幕瓦片限额，避免平移时标签成批闪烁。
                    let mut text_tiles: HashMap<(i64, i64), Vec<(f32, u32)>> = HashMap::new();
                    let mut text_scanned = 0usize;
                    flat.text_bvh.for_each_in_where(
                        vis_bbox,
                        |b| (b[3] - b[1]) * view.scale >= min_text_px * 2.0,
                        |idx| {
                            if text_scanned >= 200_000 {
                                return;
                            }
                            text_scanned += 1;
                            let ft = &flat.texts[idx];
                            if !self.layer_visible(ft.layer)
                                || ft.bbox[2] < vis_minx
                                || ft.bbox[0] > vis_maxx
                                || ft.bbox[3] < vis_miny
                                || ft.bbox[1] > vis_maxy
                            {
                                return;
                            }
                            let size_px = ft.text.height.abs() * view.scale;
                            if !(size_px >= min_text_px) {
                                return;
                            }
                            let key = (
                                (ft.text.at[0] / tile_world).floor() as i64,
                                (ft.text.at[1] / tile_world).floor() as i64,
                            );
                            text_tiles
                                .entry(key)
                                .or_default()
                                .push((size_px as f32, idx as u32));
                        },
                    );
                    let mut text_candidates: Vec<(f32, u32)> = Vec::new();
                    let mut text_keys: Vec<(i64, i64)> = text_tiles.keys().copied().collect();
                    text_keys.sort_unstable();
                    for key in text_keys {
                        let mut bucket = text_tiles.remove(&key).unwrap_or_default();
                        if bucket.len() > TEXT_TILE_QUOTA {
                            bucket.select_nth_unstable_by(TEXT_TILE_QUOTA, |a, b| {
                                b.0.total_cmp(&a.0).then(a.1.cmp(&b.1))
                            });
                            bucket.truncate(TEXT_TILE_QUOTA);
                        }
                        bucket.sort_unstable_by(|a, b| {
                            b.0.total_cmp(&a.0).then(a.1.cmp(&b.1))
                        });
                        text_candidates.extend(bucket);
                    }
                    for (_, idx) in text_candidates {
                        let ft = &flat.texts[idx as usize];
                        let color = self.layer_color(scene, ft.layer, ft.color);
                        if let Some(shape) =
                            text_shape(&clip_painter, center, &view, &ft.text, color, min_text_px)
                        {
                            shapes.push(shape);
                        }
                    }
                    self.frame_cache = Some(FrameCache {
                        key: cache_key,
                        shapes,
                    });
                }
                if let Some(cache) = &self.frame_cache {
                    for shape in &cache.shapes {
                        clip_painter.add(shape.clone());
                    }
                }
                if fast_render {
                    ctx.request_repaint_after(std::time::Duration::from_millis(120));
                }

                // 查找命中高亮：只通过文字 BVH 查询视口内块，视口外命中完全不参与计算
                let hl_limit = 200usize;
                if !self.search_hit_set.is_empty() {
                    let current_idx = self
                        .search_hits
                        .get(self.search_current)
                        .map(|h| h.text_index);
                    let mut hl_drawn = 0usize;
                    flat.text_bvh.for_each_in_until(vis_bbox, |idx| {
                        if hl_drawn >= hl_limit {
                            return false;
                        }
                        if !self.search_hit_set.contains(&idx) {
                            return true;
                        }
                        let t = &flat.texts[idx].text;
                        let s = view.world_to_screen(t.at);
                        let p = center + Vec2::new(s[0], s[1]);
                        if !rect.expand(120.0).contains(p) {
                            return true;
                        }
                        hl_drawn += 1;
                        let size = (t.height * view.scale) as f32;
                        let h = size.clamp(8.0, 60.0);
                        let chars = t.text.chars().count().max(1) as f32;
                        let w_px = (chars * size * 0.62).clamp(16.0, 4000.0);
                        let (x0, x1) = match t.halign {
                            1 => (-w_px / 2.0, w_px / 2.0),
                            2 => (-w_px, 0.0),
                            _ => (0.0, w_px),
                        };
                        let (y0, y1) = match t.valign {
                            3 => (-h, 0.0),
                            2 => (-h / 2.0, h / 2.0),
                            _ => (-h, 0.0),
                        };
                        let ang = -(t.rotation as f32);
                        let (sa, ca) = ang.sin_cos();
                        let rot = |x: f32, y: f32| -> Pos2 {
                            p + Vec2::new(x * ca - y * sa, x * sa + y * ca)
                        };
                        let corners = vec![
                            rot(x0, y0),
                            rot(x1, y0),
                            rot(x1, y1),
                            rot(x0, y1),
                        ];
                        let col = if Some(idx) == current_idx {
                            Color32::from_rgba_unmultiplied(255, 120, 0, 80)
                        } else {
                            Color32::from_rgba_unmultiplied(255, 200, 0, 50)
                        };
                        clip_painter.add(egui::Shape::convex_polygon(
                            corners,
                            col,
                            Stroke::NONE,
                        ));
                        true
                    });
                }

                // 测量：已定点、橡皮筋预览、吸附标记与读数
                if !self.measure_pts.is_empty() || snap_pt.is_some() {
                    let accent = ui.visuals().selection.bg_fill;
                    let err_col = ui.visuals().error_fg_color;
                    let pts: Vec<Pos2> = self
                        .measure_pts
                        .iter()
                        .map(|w| {
                            let s = view.world_to_screen(*w);
                            center + Vec2::new(s[0], s[1])
                        })
                        .collect();
                    if let Some(snap) = snap_pt {
                        let s = view.world_to_screen(snap);
                        let sp = center + Vec2::new(s[0], s[1]);
                        clip_painter.rect_stroke(
                            Rect::from_center_size(sp, egui::vec2(10.0, 10.0)),
                            1.0,
                            Stroke::new(1.5, accent),
                            egui::StrokeKind::Middle,
                        );
                    }
                    let target = snap_pt.or(hover_world);
                    if self.measure_kind == 1 {
                        if let (Some(&first), Some(t)) = (self.measure_pts.first(), target) {
                            let s0 = view.world_to_screen(first);
                            let p0 = center + Vec2::new(s0[0], s0[1]);
                            let s1 = view.world_to_screen(t);
                            let p1 = center + Vec2::new(s1[0], s1[1]);
                            clip_painter.extend(egui::Shape::dashed_line(
                                &[p0, p1],
                                Stroke::new(1.0, accent),
                                4.0,
                                4.0,
                            ));
                        }
                        if pts.len() == 2 {
                            clip_painter
                                .line_segment([pts[0], pts[1]], Stroke::new(1.5, err_col));
                            let d = cv_measure::distance(self.measure_pts[0], self.measure_pts[1]);
                            let (delta, ang) = cv_measure::delta_and_angle(
                                self.measure_pts[0],
                                self.measure_pts[1],
                            );
                            let mid = Pos2::new(
                                (pts[0].x + pts[1].x) / 2.0,
                                (pts[0].y + pts[1].y) / 2.0,
                            );
                            clip_painter.text(
                                mid + Vec2::new(6.0, -6.0),
                                egui::Align2::LEFT_BOTTOM,
                                format!(
                                    "{d:.3}  ΔX {:.3}  ΔY {:.3}  {:.1}°",
                                    delta[0],
                                    delta[1],
                                    ang.to_degrees()
                                ),
                                FontId::proportional(13.0),
                                err_col,
                            );
                        }
                    } else if self.measure_kind == 2 {
                        // 面积/周长：已定折线 + 闭合边 + 到最后一点的虚线
                        if pts.len() >= 2 {
                            clip_painter.add(egui::Shape::line(
                                pts.clone(),
                                Stroke::new(1.5, err_col),
                            ));
                        }
                        if pts.len() >= 3 {
                            clip_painter.line_segment(
                                [pts[pts.len() - 1], pts[0]],
                                Stroke::new(1.0, accent),
                            );
                        }
                        if let (Some(&last_w), Some(t)) = (self.measure_pts.last(), target) {
                            let s0 = view.world_to_screen(last_w);
                            let p0 = center + Vec2::new(s0[0], s0[1]);
                            let s1 = view.world_to_screen(t);
                            let p1 = center + Vec2::new(s1[0], s1[1]);
                            clip_painter.extend(egui::Shape::dashed_line(
                                &[p0, p1],
                                Stroke::new(1.0, accent),
                                4.0,
                                4.0,
                            ));
                        }
                        if self.measure_pts.len() >= 3 {
                            let len = cv_measure::polyline_length(&self.measure_pts, true);
                            let area = cv_measure::polygon_area(&self.measure_pts);
                            let c = cv_measure::polygon_centroid(&self.measure_pts);
                            let s = view.world_to_screen(c);
                            let p = center + Vec2::new(s[0], s[1]);
                            clip_painter.text(
                                p,
                                egui::Align2::CENTER_CENTER,
                                format!("周长 {len:.3}\n面积 {area:.3}"),
                                FontId::proportional(13.0),
                                err_col,
                            );
                        }
                    }
                    for p in &pts {
                        clip_painter.circle_filled(*p, 3.0, accent);
                    }
                }
            } else {
                let msg = if self.loading {
                    "正在解析图纸…"
                } else {
                    "点击「打开」或把 DWG/DXF 拖进窗口"
                };
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    msg,
                    FontId::proportional(15.0),
                    ui.visuals().weak_text_color(),
                );
            }
        });

        // ===== 关于窗口 =====
        if self.about_open {
            let mut open = true;
            egui::Window::new("帮助与关于 KURISUcad")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.heading(APP_NAME);
                    ui.label(format!("版本 {}", env!("CARGO_PKG_VERSION")));
                    ui.label("绿色版 CAD 看图软件（DWG / DXF）");
                    ui.separator();
                    ui.strong("引擎");
                    match &self.engine_info {
                        Some(Ok(info)) => {
                            ui.label(format!("{} @ {}", info.engine, info.commit));
                            ui.label(format!("场景协议 schema {}", info.schema));
                            ui.label(format!("支持版本：{}", info.versions.join(" ")));
                            ui.label("AC1032 自 AutoCAD 2018 起沿用，覆盖 2018–2027+");
                        }
                        Some(Err(e)) => {
                            ui.colored_label(ui.visuals().error_fg_color, format!("引擎自检失败：{e}"));
                        }
                        None => {
                            ui.label("正在检查引擎…");
                        }
                    }
                    ui.separator();
                    ui.strong("快捷键与操作");
                    egui::Grid::new("help-keys")
                        .num_columns(2)
                        .striped(true)
                        .show(ui, |ui| {
                            for (k, d) in [
                                ("Ctrl+O", "打开图纸"),
                                ("中键 / 空格+左键 / 右键 / H手型工具", "平移"),
                                ("滚轮 / + -", "以光标为中心缩放"),
                                ("左键拖出矩形", "框选缩放"),
                                ("双击 / F / Home", "适应全图"),
                                ("H", "手型平移工具（Esc 退出）"),
                                ("M", "两点距离测量（端点吸附）"),
                                ("工具栏 measure_area", "面积/周长测量"),
                                ("Ctrl+F", "查找文字，上一个/下一个跳转"),
                                ("Esc", "退出测量 / 手型工具"),
                                ("F1", "本窗口"),
                            ] {
                                ui.label(k);
                                ui.label(d);
                                ui.end_row();
                            }
                        });
                    ui.separator();
                    ui.strong("天正 / 浩辰");
                    ui.label("普通 DWG/DXF 直接打开；含天正对象时：有代理图形按只读预览显示，");
                    ui.label("否则请在天正「图形导出」选 T3 格式后再看（见 docs\\tianzheng-haochen.md）。");
                    ui.separator();
                    ui.strong("运行信息");
                    ui.label(format!("数据目录：{}", self.rt.data_dir.display()));
                    ui.label("日志：data\\logs\\cadview-YYYYMMDD.log");
                    ui.separator();
                    ui.label("许可：go-cad Apache-2.0；Rust 依赖 MIT/Apache-2.0");
                    ui.label("图标：Tabler / Lucide / Phosphor");
                    ui.label("渲染后端：OpenGL (glow)，静态 CRT，不依赖 WebView2 / VC 运行库");
                });
            if !open {
                self.about_open = false;
            }
        }
    }
}

impl CadviewApp {
    fn layer_visible(&self, layer: u16) -> bool {
        self.layers_visible
            .get(layer as usize)
            .copied()
            .unwrap_or(true)
    }

    fn layer_color(&self, scene: &Scene, layer: u16, color: Option<[u8; 3]>) -> Color32 {
        let rgb = color.unwrap_or_else(|| {
            scene
                .layers
                .get(layer as usize)
                .map(|l| l.color)
                .unwrap_or([255, 255, 255])
        });
        adapt_color(rgb, self.dark)
    }
}

/// 多图框/多簇图纸：按图元落点数量选出主体图框（初始取景用）。
/// 画一条屏幕折线：dash 为像素长度 pattern（正=实段，负=空段；None 为实线）。
fn draw_polyline(
    shapes: &mut Vec<egui::Shape>,
    screen: &[Pos2],
    color: Color32,
    width: f32,
    dash: Option<&[f32]>,
) {
    let Some(pat) = dash else {
        shapes.push(egui::Shape::line(screen.to_vec(), Stroke::new(width, color)));
        return;
    };
    if pat.is_empty() || screen.len() < 2 {
        return;
    }
    // 零长度实段（点线）给最小可见长度，避免死循环。
    let lens: Vec<f32> = pat
        .iter()
        .map(|v| if v.abs() < 0.5 { 1.0 } else { v.abs() })
        .collect();
    let mut idx = 0usize;
    let mut remaining = lens[0];
    for seg in screen.windows(2) {
        let a = seg[0];
        let b = seg[1];
        let d = b - a;
        let len = d.length();
        if len <= 1e-6 {
            continue;
        }
        let dir = d / len;
        let mut t = 0.0f32;
        let mut guard = 0usize;
        while t < len - 1e-4 && guard < 100_000 {
            guard += 1;
            let step = remaining.min(len - t);
            if pat[idx % pat.len()] >= 0.0 {
                let p0 = a + dir * t;
                let p1 = a + dir * (t + step);
                shapes.push(egui::Shape::line_segment(
                    [p0, p1],
                    Stroke::new(width, color),
                ));
            }
            t += step;
            remaining -= step;
            if remaining <= 1e-4 {
                idx += 1;
                remaining = lens[idx % lens.len()];
            }
        }
    }
}

/// 没有图框时返回 None（走全图范围）。
fn pick_main_sheet(scene: &Scene, flat: &flatten::FlatScene) -> Option<[f64; 4]> {
    if scene.sheets.len() <= 1 {
        return None;
    }
    let mut counts = vec![0usize; scene.sheets.len()];
    let inside = |p: [f64; 2], b: &[f64; 4]| {
        p[0] >= b[0] && p[0] <= b[2] && p[1] >= b[1] && p[1] <= b[3]
    };
    // 单次遍历图元，对包含代表点的图框计数（保持在后台线程执行）。
    for pl in &flat.polylines {
        if let Some(&p) = pl.pts.first() {
            for (i, s) in scene.sheets.iter().enumerate() {
                if inside(p, &s.bbox) {
                    counts[i] += 1;
                }
            }
        }
    }
    for t in &flat.texts {
        for (i, s) in scene.sheets.iter().enumerate() {
            if inside(t.text.at, &s.bbox) {
                counts[i] += 1;
            }
        }
    }
    for pt in &flat.points {
        for (i, s) in scene.sheets.iter().enumerate() {
            if inside(pt.at, &s.bbox) {
                counts[i] += 1;
            }
        }
    }
    let best = counts
        .iter()
        .enumerate()
        .filter(|(_, &c)| c > 0)
        .max_by_key(|(_, &c)| c)
        .map(|(i, _)| i);
    best.map(|i| scene.sheets[i].bbox)
}

/// DWG 文件头版本 → 对应 AutoCAD 年份说明。
/// AutoCAD 2018 引入 AC1032 后未再换格式，2019–2027+ 的存盘同为 AC1032。
fn dwg_version_label(v: &str) -> &'static str {
    match v {
        "AC1004" => "R9",
        "AC1006" => "R10",
        "AC1009" => "R11/R12",
        "AC1012" => "R13",
        "AC1014" => "R14",
        "AC1015" => "2000",
        "AC1018" => "2004",
        "AC1021" => "2007",
        "AC1024" => "2010",
        "AC1027" => "2013",
        "AC1032" => "2018 起（2018–2027+ 同格式）",
        _ => "",
    }
}

/// 实心填充：用 lyon 的 even-odd 填充三角化，按图层颜色半透明填充。
fn draw_fills(
    shapes: &mut Vec<egui::Shape>,
    center: Pos2,
    view: &View,
    scene: &Scene,
    flat: &flatten::FlatScene,
    vis_bbox: [f64; 4],
    max_fills: usize,
    dark: bool,
    visible: &dyn Fn(u16) -> bool,
    rgb_of: &dyn Fn(u16, Option<[u8; 3]>) -> [u8; 3],
) {
    let _ = scene;
    let mut candidates: Vec<u32> = Vec::new();
    flat.fill_bvh.for_each_in_until(vis_bbox, |idx| {
        if candidates.len() >= max_fills * 4 {
            return false;
        }
        let fill = &flat.fills[idx];
        if visible(fill.layer) {
            candidates.push(idx as u32);
        }
        true
    });
    if candidates.len() > max_fills {
        // 按屏幕面积优先保留大的填充
        candidates.select_nth_unstable_by(max_fills, |&a, &b| {
            let sa = (flat.fills[a as usize].bbox[2] - flat.fills[a as usize].bbox[0])
                * (flat.fills[a as usize].bbox[3] - flat.fills[a as usize].bbox[1]);
            let sb = (flat.fills[b as usize].bbox[2] - flat.fills[b as usize].bbox[0])
                * (flat.fills[b as usize].bbox[3] - flat.fills[b as usize].bbox[1]);
            sb.total_cmp(&sa)
        });
        candidates.truncate(max_fills);
    }
    let mut drawn = 0usize;
    for idx in candidates {
        if drawn >= max_fills {
            break;
        }
        let fill = &flat.fills[idx as usize];
        if fill.bbox[2] < vis_bbox[0]
            || fill.bbox[0] > vis_bbox[2]
            || fill.bbox[3] < vis_bbox[1]
            || fill.bbox[1] > vis_bbox[3]
        {
            continue;
        }
        if draw_fill_one(shapes, center, view, fill, dark, rgb_of) {
            drawn += 1;
        }
    }
}

/// 单个实心填充三角化并写入形状列表。
fn draw_fill_one(
    shapes: &mut Vec<egui::Shape>,
    center: Pos2,
    view: &View,
    fill: &flatten::FlatFill,
    dark: bool,
    rgb_of: &dyn Fn(u16, Option<[u8; 3]>) -> [u8; 3],
) -> bool {
    use lyon_tessellation::{
        BuffersBuilder, FillOptions, FillTessellator, FillVertex, VertexBuffers,
    };
    let mut tess = FillTessellator::new();
    let mut builder = lyon_path::Path::builder();
    for lp in &fill.loops {
        let mut it = lp.iter();
        let Some(p0) = it.next() else { continue };
        let s0 = view.world_to_screen(*p0);
        builder.begin(lyon_path::math::point(center.x + s0[0], center.y + s0[1]));
        for p in it {
            let s = view.world_to_screen(*p);
            builder.line_to(lyon_path::math::point(center.x + s[0], center.y + s[1]));
        }
        builder.end(true);
    }
    let path = builder.build();
    let mut buffers: VertexBuffers<lyon_path::math::Point, u32> = VertexBuffers::new();
    if tess
        .tessellate_path(
            &path,
            &FillOptions::even_odd(),
            &mut BuffersBuilder::new(&mut buffers, |v: FillVertex| v.position()),
        )
        .is_err()
    {
        return false;
    }
    if buffers.indices.is_empty() {
        return false;
    }
    let c = adapt_color(rgb_of(fill.layer, fill.color), dark);
    let col = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 110);
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(buffers.vertices.len());
    for p in &buffers.vertices {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: egui::pos2(p.x, p.y),
            uv: egui::epaint::WHITE_UV,
            color: col,
        });
    }
    mesh.indices.extend_from_slice(&buffers.indices);
    shapes.push(egui::Shape::mesh(mesh));
    true
}

/// 单个块实例的绘制配额：按实例屏幕包围盒尺寸线性缩放并限幅。
/// 只依赖自身尺寸（平移时不变），避免可见实例数量变化导致图元闪烁。
fn lazy_item_quota(score: f32, div: f64, min: usize, max: usize) -> usize {
    let n = ((score.max(0.0) as f64) / div).round() as usize;
    n.clamp(min, max)
}

/// 用实例变换把本地包围盒转到世界坐标。
fn xf_bbox(bbox: &[f64; 4], xf: &cv_render::Xform) -> [f64; 4] {
    let pts = [
        [bbox[0], bbox[1]],
        [bbox[2], bbox[1]],
        [bbox[2], bbox[3]],
        [bbox[0], bbox[3]],
    ];
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for p in pts {
        let q = xf.apply(p);
        b[0] = b[0].min(q[0]);
        b[1] = b[1].min(q[1]);
        b[2] = b[2].max(q[0]);
        b[3] = b[3].max(q[1]);
    }
    b
}

/// 把块本地坐标折线经实例变换投影到屏幕并写入形状列表。
#[allow(clippy::too_many_arguments)]
fn emit_xformed_polyline(
    shapes: &mut Vec<egui::Shape>,
    screen_scratch: &mut Vec<Pos2>,
    center: Pos2,
    view: &View,
    cull: Rect,
    scene: &Scene,
    pl: &flatten::FlatPolyline,
    xf: &cv_render::Xform,
    visible: &dyn Fn(u16) -> bool,
    color_of: &dyn Fn(u16, Option<[u8; 3]>) -> Color32,
) -> bool {
    if !visible(pl.layer) {
        return false;
    }
    let color = color_of(pl.layer, pl.color);
    let screen = screen_scratch;
    screen.clear();
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for p in &pl.pts {
        let w = xf.apply(*p);
        let s = view.world_to_screen(w);
        let sp = Pos2::new(center.x + s[0], center.y + s[1]);
        if !sp.x.is_finite() || !sp.y.is_finite() {
            continue;
        }
        min.x = min.x.min(sp.x);
        min.y = min.y.min(sp.y);
        max.x = max.x.max(sp.x);
        max.y = max.y.max(sp.y);
        screen.push(sp);
    }
    if screen.len() < 2 {
        return false;
    }
    let bbox = Rect::from_min_max(Pos2::new(min.x, min.y), Pos2::new(max.x, max.y));
    if !cull.intersects(bbox) {
        return false;
    }
    if bbox.width() < 0.5 && bbox.height() < 0.5 {
        return false;
    }
    let layer = scene.layers.get(pl.layer as usize);
    let lt_name = pl
        .linetype
        .as_deref()
        .unwrap_or_else(|| layer.map(|l| l.linetype.as_str()).unwrap_or("CONTINUOUS"));
    let lw = pl
        .lineweight
        .filter(|v| *v > 0.0)
        .or_else(|| layer.map(|l| l.lineweight).filter(|v| *v > 0.0))
        .unwrap_or(-3.0);
    let w = cv_render::lineweight_px(lw);
    let dash = cv_render::linetype_pattern(lt_name)
        .map(|p| cv_render::dash_px(&p, view.scale));
    draw_polyline(shapes, screen, color, w, dash.as_deref());
    true
}

/// 把一条世界坐标折线投影到屏幕并写入形状列表（视口外直接跳过）。
fn emit_flat_polyline(
    shapes: &mut Vec<egui::Shape>,
    screen_scratch: &mut Vec<Pos2>,
    center: Pos2,
    view: &View,
    cull: Rect,
    scene: &Scene,
    pl: &flatten::FlatPolyline,
    visible: &dyn Fn(u16) -> bool,
    color_of: &dyn Fn(u16, Option<[u8; 3]>) -> Color32,
) -> bool {
    if !visible(pl.layer) {
        return false;
    }
    let color = color_of(pl.layer, pl.color);
    let screen = screen_scratch;
    screen.clear();
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for w in &pl.pts {
        let s = view.world_to_screen(*w);
        let p = Pos2::new(center.x + s[0], center.y + s[1]);
        if !p.x.is_finite() || !p.y.is_finite() {
            continue;
        }
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
        screen.push(p);
    }
    if screen.len() < 2 {
        return false;
    }
    let bbox = Rect::from_min_max(Pos2::new(min.x, min.y), Pos2::new(max.x, max.y));
    if !cull.intersects(bbox) {
        return false;
    }
    if bbox.width() < 0.5 && bbox.height() < 0.5 {
        return false;
    }
    let layer = scene.layers.get(pl.layer as usize);
    let lt_name = pl
        .linetype
        .as_deref()
        .unwrap_or_else(|| layer.map(|l| l.linetype.as_str()).unwrap_or("CONTINUOUS"));
    let lw = pl
        .lineweight
        .filter(|v| *v > 0.0)
        .or_else(|| layer.map(|l| l.lineweight).filter(|v| *v > 0.0))
        .unwrap_or(-3.0);
    let w = cv_render::lineweight_px(lw);
    let dash = cv_render::linetype_pattern(lt_name)
        .map(|p| cv_render::dash_px(&p, view.scale));
    draw_polyline(shapes, screen, color, w, dash.as_deref());
    true
}

/// 测量吸附：只在光标附近查询 BVH，避免遍历全图百万级候选点。
fn find_snap(flat: &flatten::FlatScene, w: [f64; 2], tol: f64) -> Option<[f64; 2]> {
    if !(tol > 0.0 && tol.is_finite()) {
        return None;
    }
    let tol2 = tol * tol;
    let mut best: Option<([f64; 2], f64)> = None;
    let mut consider = |p: [f64; 2]| {
        let dx = p[0] - w[0];
        let dy = p[1] - w[1];
        let d2 = dx * dx + dy * dy;
        if d2 <= tol2 && best.map_or(true, |(_, bd)| d2 < bd) {
            best = Some((p, d2));
        }
    };
    let q = [w[0] - tol, w[1] - tol, w[0] + tol, w[1] + tol];
    flat.poly_bvh.for_each_in(q, |idx| {
        let pts = &flat.polylines[idx].pts;
        if let Some(p) = pts.first() {
            consider(*p);
        }
        if pts.len() > 1 {
            if let Some(p) = pts.last() {
                consider(*p);
            }
        }
    });
    flat.text_bvh.for_each_in(q, |idx| consider(flat.texts[idx].text.at));
    flat.point_bvh.for_each_in(q, |idx| consider(flat.points[idx].at));
    best.map(|(p, _)| p)
}

fn text_shape(
    painter: &egui::Painter,
    center: Pos2,
    view: &View,
    t: &Text,
    color: Color32,
    min_px: f64,
) -> Option<egui::Shape> {
    if t.text.trim().is_empty() {
        return None;
    }
    let size_px = t.height * view.scale;
    if !(size_px >= min_px) {
        return None;
    }
    // 超过上限时不再整条丢弃（否则放大后标注文字全消失），改为夹取到
    // 安全字号；超出视口的文字已由 BVH 剔除，不会再出现百万级文字布局。
    let draw_px = size_px.min(400.0) as f32;
    let s = view.world_to_screen(t.at);
    let pos = Pos2::new(center.x + s[0], center.y + s[1]);
    let font = FontId::proportional(draw_px);
    let h_align = match t.halign {
        1 => egui::Align::Center,
        2 => egui::Align::Max,
        _ => egui::Align::Min,
    };
    let v_align = match t.valign {
        2 => egui::Align::Center,
        3 => egui::Align::Min,
        _ => egui::Align::Max,
    };
    let align = egui::Align2([h_align, v_align]);
    if t.rotation.abs() < 1e-4 {
        let galley = painter.layout_no_wrap(t.text.clone(), font, color);
        if galley.is_empty() {
            return None;
        }
        let rect = align.anchor_size(pos, galley.size());
        Some(egui::Shape::galley(rect.min, galley, color))
    } else {
        let galley = painter.layout(t.text.clone(), font, color, f32::INFINITY);
        if galley.is_empty() {
            return None;
        }
        let mut ts = egui::epaint::TextShape::new(pos, galley, color);
        ts.angle = -(t.rotation as f32);
        Some(egui::Shape::Text(ts))
    }
}

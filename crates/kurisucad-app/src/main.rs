//! kurisucad 主程序（egui / eframe 0.38，glow/OpenGL 后端）。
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
use kurisu_ui::icons;
#[allow(dead_code)]

use kurisucad_flatten as flatten;
mod bench;
mod commands;
mod instance;
mod markup;
mod pdf_export;
mod runtime;
mod tabs;
use kurisu_ui::theme;
#[allow(dead_code)]
mod titlebar;
mod view3d;
#[allow(dead_code)]
mod winbar;

use commands::Cmd;
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Stroke, Vec2};
use kurisucad_core::{Scene, Text, View};
use kurisucad_mesh::scene::{multiply_mat4, IDENTITY_MAT4};
use std::collections::{HashMap, HashSet};
use std::hash::Hasher;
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
    // 自动验收模式（KURISU_BENCH）独占运行，不参与单实例转交。
    let bench_mode = std::env::var("KURISU_BENCH")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);
    let forward = initial_file
        .as_ref()
        .map(|p| p.to_string_lossy().to_string());
    let (instance_rx, forwarded) = if bench_mode {
        (None, false)
    } else {
        match instance::acquire(forward.as_deref()) {
            instance::Outcome::Forwarded => (None, true),
            instance::Outcome::Server(rx) => (Some(rx), false),
            instance::Outcome::Unavailable => (None, false),
        }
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
            let cjk_ok = setup_fonts(&cc.egui_ctx);
            let mut app = CadviewApp::new(
                rt,
                cfg,
                initial_file,
                instance_rx,
                cc.egui_ctx.clone(),
                cjk_ok,
            );
            if let Ok(out) = std::env::var("KURISU_BENCH") {
                if !out.trim().is_empty() {
                    app.bench = Some(bench::BenchState::from_env(PathBuf::from(out.trim())));
                }
            }
            Ok(Box::new(app))
        }),
    );
    instance::cleanup_token();
    res
}

/// 预设字体库：优先加载系统自带的西文/等宽/CJK 字体（不内嵌，控制体积）。
/// 注册后：Proportional = [sans, 内置…, cjk]，Monospace = [mono, 内置…, cjk]。
/// egui 按字形逐个回退——拉丁字形用 sans，CJK 字形自动落到 cjk；
/// SHX 工程字体（simplex/txt 等）按 Monospace 渲染。返回是否找到 CJK 字体。
fn setup_fonts(ctx: &egui::Context) -> bool {
    let sans_candidates = [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
    ];
    let mono_candidates = [
        r"C:\Windows\Fonts\consola.ttf",
        r"C:\Windows\Fonts\cour.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        "/System/Library/Fonts/Menlo.ttc",
    ];
    let cjk_candidates = [
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyh.ttf",
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\simsun.ttc",
        r"C:\Windows\Fonts\Deng.ttf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/share/fonts/truetype/arphic/uming.ttc",
        "/System/Library/Fonts/PingFang.ttc",
    ];

    let mut fonts = egui::FontDefinitions::default();
    let mut cjk_ok = false;
    for (name, candidates) in [
        ("sans", &sans_candidates[..]),
        ("mono", &mono_candidates[..]),
        ("cjk", &cjk_candidates[..]),
    ] {
        for path in candidates {
            if let Ok(bytes) = std::fs::read(path) {
                if bytes.is_empty() {
                    continue;
                }
                fonts.font_data.insert(
                    name.to_string(),
                    std::sync::Arc::new(egui::FontData::from_owned(bytes)),
                );
                if name == "cjk" {
                    cjk_ok = true;
                }
                break;
            }
        }
    }
    // Proportional：优先 sans（西文更清晰），cjk 作为 CJK 字形回落。
    if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        if fonts.font_data.contains_key("sans") {
            fam.insert(0, "sans".into());
        }
        if fonts.font_data.contains_key("cjk") && !fam.contains(&"cjk".into()) {
            fam.push("cjk".into());
        }
    }
    // Monospace：优先 mono（SHX 工程字体替代），cjk 作为 CJK 字形回落。
    if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
        if fonts.font_data.contains_key("mono") {
            fam.insert(0, "mono".into());
        }
        if fonts.font_data.contains_key("cjk") && !fam.contains(&"cjk".into()) {
            fam.push("cjk".into());
        }
    }
    ctx.set_fonts(fonts);
    cjk_ok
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
    let color = egui::ColorImage::from_rgba_unmultiplied([*w as usize, *h as usize], rgba);
    Some(ctx.load_texture("app_icon", color, egui::TextureOptions::LINEAR))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FrameCacheKey {
    center: [u64; 2],
    scale: u64,
    rect: [u32; 4],
    dark: bool,
    ppp: u32,
    layers_hash: u64,
}

/// 帧间缓存：同一视图/图层/主题/细节档位下复用已构建的 egui 形状，
/// 避免每次重绘都重新查询 BVH、投影、布局文字和三角化填充。
struct FrameCache {
    key: FrameCacheKey,
    shapes: std::sync::Arc<Vec<egui::Shape>>,
    /// 本帧填充数量触顶被截断（max_fills）。
    fills_truncated: bool,
    /// 本帧点数量触顶被截断（max_points）。
    points_truncated: bool,
}

/// AutoCAD 标准索引色（ACI 1–9 + 常用扩展）预置标亮色：(名称, RGB)。
pub(crate) const MORANDI_COLORS: &[(&str, [u8; 3])] = &[
    ("红", [255, 0, 0]),
    ("橙", [255, 127, 0]),
    ("黄", [255, 255, 0]),
    ("绿", [0, 255, 0]),
    ("青", [0, 255, 255]),
    ("蓝", [0, 0, 255]),
    ("品红", [255, 0, 255]),
    ("紫", [127, 0, 255]),
    ("棕", [101, 67, 33]),
    ("白", [255, 255, 255]),
    ("黄绿", [127, 255, 0]),
    ("天蓝", [135, 206, 250]),
];

/// 图层线型覆盖候选（线型名, 显示名）。
const LINETYPE_OPTIONS: &[(&str, &str)] = &[
    ("CONTINUOUS", "连续"),
    ("DASHED", "虚线"),
    ("HIDDEN", "隐藏"),
    ("CENTER", "中心线"),
    ("DASHDOT", "点画线"),
    ("DOT", "点线"),
    ("DIVIDE", "双点画线"),
    ("BORDER", "边界"),
    ("PHANTOM", "幻影"),
];

/// 图层线宽覆盖候选（显示名, 1/100 mm）。
const LINEWEIGHT_OPTIONS: &[(&str, f32)] = &[
    ("0.13 mm", 13.0),
    ("0.18 mm", 18.0),
    ("0.25 mm", 25.0),
    ("0.35 mm", 35.0),
    ("0.50 mm", 50.0),
    ("0.70 mm", 70.0),
    ("1.00 mm", 100.0),
    ("1.40 mm", 140.0),
    ("2.00 mm", 200.0),
];

/// 单个图层在预设中的显示状态（按图层名匹配，跨文件复用）。
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct PresetLayer {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    linetype: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lineweight: Option<f32>,
}

/// 一套可保存/加载的图层显示状态预设。
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct LayerPreset {
    name: String,
    layers: Vec<PresetLayer>,
}

/// 读取 data/layer-presets.json（数组）；缺失或损坏时返回空。
fn load_layer_presets(data_dir: &std::path::Path) -> Vec<LayerPreset> {
    let path = data_dir.join("layer-presets.json");
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<LayerPreset>>(&t).ok())
        .unwrap_or_default()
}

/// 写入 data/layer-presets.json。
fn save_layer_presets(data_dir: &std::path::Path, presets: &[LayerPreset]) -> Result<(), String> {
    let path = data_dir.join("layer-presets.json");
    let text = serde_json::to_string_pretty(presets).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn hash_layers(
    visible: &[bool],
    overrides: &[Option<[u8; 3]>],
    linetype_overrides: &[Option<String>],
    lineweight_overrides: &[Option<f32>],
    gray_mode: bool,
) -> u64 {
    use std::hash::Hash;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    visible.hash(&mut h);
    overrides.hash(&mut h);
    linetype_overrides.hash(&mut h);
    for v in lineweight_overrides {
        v.map(|f| f.to_bits()).hash(&mut h);
    }
    gray_mode.hash(&mut h);
    h.finish()
}

struct LoadResult {
    path: PathBuf,
    res: Result<(Scene, flatten::FlatScene, Option<[f64; 4]>), String>,
    /// 三维网格场景（mesh 格式非 None 时）。
    mesh: Option<kurisucad_mesh::MeshScene>,
}

struct ExportResult {
    tab_id: u64,
    path: PathBuf,
    res: Result<(), String>,
}

struct ExportDialogPick {
    tab_id: u64,
    file: PathBuf,
    fmt: &'static str,
    sheets: bool,
    layout: Option<String>,
    out: Option<PathBuf>,
}

struct ViewPngPick {
    tab_id: u64,
    out: Option<PathBuf>,
}

/// 当前视图/窗口 PDF 导出规格：已解析好的世界窗口、纸张毫米尺寸与比例尺。
#[derive(Clone)]
struct PdfWindowSpec {
    window: [f64; 4],
    paper_mm: (f32, f32),
    /// Some(N) = 1:N；None = 自动适配图幅
    scale_denom: Option<f64>,
    /// 状态栏/日志描述，例如 "A3 横向 1:100"
    desc: String,
    view_label: &'static str,
}

struct ViewPdfPick {
    tab_id: u64,
    file: PathBuf,
    layout: Option<String>,
    spec: PdfWindowSpec,
    out: Option<PathBuf>,
}

/// 单击位置有多个重叠对象时弹出的选择菜单。
#[derive(Clone)]
struct PickMenuItem {
    sel: markup::Selection,
    label: String,
}

#[derive(Clone)]
struct PickMenu {
    pos: Pos2,
    items: Vec<PickMenuItem>,
    just_opened: bool,
}

/// 左键拖拽框选模式：框选实体（默认）或框选缩放（Shift+拖拽）。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum BoxMode {
    #[default]
    Select,
    Zoom,
}

/// 每个标签页一份完整文档状态：场景、视图、图层显隐、查找和测量互不影响。
struct TabState {
    id: u64,
    file: Option<PathBuf>,
    /// None = 模型空间；Some(i) = scene.layouts[i] 图纸空间布局。
    layout: Option<usize>,
    scene: Option<Scene>,
    flat: Option<flatten::FlatScene>,
    /// 模型空间展平结果（在图纸空间查看时为视口提供模型内容）。
    model_flat: Option<flatten::FlatScene>,
    view: View,
    layers_visible: Vec<bool>,
    /// 图层指定显示色/标亮色（None=按图层原色；有值则始终以该色显示，灰显模式不影响）。
    layers_color_override: Vec<Option<[u8; 3]>>,
    /// 图层线型覆盖（None=按实体/图层默认）。
    layers_linetype_override: Vec<Option<String>>,
    /// 图层线宽覆盖（毫米；None=按实体/图层默认）。
    layers_lineweight_override: Vec<Option<f32>>,
    /// 灰显模式：未标亮（无显示色覆盖）的图层统一按灰色显示。
    gray_mode: bool,
    /// 当前标亮色（点击“标亮”按钮时应用给目标图层；每个图层可单独改色）。
    highlight_color: [u8; 3],
    /// 当前选中的画布对象（可多选；空 = 无选择）。
    selected: Vec<markup::Selection>,
    /// 拾取重叠对象菜单里鼠标悬停的项，用于画布临时预览高亮。
    pick_hover: Option<markup::Selection>,
    /// 点击重叠对象后的候选选择菜单。
    pick_menu: Option<PickMenu>,
    /// 已提交并保留在画布上的测量/文字标注。
    annotations: Vec<markup::Annotation>,
    /// 标注撤销/重做栈：每项为一次编辑前的完整标注快照。
    undo_stack: Vec<Vec<markup::Annotation>>,
    redo_stack: Vec<Vec<markup::Annotation>>,
    /// 最近一次测量结果文本（状态栏显示）。
    measure_text: String,
    /// 手型平移工具（H 键切换）
    hand_tool: bool,
    // 测量（0=关 1=距离 2=面积/周长 3=角度 4=半径/直径 5=折线长度 6=文字标注）
    measure_kind: u8,
    measure_pts: Vec<[f64; 2]>,
    /// 文字标注待确认位置与输入内容。
    note_at: Option<[f64; 2]>,
    note_input: String,
    // 框选起点（屏幕坐标）与模式：左键拖拽=框选实体，Shift+拖拽=框选缩放。
    box_start: Option<Pos2>,
    box_mode: BoxMode,
    // 最近一次视图/指针交互时间：交互中降低绘制细节以保证流畅，停下后再补全
    last_interaction: std::time::Instant,
    // 同一视图的已构建绘制形状缓存（防重复构建）
    frame_cache: Option<FrameCache>,
    // 固定世界瓦片候选缓存：平移时复用已排序的瓦片候选，只查询新进入视口的瓦片。
    tile_scale: u64,
    tile_layers: u64,
    poly_tile_cache: HashMap<(i64, i64), Vec<(f32, u32)>>,
    text_tile_cache: HashMap<(i64, i64), Vec<(f32, u32)>>,
    // 当前搜索命中文字下标集合，用于视口 BVH 直接查高亮
    search_hit_set: HashSet<usize>,
    // 查找
    search_query: String,
    search_hits: Vec<kurisucad_search::Hit>,
    search_current: usize,

    loading: bool,
    load_rx: Option<Receiver<LoadResult>>,
    error: Option<String>,
    status: String,
    needs_fit: bool,
    /// 下一次取景目标（初始加载时取主图框；空则适应全图）
    pending_fit_bbox: Option<[f64; 4]>,
    /// 当前标签页为 .skp 时使用的投影方式；None = 其它格式/默认俯视。
    skp_projection: Option<kurisucad_skp::Projection>,
    /// 三维网格场景（与 scene 互斥；有值时走 3D 线框查看）。
    mesh: Option<kurisucad_mesh::MeshScene>,
    /// 轨道相机。
    mesh_camera: view3d::OrbitCamera,
    /// 3D 显示模式。
    mesh_mode: view3d::MeshViewMode,
    /// 下一次取景目标（3D）。
    mesh_needs_fit: bool,
}

/// 标注撤销栈上限：超过就丢掉最旧快照。
const ANNOTATION_UNDO_LIMIT: usize = 100;

impl TabState {
    /// 修改标注之前调用：记录当前快照并清空重做栈。
    fn record_annotations_undo(&mut self) {
        self.undo_stack.push(self.annotations.clone());
        if self.undo_stack.len() > ANNOTATION_UNDO_LIMIT {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn undo_annotations(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack
            .push(std::mem::replace(&mut self.annotations, prev));
        true
    }

    fn redo_annotations(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack
            .push(std::mem::replace(&mut self.annotations, next));
        true
    }

    fn new(id: u64) -> Self {
        TabState {
            id,
            file: None,
            layout: None,
            scene: None,
            flat: None,
            model_flat: None,
            view: View::default(),
            layers_visible: Vec::new(),
            layers_color_override: Vec::new(),
            layers_linetype_override: Vec::new(),
            layers_lineweight_override: Vec::new(),
            gray_mode: false,
            highlight_color: [232, 78, 42],
            selected: Vec::new(),
            pick_hover: None,
            pick_menu: None,
            annotations: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            measure_text: String::new(),
            hand_tool: false,
            measure_kind: 0,
            measure_pts: Vec::new(),
            note_at: None,
            note_input: String::new(),
            box_start: None,
            box_mode: BoxMode::Select,
            last_interaction: std::time::Instant::now(),
            frame_cache: None,
            tile_scale: 0,
            tile_layers: 0,
            poly_tile_cache: HashMap::new(),
            text_tile_cache: HashMap::new(),
            search_hit_set: HashSet::new(),
            search_query: String::new(),
            search_hits: Vec::new(),
            search_current: 0,
            loading: false,
            load_rx: None,
            error: None,
            status: String::from("就绪"),
            needs_fit: false,
            pending_fit_bbox: None,
            skp_projection: None,
            mesh: None,
            mesh_camera: view3d::OrbitCamera::default(),
            mesh_mode: view3d::MeshViewMode::default(),
            mesh_needs_fit: false,
        }
    }

    fn title(&self) -> String {
        self.file
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| String::from("未命名"))
    }
}

struct CadviewApp {
    rt: runtime::Runtime,
    dark: bool,
    theme_applied: Option<bool>,
    frame_ready: bool,

    tabs: Vec<TabState>,
    active_tab: usize,
    next_tab_id: u64,
    window_title: String,
    fullscreen: bool,
    cursor_world: Option<[f64; 2]>,

    exporting: bool,
    export_rx: Option<Receiver<ExportResult>>,
    /// 文件对话框在后台线程弹出（不阻塞当前帧），结果经通道取回。
    open_dialog_rx: Option<Receiver<Vec<PathBuf>>>,
    export_dialog_rx: Option<Receiver<ExportDialogPick>>,
    view_png_dialog_rx: Option<Receiver<ViewPngPick>>,
    view_pdf_dialog_rx: Option<Receiver<ViewPdfPick>>,
    view_png_save_rx: Option<Receiver<(u64, Result<PathBuf, String>)>>,
    /// 标注 CSV 导出：后台保存对话框 + 写文件的结果（None=用户取消）。
    csv_export_rx: Option<Receiver<Option<(u64, Result<PathBuf, String>)>>>,
    instance_rx: Option<Receiver<String>>,
    recent: Vec<String>,

    first_frame_logged: bool,
    /// 大图不冻结自动验收（KURISU_BENCH），正常运行为 None。
    bench: Option<bench::BenchState>,
    win_size: (f32, f32),
    last_size_save: std::time::Instant,
    about_open: bool,
    engine_info: Option<Result<kurisucad_engine::EngineInfo, String>>,
    icon_tex: Option<egui::TextureHandle>,

    show_layers: bool,
    show_info: bool,
    /// 图层面板收窄（true = 收窄成图标条）
    layers_collapsed: bool,
    /// 图纸信息面板收窄
    info_collapsed: bool,
    /// 左侧图层面板展开时的宽度（拖动右边缘调整）
    layers_width: f32,
    layers_width_dirty: bool,
    /// 当前画布屏幕矩形（悬浮选中工具条与当前视图窗口换算用）
    canvas_rect: Rect,
    /// 上一次绘制的选中对象悬浮工具条矩形（用于避免点击穿透到画布）
    sel_toolbar_rect: Rect,
    /// 当前视图/窗口 PDF 导出对话框状态
    view_pdf_open: bool,
    view_pdf_scope: pdf_export::ViewPdfScope,
    view_pdf_paper: usize,
    view_pdf_landscape: bool,
    view_pdf_scale_auto: bool,
    view_pdf_scale_denom: f64,
    view_pdf_window: Option<[f64; 4]>,
    view_pdf_picking: bool,
    view_pdf_pick_start: Option<Pos2>,
    focus_search: bool,
    /// 系统中文 TrueType 字体未找到（中文可能显示为方块）。
    font_missing: bool,
    /// 图层显示状态预设（data/layer-presets.json）。
    layer_presets: Vec<LayerPreset>,
    preset_name: String,
    preset_error: Option<String>,
}

impl CadviewApp {
    fn new(
        rt: runtime::Runtime,
        cfg: runtime::Config,
        initial_file: Option<PathBuf>,
        instance_rx: Option<Receiver<String>>,
        ctx: egui::Context,
        cjk_font_ok: bool,
    ) -> Self {
        let recent = rt.load_recent();
        let layer_presets = load_layer_presets(&rt.data_dir);
        let mut app = CadviewApp {
            rt,
            dark: cfg.dark,
            theme_applied: None,
            frame_ready: false,
            tabs: Vec::new(),
            active_tab: 0,
            next_tab_id: 0,
            window_title: String::new(),
            fullscreen: false,
            cursor_world: None,
            exporting: false,
            export_rx: None,
            open_dialog_rx: None,
            export_dialog_rx: None,
            view_png_dialog_rx: None,
            view_pdf_dialog_rx: None,
            view_png_save_rx: None,
            csv_export_rx: None,
            instance_rx,
            recent,
            first_frame_logged: false,
            bench: None,
            win_size: (cfg.width, cfg.height),
            last_size_save: std::time::Instant::now(),
            about_open: false,
            engine_info: None,
            icon_tex: None,
            show_layers: cfg.show_layers,
            show_info: cfg.show_info,
            layers_collapsed: false,
            info_collapsed: false,
            layers_width: cfg.layers_width,
            layers_width_dirty: false,
            canvas_rect: Rect::NOTHING,
            sel_toolbar_rect: Rect::NOTHING,
            view_pdf_open: false,
            view_pdf_scope: pdf_export::ViewPdfScope::CurrentView,
            view_pdf_paper: 3,
            view_pdf_landscape: true,
            view_pdf_scale_auto: true,
            view_pdf_scale_denom: 100.0,
            view_pdf_window: None,
            view_pdf_picking: false,
            view_pdf_pick_start: None,
            focus_search: false,
            font_missing: !cjk_font_ok,
            layer_presets,
            preset_name: String::new(),
            preset_error: None,
        };
        if let Some(path) = initial_file {
            app.open_path(path, &ctx);
        }
        app
    }

    fn save_cfg(&mut self) {
        if self.bench.is_some() {
            return;
        }
        let cfg = runtime::Config {
            dark: self.dark,
            show_layers: self.show_layers,
            show_info: self.show_info,
            width: self.win_size.0,
            height: self.win_size.1,
            layers_width: self.layers_width,
        };
        if let Err(e) = self.rt.save_config(&cfg) {
            if let Some(doc) = self.active_mut() {
                if doc.error.is_none() {
                    doc.error = Some(e);
                }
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

    fn active(&self) -> Option<&TabState> {
        self.tabs.get(self.active_tab)
    }

    fn active_mut(&mut self) -> Option<&mut TabState> {
        self.tabs.get_mut(self.active_tab)
    }

    fn tab_index_by_id(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// 在新标签页中加载图纸；当前就是空标签时直接复用。
    pub(crate) fn open_path(&mut self, path: PathBuf, ctx: &egui::Context) {
        let key = path_key(&path);
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| t.file.as_ref().map(|p| path_key(p) == key).unwrap_or(false))
        {
            self.switch_tab(i, ctx);
            return;
        }
        let reuse_empty = self.tabs.is_empty()
            || self.active().map_or(true, |t| {
                t.file.is_none() && t.scene.is_none() && t.flat.is_none() && !t.loading
            });
        let idx = if reuse_empty {
            if self.tabs.is_empty() {
                self.new_tab()
            } else {
                self.active_tab
            }
        } else {
            self.new_tab()
        };
        self.tabs[idx].file = Some(path.clone());
        self.switch_tab(idx, ctx);
        self.start_load_tab(idx, path, ctx);
    }

    fn new_tab(&mut self) -> usize {
        self.next_tab_id = self.next_tab_id.wrapping_add(1).max(1);
        self.tabs.push(TabState::new(self.next_tab_id));
        self.tabs.len() - 1
    }

    /// 在指定标签页中启动后台解析；结果回填到该标签页（切到别的标签也不会丢）。
    fn start_load_tab(&mut self, idx: usize, path: PathBuf, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get_mut(idx) else {
            return;
        };
        if tab.loading {
            return;
        }
        if !path.is_file() {
            tab.error = Some(format!("文件不存在：{}", path.display()));
            tab.status = String::from("加载失败");
            return;
        }
        tab.loading = true;
        tab.error = None;
        tab.status = format!("正在解析 {}…", path.display());
        self.rt.log(&format!("开始解析 {}", path.display()));
        let (tx, rx) = channel();
        tab.load_rx = Some(rx);
        let ctx = ctx.clone();
        let projection = tab.skp_projection;
        let is_mesh = is_mesh_file(&path);
        std::thread::spawn(move || {
            if is_mesh {
                let res = load_mesh_scene(&path);
                let mesh = res.clone().ok();
                let _ = tx.send(LoadResult {
                    path: path.clone(),
                    res: res.map(|ms| (Scene::default(), flatten::FlatScene::default(), None)),
                    mesh,
                });
            } else {
                let res = load_scene(&path, projection);
                let _ = tx.send(LoadResult {
                    path: path.clone(),
                    res,
                    mesh: None,
                });
            }
            ctx.request_repaint();
        });
    }

    /// 重新解析当前标签页的源文件。
    pub(crate) fn reload_active(&mut self, ctx: &egui::Context) {
        let Some(tab) = self.active() else {
            return;
        };
        if tab.loading {
            return;
        }
        let Some(path) = tab.file.clone() else {
            return;
        };
        let idx = self.active_tab;
        self.tabs[idx].scene = None;
        self.tabs[idx].flat = None;
        self.tabs[idx].frame_cache = None;
        self.start_load_tab(idx, path, ctx);
    }

    /// 打开图纸对话框（多选，按顺序各开一个标签页）。
    pub(crate) fn start_open_dialog(&mut self, ctx: &egui::Context) {
        if self.open_dialog_rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        self.open_dialog_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .add_filter(
                    "CAD / 3D",
                    &["dwg", "dxf", "skp", "gltf", "glb", "obj", "stl", "ply"],
                )
                .add_filter("CAD 图纸", &["dwg", "dxf"])
                .add_filter("SketchUp 模型", &["skp"])
                .add_filter("三维网格", &["gltf", "glb", "obj", "stl", "ply"])
                .pick_files()
                .unwrap_or_default();
            let _ = tx.send(picked);
            ctx.request_repaint();
        });
    }

    /// 导出格式的保存对话框在后台线程弹出；确定后再启动导出线程。
    pub(crate) fn start_export(&mut self, fmt: &'static str, sheets: bool, ctx: &egui::Context) {
        if self.exporting || self.export_dialog_rx.is_some() {
            return;
        }
        if kurisucad_engine::locate_sidecar().is_none() {
            if let Some(doc) = self.active_mut() {
                doc.error = Some("找不到侧车 kurisuengine.exe，无法导出".into());
            }
            return;
        }
        let Some((tab_id, file, layout)) = self.active().and_then(|t| {
            t.file.as_ref().map(|f| {
                let layout = t
                    .layout
                    .and_then(|i| t.scene.as_ref().and_then(|s| s.layouts.get(i)))
                    .map(|l| l.name.clone());
                // 拆图导出按图纸空间（布局）走：多张图通常画在图纸空间（一个
                // 布局一张图、或一个布局多张图），模型空间图框拆图只作回退——
                // 当前在布局页签时导出该布局；在模型页签时 layout=None，侧车
                // 走模型空间 DetectSheets。
                (t.id, f.clone(), layout)
            })
        }) else {
            return;
        };
        let mut stem = file
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "drawing".into());
        if let Some(lname) = &layout {
            let safe: String = lname
                .chars()
                .map(|c| {
                    if "\\/:*?\"<>|".contains(c) || c.is_control() {
                        '_'
                    } else {
                        c
                    }
                })
                .collect();
            if !safe.trim().is_empty() {
                stem.push('-');
                stem.push_str(safe.trim());
            }
        }
        let default_name = format!("{stem}.{fmt}");
        let (tx, rx) = channel();
        self.export_dialog_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let out = rfd::FileDialog::new()
                .set_file_name(&default_name)
                .add_filter(fmt.to_uppercase(), &[fmt])
                .save_file();
            let _ = tx.send(ExportDialogPick {
                tab_id,
                file,
                fmt,
                sheets,
                layout,
                out,
            });
            ctx.request_repaint();
        });
    }

    /// 保存路径已选定：后台线程执行侧车导出。
    #[allow(clippy::too_many_arguments)]
    fn begin_export(
        &mut self,
        tab_id: u64,
        file: PathBuf,
        out: PathBuf,
        fmt: &'static str,
        sheets: bool,
        layout: Option<String>,
        pdf: Option<PdfWindowSpec>,
        ctx: &egui::Context,
    ) {
        let Some(exe) = kurisucad_engine::locate_sidecar() else {
            if let Some(i) = self.tab_index_by_id(tab_id) {
                self.tabs[i].error = Some("找不到侧车 kurisuengine.exe，无法导出".into());
            }
            return;
        };
        self.exporting = true;
        if let Some(i) = self.tab_index_by_id(tab_id) {
            let space = layout
                .as_deref()
                .map(|n| format!("（布局「{n}」）"))
                .unwrap_or_default();
            let extra = pdf
                .as_ref()
                .map(|p| format!(" · {} {}", p.view_label, p.desc))
                .unwrap_or_default();
            self.tabs[i].status = format!("正在导出{} {} {fmt}{extra}…", space, out.display());
        }
        let (tx, rx) = channel();
        self.export_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let opts = kurisucad_engine::RenderOptions {
                width: None,
                sheets,
                layout,
                window: pdf.as_ref().map(|p| p.window),
                paper_mm: pdf.as_ref().map(|p| p.paper_mm),
                scale_denom: pdf.as_ref().and_then(|p| p.scale_denom),
            };
            let res = kurisucad_engine::run_render(
                &exe,
                &file,
                &out,
                &opts,
                kurisucad_engine::DEFAULT_TIMEOUT,
            )
            .map_err(|e| e.to_string());
            let _ = tx.send(ExportResult {
                tab_id,
                path: out.clone(),
                res,
            });
            ctx.request_repaint();
        });
    }

    /// 导出当前标签页的标注为 CSV（UTF-8 BOM）：保存对话框在后台线程弹出，选好路径即写盘。
    pub(crate) fn start_annotations_csv_export(&mut self, ctx: &egui::Context) {
        if self.csv_export_rx.is_some() {
            return;
        }
        let Some(tab) = self.active() else {
            return;
        };
        if tab.annotations.is_empty() {
            return;
        }
        let tab_id = tab.id;
        let default_name = match &tab.file {
            Some(f) => format!(
                "{}-标注.csv",
                f.file_stem()
                    .map(|x| x.to_string_lossy().to_string())
                    .unwrap_or_else(|| "drawing".into())
            ),
            None => "标注.csv".to_string(),
        };
        let csv = markup::annotations_csv(&tab.annotations);
        let (tx, rx) = channel();
        self.csv_export_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let msg = rfd::FileDialog::new()
                .set_file_name(&default_name)
                .add_filter("CSV", &["csv"])
                .save_file()
                .map(|out| {
                    let res = std::fs::write(&out, csv.as_bytes())
                        .map(|_| out.clone())
                        .map_err(|e| format!("写入 {} 失败：{e}", out.display()));
                    (tab_id, res)
                });
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }

    /// 导出当前视图 PNG（所见即所得）：保存对话框在后台线程弹出，确定后经 egui 截屏接口抓取渲染结果。
    pub(crate) fn start_view_png_export(&mut self, ctx: &egui::Context) {
        if self.view_png_dialog_rx.is_some() || self.view_png_save_rx.is_some() {
            return;
        }
        let Some(tab) = self.active() else {
            return;
        };
        let tab_id = tab.id;
        let default_name = match &tab.file {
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
            let _ = tx.send(ViewPngPick { tab_id, out });
            ctx.request_repaint();
        });
    }

    /// 打开「导出当前视图/窗口 PDF」对话框。
    pub(crate) fn open_view_pdf_dialog(&mut self) {
        if self.active().and_then(|t| t.scene.as_ref()).is_none() {
            return;
        }
        self.view_pdf_picking = false;
        self.view_pdf_pick_start = None;
        self.view_pdf_open = true;
        if let Some(doc) = self.active_mut() {
            doc.box_start = None;
        }
    }

    /// 从对话框发起当前视图/窗口 PDF 导出：异步弹保存对话框，确定后走侧车。
    fn start_view_pdf_export(&mut self, spec: PdfWindowSpec, ctx: &egui::Context) {
        if self.exporting || self.export_dialog_rx.is_some() || self.view_pdf_dialog_rx.is_some() {
            return;
        }
        if kurisucad_engine::locate_sidecar().is_none() {
            if let Some(doc) = self.active_mut() {
                doc.error = Some("找不到侧车 kurisuengine.exe，无法导出".into());
            }
            return;
        }
        let Some((tab_id, file, layout)) = self.active().and_then(|t| {
            t.file.as_ref().map(|f| {
                let layout = t
                    .layout
                    .and_then(|i| t.scene.as_ref().and_then(|s| s.layouts.get(i)))
                    .map(|l| l.name.clone());
                (t.id, f.clone(), layout)
            })
        }) else {
            return;
        };
        let mut stem = file
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "drawing".into());
        if let Some(lname) = &layout {
            let safe: String = lname
                .chars()
                .map(|c| {
                    if "\\/:*?\"<>|".contains(c) || c.is_control() {
                        '_'
                    } else {
                        c
                    }
                })
                .collect();
            if !safe.trim().is_empty() {
                stem.push('-');
                stem.push_str(safe.trim());
            }
        }
        let suffix = if spec.view_label.contains("窗口") {
            "window"
        } else {
            "view"
        };
        let default_name = format!("{stem}-{suffix}.pdf");
        let (tx, rx) = channel();
        self.view_pdf_dialog_rx = Some(rx);
        self.view_pdf_open = false;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let out = rfd::FileDialog::new()
                .set_file_name(&default_name)
                .add_filter("PDF", &["pdf"])
                .save_file();
            let _ = tx.send(ViewPdfPick {
                tab_id,
                file,
                layout,
                spec,
                out,
            });
            ctx.request_repaint();
        });
    }

    /// 选中对象悬浮工具条：在选中对象附近显示图层快捷命令，方便直接操作。
    fn selection_toolbar_ui(&mut self, ctx: &egui::Context) {
        let mut cmd: Option<Cmd> = None;
        let mut rect_out = Rect::NOTHING;
        if !self.view_pdf_picking && !self.view_pdf_open {
            let active = self.active_tab;
            if let Some(doc) = self.tabs.get(active) {
                if doc.pick_menu.is_none() && !doc.selected.is_empty() {
                    if let (Some(scene), Some(flat)) = (doc.scene.as_ref(), doc.flat.as_ref()) {
                        let canvas = self.canvas_rect;
                        if canvas.width() > 1.0 && canvas.height() > 1.0 {
                            // 多选时标题显示数量，悬浮条作用于所有选中对象涉及的图层。
                            let title = if doc.selected.len() == 1 {
                                let sel = doc.selected[0];
                                let lname = scene
                                    .layers
                                    .get(sel.layer as usize)
                                    .map(|l| l.name.clone())
                                    .filter(|n| !n.is_empty())
                                    .unwrap_or_else(|| format!("图层 {}", sel.layer));
                                format!("已选{} · 图层 {}", sel.kind_label(), lname)
                            } else {
                                format!("已选 {} 个对象", doc.selected.len())
                            };
                            // 定位用所有选中对象的世界包围盒并集。
                            let mut union: Option<[f64; 4]> = None;
                            for sel in &doc.selected {
                                if let Some(b) = markup::selection_bbox(flat, scene, *sel) {
                                    union = Some(match union {
                                        None => b,
                                        Some(u) => [
                                            u[0].min(b[0]),
                                            u[1].min(b[1]),
                                            u[2].max(b[2]),
                                            u[3].max(b[3]),
                                        ],
                                    });
                                }
                            }
                            let sel_rect = union.map(|b| {
                                let to_pos = |p: [f64; 2]| {
                                    let s = doc.view.world_to_screen(p);
                                    canvas.center() + Vec2::new(s[0], s[1])
                                };
                                Rect::from_two_pos(to_pos([b[0], b[1]]), to_pos([b[2], b[3]]))
                            });
                            let mut pos = canvas.left_top() + egui::vec2(12.0, 12.0);
                            if let Some(r) = sel_rect {
                                let mut y = r.min.y - 78.0;
                                if y < canvas.top() + 8.0 {
                                    y = r.max.y + 10.0;
                                }
                                pos = Pos2::new(
                                    r.min.x.clamp(
                                        canvas.left() + 8.0,
                                        (canvas.right() - 340.0).max(canvas.left() + 8.0),
                                    ),
                                    y.clamp(
                                        canvas.top() + 8.0,
                                        (canvas.bottom() - 96.0).max(canvas.top() + 8.0),
                                    ),
                                );
                            }
                            let tab_id = doc.id;
                            let area =
                                egui::Area::new(egui::Id::unique(("selection_toolbar", tab_id)))
                                    .order(egui::Order::Foreground)
                                    .fixed_pos(pos)
                                    .constrain_to(canvas)
                                    .show(ctx, |ui| {
                                        egui::Frame::popup(ui.style())
                                            .inner_margin(egui::Margin::symmetric(8, 6))
                                            .show(ui, |ui| {
                                                ui.set_max_width(360.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(title).strong(),
                                                    )
                                                    .wrap(),
                                                );
                                                ui.add_space(2.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    if ui.small_button("隐藏此层").clicked() {
                                                        cmd = Some(Cmd::HideSelectedLayer);
                                                    }
                                                    if ui.small_button("仅显示").clicked() {
                                                        cmd = Some(Cmd::IsolateSelectedLayer);
                                                    }
                                                    if ui.small_button("灰显并标亮").clicked()
                                                    {
                                                        cmd = Some(Cmd::HighlightSelectedLayer);
                                                    }
                                                    if ui.small_button("清除选择").clicked() {
                                                        cmd = Some(Cmd::ClearSelection);
                                                    }
                                                });
                                            });
                                    });
                            rect_out = area.response.rect;
                        }
                    }
                }
            }
        }
        self.sel_toolbar_rect = rect_out;
        if let Some(c) = cmd {
            self.run_cmd(c, ctx);
        }
    }

    /// 「导出当前视图/窗口 PDF」对话框：范围、图幅预设、标准比例尺与适配辅助。
    fn view_pdf_dialog_ui(&mut self, ctx: &egui::Context) {
        if !self.view_pdf_open {
            return;
        }
        let current_box = self.active().and_then(|d| {
            pdf_export::view_world_box(
                d.view.center,
                d.view.scale,
                self.canvas_rect.width(),
                self.canvas_rect.height(),
            )
        });
        let has_scene = self
            .active()
            .map_or(false, |d| d.scene.is_some() && !d.loading);
        let busy =
            self.exporting || self.export_dialog_rx.is_some() || self.view_pdf_dialog_rx.is_some();
        let mut open = self.view_pdf_open;
        let mut scope = self.view_pdf_scope;
        let mut paper_idx = self.view_pdf_paper.min(pdf_export::PAPERS.len() - 1);
        let mut landscape = self.view_pdf_landscape;
        let mut scale_auto = self.view_pdf_scale_auto;
        let mut denom = self.view_pdf_scale_denom;
        let window = self.view_pdf_window;
        let mut start_pick = false;
        let mut export_spec: Option<PdfWindowSpec> = None;
        let mut cancel = false;
        let mut apply_pick = false;

        egui::Window::new("导出当前视图/窗口 PDF")
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                        ui.strong("导出范围");
                        ui.selectable_value(&mut scope, pdf_export::ViewPdfScope::CurrentView, "当前视图");
                        ui.selectable_value(&mut scope, pdf_export::ViewPdfScope::Window, "窗口选择");
                    });
                    ui.add_space(2.0);
                    if scope == pdf_export::ViewPdfScope::CurrentView {
                        if let Some(b) = current_box {
                            ui.label(format!(
                                "当前视图范围：{} × {} 单位  [{}, {}] – [{}, {}]",
                                pdf_export::fmt_units(b[2] - b[0]),
                                pdf_export::fmt_units(b[3] - b[1]),
                                pdf_export::fmt_units(b[0]),
                                pdf_export::fmt_units(b[1]),
                                pdf_export::fmt_units(b[2]),
                                pdf_export::fmt_units(b[3])
                            ));
                        } else {
                            ui.weak("当前视图尺寸不可用");
                        }
                    } else {
                        if let Some(b) = window {
                            let ww = (b[2] - b[0]).abs();
                            let hh = (b[3] - b[1]).abs();
                            ui.label(format!(
                                "已选窗口：{} × {} 单位  [{}, {}] – [{}, {}]",
                                pdf_export::fmt_units(ww),
                                pdf_export::fmt_units(hh),
                                pdf_export::fmt_units(b[0]),
                                pdf_export::fmt_units(b[1]),
                                pdf_export::fmt_units(b[2]),
                                pdf_export::fmt_units(b[3])
                            ));
                        } else {
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                "尚未选择窗口：点击下方按钮到画布上拖动框选",
                            );
                        }
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("在画布上框选窗口").clicked() {
                                start_pick = true;
                            }
                            if ui.button("使用当前视图范围").clicked() {
                                apply_pick = true;
                            }
                        });
                    }
                    ui.separator();

                    ui.strong("输出图幅与比例尺");
                    ui.horizontal_wrapped(|ui| {
                        ui.label("图幅：");
                        egui::ComboBox::from_id_salt("view_pdf_paper")
                            .selected_text(format!(
                                "{}（{:.0} × {:.0} mm）",
                                pdf_export::PAPERS[paper_idx].name,
                                pdf_export::PAPERS[paper_idx].short_mm,
                                pdf_export::PAPERS[paper_idx].long_mm
                            ))
                            .show_ui(ui, |ui| {
                                for (i, p) in pdf_export::PAPERS.iter().enumerate() {
                                    ui.selectable_value(
                                        &mut paper_idx,
                                        i,
                                        format!(
                                            "{}（{:.0} × {:.0} mm）",
                                            p.name, p.short_mm, p.long_mm
                                        ),
                                    );
                                }
                            });
                        ui.selectable_value(&mut landscape, true, "横向");
                        ui.selectable_value(&mut landscape, false, "纵向");
                    });
                    let (pw, ph) = pdf_export::paper_dims_mm(paper_idx, landscape);
                    ui.label(format!(
                        "纸张：{} × {} mm（{}）",
                        pw,
                        ph,
                        pdf_export::paper_label(paper_idx, landscape)
                    ));
                    ui.horizontal_wrapped(|ui| {
                        ui.label("比例尺：");
                        egui::ComboBox::from_id_salt("view_pdf_scale")
                            .selected_text(if scale_auto {
                                String::from("自动适配图幅")
                            } else {
                                pdf_export::scale_label(denom)
                            })
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(scale_auto, "自动适配图幅（按窗口等比缩放）")
                                    .clicked()
                                {
                                    scale_auto = true;
                                    ui.close();
                                }
                                ui.separator();
                                for &d in pdf_export::STANDARD_SCALES {
                                    if ui
                                        .selectable_label(
                                            !scale_auto && (denom - d).abs() < 1e-6,
                                            pdf_export::scale_label(d),
                                        )
                                        .clicked()
                                    {
                                        denom = d;
                                        scale_auto = false;
                                        ui.close();
                                    }
                                }
                            });
                        if !scale_auto {
                            ui.label("自定义 1:");
                            ui.add(
                                egui::DragValue::new(&mut denom)
                                    .speed(1.0)
                                    .range(0.01..=100000.0)
                                    .fixed_decimals(2),
                            );
                        }
                    });

                    let win_box = match scope {
                        pdf_export::ViewPdfScope::CurrentView => current_box,
                        pdf_export::ViewPdfScope::Window => window,
                    };
                    let mut fit_ok = false;
                    let mut info_opt: Option<pdf_export::FitInfo> = None;
                    if let Some(b) = win_box {
                        let ww = (b[2] - b[0]).abs();
                        let hh = (b[3] - b[1]).abs();
                        if ww > 0.0 && hh > 0.0 {
                            let info =
                                pdf_export::fit_info(ww, hh, pw, ph, scale_auto, denom);
                            fit_ok = info.fits;
                            info_opt = Some(info);
                            if ui.button("自动匹配图幅与比例").clicked() {
                                let (pi, ls, d) = pdf_export::recommend_fit(ww, hh);
                                paper_idx = pi;
                                landscape = ls;
                                match d {
                                    Some(d) => {
                                        denom = d;
                                        scale_auto = false;
                                    }
                                    None => {
                                        scale_auto = true;
                                    }
                                }
                            }
                        }
                    } else {
                        ui.weak("选择窗口或当前视图后显示适配信息");
                    }
                    // 若刚点了自动匹配，重新计算
                    if let Some(b) = win_box {
                        let ww = (b[2] - b[0]).abs();
                        let hh = (b[3] - b[1]).abs();
                        if ww > 0.0 && hh > 0.0 {
                            let (pw2, ph2) = pdf_export::paper_dims_mm(paper_idx, landscape);
                            let info =
                                pdf_export::fit_info(ww, hh, pw2, ph2, scale_auto, denom);
                            fit_ok = info.fits;
                            info_opt = Some(info);
                        }
                    }
                    if let Some(info) = info_opt {
                        ui.add_space(4.0);
                        ui.label(format!(
                            "生效比例：{}{}   出图尺寸：{:.1} × {:.1} mm / 图幅 {:.0} × {:.0} mm",
                            pdf_export::scale_label(info.effective_denom),
                            if scale_auto { "（自动适配）" } else { "" },
                            info.need_w_mm,
                            info.need_h_mm,
                            info.paper_w_mm,
                            info.paper_h_mm
                        ));
                        if info.fits {
                            ui.colored_label(
                                ui.visuals().widgets.active.bg_fill,
                                "窗口可完整放入所选图幅。",
                            );
                        } else {
                            ui.colored_label(
                                ui.visuals().error_fg_color,
                                "窗口超出图幅：请改用更大图幅、更小比例（分母更大），或点「自动匹配图幅与比例」。",
                            );
                        }
                        draw_pdf_preview(ui, &info);
                    }
                    ui.add_space(4.0);
                    ui.weak("比例尺按图纸单位=毫米计算；固定比例时窗口中心对齐图幅中心。");
                    ui.separator();
                    ui.horizontal(|ui| {
                        let export_enabled =
                            has_scene && !busy && fit_ok && win_box.is_some();
                        if ui
                            .add_enabled(
                                export_enabled,
                                egui::Button::new("导出 PDF…"),
                            )
                            .clicked()
                        {
                            if let (Some(b), Some(info)) = (win_box, info_opt) {
                                let (pw, ph) =
                                    pdf_export::paper_dims_mm(paper_idx, landscape);
                                let desc = format!(
                                    "{} · {}{}",
                                    pdf_export::paper_label(paper_idx, landscape),
                                    pdf_export::scale_label(info.effective_denom),
                                    if scale_auto { "（自动适配）" } else { "" }
                                );
                                export_spec = Some(PdfWindowSpec {
                                    window: b,
                                    paper_mm: (pw, ph),
                                    scale_denom: if scale_auto { None } else { Some(denom) },
                                    desc,
                                    view_label: match scope {
                                        pdf_export::ViewPdfScope::CurrentView => "当前视图",
                                        pdf_export::ViewPdfScope::Window => "窗口",
                                    },
                                });
                            }
                        }
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                        if busy {
                            ui.spinner();
                            ui.weak("正在导出或等待保存路径…");
                        }
                    });
            });

        self.view_pdf_scope = scope;
        self.view_pdf_paper = paper_idx;
        self.view_pdf_landscape = landscape;
        self.view_pdf_scale_auto = scale_auto;
        self.view_pdf_scale_denom = denom;
        self.view_pdf_window = window;
        if apply_pick {
            if let Some(b) = current_box {
                self.view_pdf_window = Some(b);
                self.view_pdf_scope = pdf_export::ViewPdfScope::Window;
                self.view_pdf_open = true;
            }
        }
        if cancel {
            self.view_pdf_open = false;
        } else if start_pick {
            self.view_pdf_open = false;
            self.view_pdf_picking = true;
            self.view_pdf_pick_start = None;
            if let Some(doc) = self.active_mut() {
                doc.box_start = None;
                doc.hand_tool = false;
                doc.measure_kind = 0;
                doc.measure_pts.clear();
                doc.note_at = None;
                doc.note_input.clear();
                doc.pick_menu = None;
                doc.status =
                    String::from("在画布上拖动框选 PDF 导出窗口（松开确定，Esc / 右键取消）");
            }
        } else if let Some(spec) = export_spec {
            self.view_pdf_open = false;
            self.start_view_pdf_export(spec, ctx);
        } else {
            self.view_pdf_open = open;
        }
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.open_dialog_rx {
            if let Ok(picked) = rx.try_recv() {
                self.open_dialog_rx = None;
                for p in picked {
                    self.open_path(p, ctx);
                }
            }
        }
        if let Some(rx) = &self.export_dialog_rx {
            if let Ok(pick) = rx.try_recv() {
                self.export_dialog_rx = None;
                if let Some(out) = pick.out {
                    self.begin_export(
                        pick.tab_id,
                        pick.file,
                        out,
                        pick.fmt,
                        pick.sheets,
                        pick.layout,
                        None,
                        ctx,
                    );
                }
            }
        }
        if let Some(rx) = &self.view_pdf_dialog_rx {
            if let Ok(pick) = rx.try_recv() {
                self.view_pdf_dialog_rx = None;
                if let Some(out) = pick.out {
                    self.begin_export(
                        pick.tab_id,
                        pick.file,
                        out,
                        "pdf",
                        false,
                        pick.layout,
                        Some(pick.spec),
                        ctx,
                    );
                }
            }
        }
        if let Some(rx) = &self.csv_export_rx {
            if let Ok(msg) = rx.try_recv() {
                self.csv_export_rx = None;
                if let Some((tab_id, res)) = msg {
                    let i = self.tab_index_by_id(tab_id);
                    match res {
                        Ok(path) => {
                            if let Some(i) = i {
                                self.tabs[i].status = format!("已导出标注 {}", path.display());
                            }
                            self.rt.log(&format!("导出标注成功 {}", path.display()));
                        }
                        Err(e) => {
                            if let Some(i) = i {
                                self.tabs[i].status = String::from("导出标注失败");
                                self.tabs[i].error = Some(e.clone());
                            }
                            self.rt.log(&format!("导出标注失败：{e}"));
                        }
                    }
                }
            }
        }
        if let Some(rx) = &self.view_png_dialog_rx {
            if let Ok(pick) = rx.try_recv() {
                self.view_png_dialog_rx = None;
                if let Some(path) = pick.out {
                    let tab_id = pick.tab_id;
                    if let Some(i) = self.tab_index_by_id(tab_id) {
                        self.tabs[i].status = format!("正在导出当前视图 {}…", path.display());
                    }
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
                        let _ = tx.send((tab_id, res.map(|_| path)));
                        ctx_done.request_repaint();
                    });
                }
            }
        }
        if let Some(rx) = &self.view_png_save_rx {
            if let Ok((tab_id, res)) = rx.try_recv() {
                self.view_png_save_rx = None;
                let i = self.tab_index_by_id(tab_id);
                match res {
                    Ok(path) => {
                        if let Some(i) = i {
                            self.tabs[i].error = None;
                            self.tabs[i].status = format!("已导出当前视图 {}", path.display());
                        }
                        self.rt.log(&format!("当前视图导出成功 {}", path.display()));
                    }
                    Err(e) => {
                        if let Some(i) = i {
                            self.tabs[i].status = String::from("导出失败");
                            self.tabs[i].error = Some(e.clone());
                        }
                        self.rt.log(&format!("当前视图导出失败：{e}"));
                    }
                }
            }
        }

        // 加载结果按 tab_id 回填：切换到别的标签也不丢正在解析的结果。
        let mut done_loads: Vec<(usize, LoadResult)> = Vec::new();
        for (i, tab) in self.tabs.iter().enumerate() {
            let Some(rx) = &tab.load_rx else { continue };
            match rx.try_recv() {
                Ok(msg) => done_loads.push((i, msg)),
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    let msg = LoadResult {
                        path: tab.file.clone().unwrap_or_default(),
                        res: Err("加载线程意外结束".to_string()),
                        mesh: None,
                    };
                    done_loads.push((i, msg));
                }
            }
        }
        for (i, msg) in done_loads {
            let tab = &mut self.tabs[i];
            tab.load_rx = None;
            tab.loading = false;
            match msg.res {
                Ok((scene, mut flat, mut main_sheet)) => {
                    let mesh_scene = msg.mesh;
                    if let Some(ms) = &mesh_scene {
                        // 三维网格：走 3D 线框视图（scene/flat 为空）。
                        let _ = (&mut flat, &mut main_sheet);
                        self.tabs[i].scene = None;
                        self.tabs[i].flat = None;
                        self.tabs[i].model_flat = None;
                        self.tabs[i].mesh = Some(ms.clone());
                        self.tabs[i].mesh_camera = view3d::OrbitCamera::default();
                        self.tabs[i].mesh_mode = view3d::MeshViewMode::default();
                        self.tabs[i].mesh_needs_fit = true;
                        self.tabs[i].loading = false;
                        self.tabs[i].pending_fit_bbox = None;
                        self.tabs[i].needs_fit = false;
                        self.tabs[i].file = Some(msg.path);
                        let diag = ms.bounds.size();
                        let diag_len =
                            (diag[0] * diag[0] + diag[1] * diag[1] + diag[2] * diag[2]).sqrt();
                        self.tabs[i].status = format!(
                            "已加载 3D 网格：{} · {} 节点 / {} 原元 · 顶点 {} · 面 {}（拖拽旋转 / 滚轮缩放）",
                            ms.meta.format,
                            ms.nodes.len(),
                            ms.meshes.len(),
                            ms.meshes.iter().map(|m| m.primitives.iter().map(|p| p.positions.len()).sum::<usize>()).sum::<usize>(),
                            ms.meshes.iter().map(|m| m.primitives.iter().map(|p| if p.indices.is_empty() { p.positions.len()/3 } else { p.indices.len()/3 }).sum::<usize>()).sum::<usize>()
                        );
                        let _ = diag_len;
                        continue;
                    }
                    let mut initial_layout: Option<usize> = None;
                    let mut model_flat: Option<flatten::FlatScene> = None;
                    // 模型空间没有可绘制内容但图纸空间有布局：默认直接打开第一个布局。
                    if !flatten::flat_has_geometry(&flat) && !scene.layouts.is_empty() {
                        model_flat = Some(flat);
                        flat = flatten::flatten_layout(&scene, 0);
                        main_sheet = flatten::flat_bounds(&flat);
                        initial_layout = Some(0);
                    }
                    let layout_count = scene.layouts.len();
                    let n = scene.entities.len();
                    let truncated = flat.truncated;
                    let bad_inserts = flat.bad_inserts;
                    let deduped_inserts = flat.deduped_inserts;
                    let limited = flat.limited;
                    let lazy_mode = flat.lazy.is_some();
                    let flat_polys = flat.polylines.len();
                    let flat_texts = flat.texts.len();
                    let loaded_path = msg.path.clone();
                    tab.layers_visible = {
                        let mut v: Vec<bool> =
                            scene.layers.iter().map(|l| !l.frozen && !l.off).collect();
                        if v.is_empty() {
                            v.push(true);
                        }
                        v
                    };
                    tab.layout = initial_layout;
                    tab.flat = Some(flat);
                    tab.model_flat = model_flat;
                    let layer_n = scene.layers.len();
                    tab.layers_color_override = vec![None; layer_n];
                    tab.layers_linetype_override = vec![None; layer_n];
                    tab.layers_lineweight_override = vec![None; layer_n];
                    tab.gray_mode = false;
                    tab.selected = Vec::new();
                    tab.pick_hover = None;
                    tab.pick_menu = None;
                    let mut loaded_annotations = 0usize;
                    let mut annotation_load_err: Option<String> = None;
                    match markup::load_annotations(&loaded_path) {
                        Ok(v) => {
                            loaded_annotations = v.len();
                            tab.annotations = v;
                        }
                        Err(e) => {
                            tab.annotations.clear();
                            annotation_load_err = Some(e);
                        }
                    }
                    tab.undo_stack.clear();
                    tab.redo_stack.clear();
                    tab.measure_text.clear();
                    tab.note_at = None;
                    tab.note_input.clear();
                    tab.scene = Some(scene);
                    tab.frame_cache = None;
                    tab.poly_tile_cache.clear();
                    tab.text_tile_cache.clear();
                    tab.tile_scale = 0;
                    tab.tile_layers = 0;
                    tab.file = Some(msg.path);
                    tab.pending_fit_bbox = main_sheet;
                    tab.needs_fit = true;
                    tab.measure_pts.clear();
                    tab.search_query.clear();
                    tab.search_hits.clear();
                    tab.search_hit_set.clear();
                    tab.search_current = 0;
                    tab.error = None;
                    let mut st = if limited {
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
                    if layout_count > 0 {
                        st.push_str(&format!(" · {layout_count} 个布局"));
                    }
                    if let Some(li) = initial_layout {
                        if let Some(name) = tab
                            .scene
                            .as_ref()
                            .and_then(|s| s.layouts.get(li))
                            .map(|l| l.name.clone())
                        {
                            st.push_str(&format!("（默认显示布局「{name}」）"));
                        }
                    }
                    // 来源/投影提示（SketchUp 线稿等）。
                    if let Some(label) = tab
                        .scene
                        .as_ref()
                        .and_then(|s| s.meta.source.as_ref())
                        .and_then(|src| src.label.as_deref())
                    {
                        st.push_str(&format!(" · {label}"));
                    }
                    if loaded_annotations > 0 {
                        st.push_str(&format!(" · 已恢复 {loaded_annotations} 条标注"));
                    }
                    tab.status = if let Some(e) = &annotation_load_err {
                        format!("{e}（标注未载入）")
                    } else {
                        st
                    };
                    if truncated > 0 || bad_inserts > 0 || limited {
                        self.rt.log(&format!(
                            "展平提示：截断块引用 {truncated}，无效块句柄 {bad_inserts}，触发展平上限 {limited}"
                        ));
                    }
                    let stats_texts = tab.scene.as_ref().map(|s| s.stats.texts).unwrap_or(0);
                    self.rt.log(&format!(
                        "解析成功 {} 实体={} 文本={} 展平折线={} 展平文字={} 跳过重复块={} 惰性块={}",
                        loaded_path.display(),
                        n,
                        stats_texts,
                        flat_polys,
                        flat_texts,
                        deduped_inserts,
                        lazy_mode
                    ));
                    self.recent = self.rt.add_recent(&loaded_path);
                }
                Err(e) => {
                    self.rt
                        .log(&format!("解析失败 {}: {e}", msg.path.display()));
                    self.tabs[i].error = Some(e);
                    self.tabs[i].status = String::from("加载失败");
                }
            }
        }
        if let Some(rx) = &self.export_rx {
            if let Ok(msg) = rx.try_recv() {
                self.export_rx = None;
                self.exporting = false;
                let i = self.tab_index_by_id(msg.tab_id);
                match msg.res {
                    Ok(()) => {
                        if let Some(i) = i {
                            self.tabs[i].error = None;
                            self.tabs[i].status = format!("已导出 {}", msg.path.display());
                        }
                        self.rt.log(&format!("导出成功 {}", msg.path.display()));
                    }
                    Err(e) => {
                        if let Some(i) = i {
                            self.tabs[i].status = String::from("导出失败");
                            self.tabs[i].error = Some(e.clone());
                        }
                        self.rt
                            .log(&format!("导出失败 {}: {e}", msg.path.display()));
                    }
                }
            }
        }
        let _ = ctx;
    }

    fn run_search(&mut self) {
        // 搜索索引改扫展平后的全部文字：块内文字与块属性（ATTRIB）也能搜到。
        let Some(doc) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let hits = match &doc.flat {
            Some(flat) => kurisucad_search::search_iter(
                flat.texts.iter().map(|ft| &ft.text),
                &doc.search_query,
            ),
            None => Vec::new(),
        };
        doc.search_hit_set.clear();
        for h in &hits {
            doc.search_hit_set.insert(h.text_index);
        }
        doc.search_hits = hits;
        doc.search_current = 0;
        let idx = doc.search_hits.first().map(|h| h.text_index);
        let target = idx.and_then(|i| {
            doc.flat
                .as_ref()
                .and_then(|f| f.texts.get(i))
                .map(|ft| ft.text.clone())
        });
        if let Some(t) = target {
            focus_on_text(&mut doc.view, &t);
        }
    }

    fn jump_search(&mut self, delta: isize) {
        let Some(doc) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        if doc.search_hits.is_empty() {
            return;
        }
        let n = doc.search_hits.len();
        let cur = doc.search_current as isize;
        let next = ((cur + delta) % n as isize + n as isize) % n as isize;
        doc.search_current = next as usize;
        let hit_index = doc.search_hits[doc.search_current].text_index;
        let target = doc
            .flat
            .as_ref()
            .and_then(|f| f.texts.get(hit_index))
            .map(|ft| ft.text.clone());
        if let Some(t) = target {
            focus_on_text(&mut doc.view, &t);
        }
    }

    /// 自绘标题栏（与 kurisuPDF 一致）：图标 + 应用名 + 当前标签标题 + 拖拽 + 最小化/最大化/关闭。
    fn title_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.icon_tex.is_none() {
            self.icon_tex = load_icon_texture(ctx);
        }
        let icon_tex = self.icon_tex.clone();
        let h = 30.0;
        let title = match self.active() {
            Some(t) if t.file.is_some() => format!("{}  —  {}", APP_NAME, t.title()),
            Some(t) if t.loading => format!("{}  —  {}", APP_NAME, t.title()),
            _ => APP_NAME.to_string(),
        };
        let mut toggle_fullscreen = false;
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
                // 标题栏右键：Windows 风格窗口菜单（还原/最大化/最小化/全屏/关闭）
                let maxed_now = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                resp.context_menu(|ui| {
                    ui.set_min_width(150.0);
                    if icons::menu_item(
                        ui,
                        "window_max",
                        if maxed_now { "还原" } else { "最大化" },
                        false,
                        true,
                    )
                    .clicked()
                    {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed_now));
                        ui.close();
                    }
                    if icons::menu_item(ui, "minus", "最小化", false, true).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        ui.close();
                    }
                    if icons::menu_item(ui, "fit_page", "切换全屏  F11", false, true).clicked()
                    {
                        toggle_fullscreen = true;
                        ui.close();
                    }
                    ui.separator();
                    if icons::menu_item(ui, "close", "关闭窗口", false, true).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        ui.close();
                    }
                });

                let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                for (i, (name, tip)) in [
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
                    let resp = ui.interact(r, id, egui::Sense::click()).on_hover_text(tip);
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
                    // 固定 16×16 图标区域，避免按钮较窄时单线的最小化图标被缩成不足 1px 而看不见
                    let icon_rect =
                        egui::Rect::from_center_size(r.center(), egui::vec2(16.0, 16.0));
                    icons::paint(ui.painter(), icon_rect, name, color);
                    if resp.clicked() {
                        match i {
                            0 => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                            1 => ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed)),
                            _ => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                        }
                    }
                }
            });
        if toggle_fullscreen {
            self.fullscreen = !self.fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
        }
    }
}

/// 按扩展名/魔数判断是否为 SketchUp .skp 文件。
/// VFF 与旧版 MFC 容器的头部魔数都是 `FF FE FF 0E`。
fn is_skp_file(path: &Path) -> bool {
    if path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("skp"))
        .unwrap_or(false)
    {
        return true;
    }
    // 兜底：读头部 4 字节魔数。
    if let Ok(mut f) = std::fs::File::open(path) {
        use std::io::Read;
        let mut buf = [0u8; 4];
        if f.read_exact(&mut buf).is_ok() {
            return buf == [0xFF, 0xFE, 0xFF, 0x0E];
        }
    }
    false
}

fn load_scene(
    path: &Path,
    skp_projection: Option<kurisucad_skp::Projection>,
) -> Result<(Scene, flatten::FlatScene, Option<[f64; 4]>), String> {
    // SketchUp .skp：走 kurisucad-skp 线稿转换（不经 kurisuengine 侧车）。
    if is_skp_file(path) {
        return load_skp_scene(path, skp_projection.unwrap_or_default());
    }
    // 场景 NDJSON（测试样本/自动验收夹具）：直接解析，不走侧车。
    if path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("ndjson"))
        .unwrap_or(false)
    {
        let file = std::fs::File::open(path).map_err(|e| format!("读取场景失败：{e}"))?;
        let scene = kurisucad_scene::parse_scene_reader(std::io::BufReader::new(file))
            .map_err(|e| format!("场景格式错误：{e}"))?;
        let flat = flatten::flatten(&scene);
        let main_sheet = pick_main_sheet(&scene, &flat);
        return Ok((scene, flat, main_sheet));
    }
    let exe = kurisucad_engine::locate_sidecar().ok_or_else(|| {
        "找不到侧车 kurisuengine.exe（请放在主程序同目录，或设置环境变量 KURISUCAD_ENGINE）"
            .to_string()
    })?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("kurisucad-{}-{nanos:x}", std::process::id()));
    std::fs::create_dir_all(&tmp).map_err(|e| format!("创建临时目录失败：{e}"))?;
    let out = tmp.join("scene.ndjson");
    let _ = std::fs::remove_file(&out);
    kurisucad_engine::run_scene(&exe, path, &out, kurisucad_engine::DEFAULT_TIMEOUT)
        .map_err(|e| e.to_string())?;
    let file = std::fs::File::open(&out).map_err(|e| format!("读取场景失败：{e}"))?;
    let scene = kurisucad_scene::parse_scene_reader(std::io::BufReader::new(file))
        .map_err(|e| format!("场景格式错误：{e}"))?;
    // 读完即删临时场景文件（图纸文字不留在临时目录）。
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_dir(&tmp);
    if scene.stats.serialized == 0 && scene.entities.is_empty() && scene.layouts.is_empty() {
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

/// 判断是否为三维网格格式（glTF/OBJ/STL/PLY）。
fn is_mesh_file(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("gltf") | Some("glb") | Some("obj") | Some("stl") | Some("ply")
    )
}

/// 网格文件 → kurisucad_mesh::MeshScene（3D 线框查看用）。
fn load_mesh_scene(path: &Path) -> Result<kurisucad_mesh::MeshScene, String> {
    kurisucad_mesh::import(path, kurisucad_mesh::FeaturesHint::default())
        .map_err(|e| format!("网格解析失败：{e}"))
}

/// SketchUp .skp → 二维线稿 Scene（kurisucad-skp），再展平。
fn load_skp_scene(
    path: &Path,
    projection: kurisucad_skp::Projection,
) -> Result<(Scene, flatten::FlatScene, Option<[f64; 4]>), String> {
    let opts = kurisucad_skp::SkpOptions {
        projection,
        ..Default::default()
    };
    let scene = kurisucad_skp::skp_to_scene(path, &opts).map_err(|e| e.to_string())?;
    if scene.stats.entities == 0 && scene.stats.texts == 0 {
        return Err("这张 SketchUp 文件没有可显示的线稿".to_string());
    }
    let flat = flatten::flatten(&scene);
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

/// PDF 图幅/窗口适配的小预览：纸面矩形 + 窗口出图尺寸矩形（超出标红）。
fn draw_pdf_preview(ui: &mut egui::Ui, info: &pdf_export::FitInfo) {
    let avail_w = ui.available_width().clamp(260.0, 480.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(avail_w, 132.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let visuals = ui.visuals();
    let max_w = (avail_w - 20.0).max(80.0);
    let max_h = 108.0;
    let pw = info.paper_w_mm as f32;
    let ph = info.paper_h_mm as f32;
    let s = (max_w / pw).min(max_h / ph);
    let page_w = pw * s;
    let page_h = ph * s;
    let page = Rect::from_center_size(rect.center(), egui::vec2(page_w, page_h));
    painter.rect_filled(page, 1.0, Color32::WHITE);
    painter.rect_stroke(
        page,
        1.0,
        Stroke::new(1.2, visuals.widgets.noninteractive.fg_stroke.color),
        egui::StrokeKind::Middle,
    );
    let cw = (info.need_w_mm as f32).max(0.0) * s;
    let ch = (info.need_h_mm as f32).max(0.0) * s;
    let content = Rect::from_center_size(page.center(), egui::vec2(cw, ch));
    let col = if info.fits {
        markup::SELECTION_COLOR
    } else {
        Color32::from_rgb(220, 40, 40)
    };
    let clipped = painter.with_clip_rect(page);
    clipped.rect_filled(
        content,
        0.0,
        Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 50),
    );
    clipped.rect_stroke(
        content,
        0.0,
        Stroke::new(1.6, col),
        egui::StrokeKind::Middle,
    );
    painter.rect_stroke(
        page,
        1.0,
        Stroke::new(1.2, visuals.widgets.noninteractive.fg_stroke.color),
        egui::StrokeKind::Middle,
    );
    painter.text(
        Pos2::new(page.left() + 4.0, page.top() + 3.0),
        egui::Align2::LEFT_TOP,
        format!(
            "{} × {} mm",
            pdf_export::fmt_units(pw as f64),
            pdf_export::fmt_units(ph as f64)
        ),
        FontId::proportional(10.5),
        Color32::from_rgb(80, 70, 62),
    );
}

fn vsep(ui: &mut egui::Ui) {
    ui.add_space(2.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 18.0), egui::Sense::hover());
    ui.painter().rect_filled(
        rect,
        0.0,
        ui.visuals().widgets.noninteractive.bg_stroke.color,
    );
    ui.add_space(2.0);
}

impl eframe::App for CadviewApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let bench_start = self.bench.as_ref().map(|_| std::time::Instant::now());
        if let Some(mut b) = self.bench.take() {
            b.begin_frame(self);
            self.bench = Some(b);
        }
        let ctx = ui.ctx().clone();
        if let Some(f) = ctx.input(|i| i.viewport().fullscreen) {
            self.fullscreen = f;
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
            if (sz.0 - self.win_size.0).abs() > 2.0 || (sz.1 - self.win_size.1).abs() > 2.0 {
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
                self.open_path(PathBuf::from(p), &ctx);
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }

        // 拖放打开：支持一次拖入多个文件，各自一个标签页。
        let mut dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        dropped.extend(titlebar::take_dropped_files());
        for p in dropped {
            self.open_path(p, &ctx);
        }

        // 快捷键
        let typing = ctx.egui_wants_keyboard_input();
        if !typing {
            let mut key_cmds: Vec<Cmd> = Vec::new();
            let mut close_help_on_esc = false;
            let mut cancel_window_pick = false;
            let mut close_view_pdf_on_esc = false;
            ctx.input(|i| {
                let cmd_mod = i.modifiers.command;
                let shift = i.modifiers.shift;
                if cmd_mod && i.key_pressed(egui::Key::O) {
                    key_cmds.push(Cmd::Open);
                }
                if cmd_mod && i.key_pressed(egui::Key::W) {
                    key_cmds.push(Cmd::CloseTab);
                }
                if cmd_mod && i.key_pressed(egui::Key::N) {
                    key_cmds.push(Cmd::NewTab);
                }
                if cmd_mod && i.key_pressed(egui::Key::Q) {
                    key_cmds.push(Cmd::Quit);
                }
                if cmd_mod && i.key_pressed(egui::Key::Tab) {
                    key_cmds.push(if shift { Cmd::PrevTab } else { Cmd::NextTab });
                }
                if cmd_mod && i.key_pressed(egui::Key::F) {
                    key_cmds.push(Cmd::FocusSearch);
                }
                if cmd_mod && i.key_pressed(egui::Key::Z) {
                    key_cmds.push(if shift { Cmd::Redo } else { Cmd::Undo });
                }
                if cmd_mod && i.key_pressed(egui::Key::Y) {
                    key_cmds.push(Cmd::Redo);
                }
                if i.key_pressed(egui::Key::F1) {
                    key_cmds.push(Cmd::About);
                }
                if i.key_pressed(egui::Key::F3) {
                    key_cmds.push(if shift { Cmd::PrevHit } else { Cmd::NextHit });
                }
                if i.key_pressed(egui::Key::F5) {
                    key_cmds.push(Cmd::Reload);
                }
                if i.key_pressed(egui::Key::F11) {
                    key_cmds.push(Cmd::Fullscreen);
                }
                if !cmd_mod && (i.key_pressed(egui::Key::F) || i.key_pressed(egui::Key::Home)) {
                    key_cmds.push(Cmd::Fit);
                }
                if !cmd_mod && i.key_pressed(egui::Key::H) {
                    key_cmds.push(Cmd::HandTool);
                }
                if !cmd_mod && i.key_pressed(egui::Key::M) {
                    key_cmds.push(Cmd::MeasureDistance);
                }
                if !cmd_mod && i.key_pressed(egui::Key::A) {
                    key_cmds.push(Cmd::MeasureArea);
                }
                if !cmd_mod && i.key_pressed(egui::Key::G) {
                    key_cmds.push(Cmd::MeasureAngle);
                }
                if !cmd_mod && i.key_pressed(egui::Key::R) {
                    key_cmds.push(Cmd::MeasureRadius);
                }
                if !cmd_mod && i.key_pressed(egui::Key::L) {
                    key_cmds.push(Cmd::MeasurePolyline);
                }
                if !cmd_mod && i.key_pressed(egui::Key::T) {
                    key_cmds.push(Cmd::TextNote);
                }
                if i.key_pressed(egui::Key::Escape) {
                    if self.view_pdf_picking {
                        cancel_window_pick = true;
                    } else if self.about_open {
                        close_help_on_esc = true;
                    } else if self.view_pdf_open {
                        close_view_pdf_on_esc = true;
                    } else {
                        key_cmds.push(Cmd::CancelTool);
                    }
                }
                if (i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals))
                    && !i.modifiers.alt
                {
                    key_cmds.push(Cmd::ZoomIn);
                }
                if i.key_pressed(egui::Key::Minus) && !i.modifiers.alt {
                    key_cmds.push(Cmd::ZoomOut);
                }
            });
            // 方向键平移（每次约 80 像素）
            let (left, right, up, down) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::ArrowDown),
                )
            });
            if left || right || up || down {
                if let Some(doc) = self.active_mut() {
                    let step = 80.0 / doc.view.scale.max(1e-12);
                    if left {
                        doc.view.center[0] -= step;
                    }
                    if right {
                        doc.view.center[0] += step;
                    }
                    if up {
                        doc.view.center[1] += step;
                    }
                    if down {
                        doc.view.center[1] -= step;
                    }
                    doc.last_interaction = std::time::Instant::now();
                }
            }
            if close_help_on_esc {
                self.about_open = false;
            }
            if cancel_window_pick {
                self.view_pdf_picking = false;
                self.view_pdf_pick_start = None;
                self.view_pdf_open = true;
                if let Some(doc) = self.active_mut() {
                    doc.status = String::from("已取消 PDF 导出窗口框选");
                }
            }
            if close_view_pdf_on_esc {
                self.view_pdf_open = false;
            }
            for c in key_cmds {
                self.run_cmd(c, &ctx);
            }
        }

        self.sync_title(&ctx);

        // ===== 自绘标题栏 =====
        self.title_bar(ui, &ctx);

        // ===== 工具栏（菜单 + 图标组，与 kurisuPDF 同风格） =====
        let mut pending_cmd: Option<Cmd> = None;
        let st = self.menu_state();
        let active_idx = self.active_tab;
        let mut search_changed = false;
        let focus_req = std::mem::take(&mut self.focus_search);
        egui::Panel::top("toolbar")
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::symmetric(6, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);

                    if let Some(Some(c)) = icons::menu_button(ui, "file", "文件", ICON_BTN, |ui| {
                        commands::file_menu_ui(ui, &st)
                    }) {
                        pending_cmd = Some(c);
                    }
                    if let Some(Some(c)) = icons::menu_button(ui, "eye", "视图", ICON_BTN, |ui| {
                        commands::view_menu_ui(ui, &st)
                    }) {
                        pending_cmd = Some(c);
                    }
                    if let Some(Some(c)) =
                        icons::menu_button(ui, "settings", "工具", ICON_BTN, |ui| {
                            commands::tools_menu_ui(ui, &st)
                        })
                    {
                        pending_cmd = Some(c);
                    }
                    if let Some(Some(c)) =
                        icons::menu_button(ui, "export", "导出", ICON_BTN, |ui| {
                            commands::export_menu_ui(ui, &st)
                        })
                    {
                        pending_cmd = Some(c);
                    }
                    if let Some(Some(c)) = icons::menu_button(ui, "help", "帮助", ICON_BTN, |ui| {
                        commands::help_menu_ui(ui, &st)
                    }) {
                        pending_cmd = Some(c);
                    }
                    vsep(ui);

                    if icons::button(ui, "open", "打开 DWG/DXF  (Ctrl+O)", true, false, ICON_BTN)
                        .clicked()
                    {
                        pending_cmd = Some(Cmd::Open);
                    }
                    if !self.recent.is_empty() {
                        let recent = self.recent.clone();
                        let mut picked: Option<PathBuf> = None;
                        icons::menu_button(ui, "clock", "最近打开", ICON_BTN, |ui| {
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
                            self.open_path(p, &ctx);
                        }
                    }
                    if icons::button(
                        ui,
                        "fit_page",
                        "适应窗口  (F / 双击画布)",
                        st.has_scene,
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::Fit);
                    }
                    if icons::button(
                        ui,
                        "zoom_in",
                        "放大  (Ctrl+= 或 +)",
                        st.has_scene,
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::ZoomIn);
                    }
                    if icons::button(
                        ui,
                        "zoom_out",
                        "缩小  (Ctrl+- 或 -)",
                        st.has_scene,
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::ZoomOut);
                    }
                    vsep(ui);

                    if icons::button(ui, "sidebar", "图层面板", true, self.show_layers, ICON_BTN)
                        .clicked()
                    {
                        pending_cmd = Some(Cmd::ToggleLayers);
                    }
                    if icons::button(ui, "list", "信息面板", true, self.show_info, ICON_BTN)
                        .clicked()
                    {
                        pending_cmd = Some(Cmd::ToggleInfo);
                    }
                    vsep(ui);

                    let hand_tip = if st.hand_tool {
                        "手型平移（已开启：左键拖动平移视图；按 H 或 Esc 关闭）"
                    } else {
                        "手型平移（按 H 开启：左键拖动平移视图，不触发框选缩放）"
                    };
                    if icons::button(
                        ui,
                        "mode_hand",
                        hand_tip,
                        st.has_scene,
                        st.hand_tool,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::HandTool);
                    }
                    vsep(ui);

                    if icons::button(
                        ui,
                        "measure_len",
                        "测量两点距离  (M)",
                        st.has_scene,
                        st.measure_kind == 1,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::MeasureDistance);
                    }
                    if icons::button(
                        ui,
                        "measure_area",
                        "面积/周长测量：逐点点击，围成多边形；双击完成；右键退一点，Esc 退出  (A)",
                        st.has_scene,
                        st.measure_kind == 2,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::MeasureArea);
                    }
                    if icons::button(
                        ui,
                        "polyline",
                        "连续长度（折线）：逐点点击，双击完成；右键退一点  (L)",
                        st.has_scene,
                        st.measure_kind == 5,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::MeasurePolyline);
                    }
                    if icons::button(
                        ui,
                        "angle",
                        "三点角度测量：依次点两边与顶点（中间点为顶点）  (G)",
                        st.has_scene,
                        st.measure_kind == 3,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::MeasureAngle);
                    }
                    if icons::button(
                        ui,
                        "radius",
                        "三点定圆测半径/直径/周长/面积  (R)",
                        st.has_scene,
                        st.measure_kind == 4,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::MeasureRadius);
                    }
                    if icons::button(
                        ui,
                        "text",
                        "添加文字标注  (T)",
                        st.has_scene,
                        st.measure_kind == 6,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::TextNote);
                    }
                    if icons::button(
                        ui,
                        "undo",
                        "撤销标注编辑  (Ctrl+Z)",
                        st.can_undo,
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::Undo);
                    }
                    if icons::button(
                        ui,
                        "redo",
                        "重做标注编辑  (Ctrl+Y)",
                        st.can_redo,
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::Redo);
                    }
                    if icons::button(
                        ui,
                        "clear",
                        "清除全部测量与文字标注",
                        st.has_annotations,
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::ClearAnnotations);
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
                    if let Some(doc) = self.tabs.get_mut(active_idx) {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut doc.search_query)
                                .desired_width(130.0)
                                .font(FontId::proportional(13.0))
                                .hint_text("查找文字 (Ctrl+F)"),
                        );
                        if focus_req {
                            resp.request_focus();
                        }
                        if resp.changed() {
                            search_changed = true;
                        }
                    }
                    if icons::button(
                        ui,
                        "prev",
                        "上一个命中  (Shift+F3)",
                        st.has_hits,
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::PrevHit);
                    }
                    if icons::button(ui, "next", "下一个命中  (F3)", st.has_hits, false, ICON_BTN)
                        .clicked()
                    {
                        pending_cmd = Some(Cmd::NextHit);
                    }
                    if st.has_hits {
                        let (cur, total) = self
                            .active()
                            .map_or((0, 0), |d| (d.search_current + 1, d.search_hits.len()));
                        let resp =
                            ui.label(egui::RichText::new(format!("{cur}/{total}")).size(12.0));
                        if total > 200 {
                            resp.on_hover_text(format!(
                                "每帧最多高亮视口内前 200 个命中（共 {total} 个）"
                            ));
                        }
                    }
                    vsep(ui);

                    if icons::button(
                        ui,
                        "export",
                        "导出当前视图 PNG（所见即所得）",
                        st.has_scene && !st.loading,
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::ExportViewPng);
                    }
                    if icons::button(
                        ui,
                        "printer",
                        "导出当前视图/窗口 PDF（可选比例尺与图幅）",
                        st.has_scene && !st.loading && !st.exporting,
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::ExportViewPdf);
                    }
                    if icons::button(ui, "photo", "导出 PNG 整图", st.can_export, false, ICON_BTN)
                        .clicked()
                    {
                        pending_cmd = Some(Cmd::ExportPng);
                    }
                    if icons::button(ui, "file", "导出 SVG 整图", st.can_export, false, ICON_BTN)
                        .clicked()
                    {
                        pending_cmd = Some(Cmd::ExportSvg);
                    }
                    if icons::button(ui, "pdf", "导出 PDF 整图", st.can_export, false, ICON_BTN)
                        .clicked()
                    {
                        pending_cmd = Some(Cmd::ExportPdf);
                    }
                    if icons::button(
                        ui,
                        "pages",
                        "导出拆图 PDF（按图框多页）",
                        st.can_export,
                        false,
                        ICON_BTN,
                    )
                    .clicked()
                    {
                        pending_cmd = Some(Cmd::ExportSheetsPdf);
                    }
                    vsep(ui);

                    let theme_icon = if self.dark {
                        "theme_light"
                    } else {
                        "theme_dark"
                    };
                    let theme_tip = if self.dark {
                        "切换到浅色主题"
                    } else {
                        "切换到深色主题"
                    };
                    if icons::button(ui, theme_icon, theme_tip, true, false, ICON_BTN).clicked() {
                        pending_cmd = Some(Cmd::ToggleTheme);
                    }
                    if icons::button(ui, "help", "帮助与关于  (F1)", true, false, ICON_BTN)
                        .clicked()
                    {
                        pending_cmd = Some(Cmd::About);
                    }
                });
            });
        if let Some(c) = pending_cmd.take() {
            self.run_cmd(c, &ctx);
        }
        if search_changed {
            self.run_search();
        }

        // ===== 标签栏 =====
        self.tab_strip(ui, &ctx);

        // ===== 底部状态栏 =====
        let mut want_info = false;
        egui::Panel::bottom("statusbar")
            .exact_size(26.0)
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::symmetric(8, 3)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(doc) = self.tabs.get(self.active_tab) {
                        if let Some(f) = &doc.file {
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
                        if doc.loading || self.exporting {
                            ui.spinner();
                        }
                        if let Some(err) = &doc.error {
                            ui.colored_label(ui.visuals().error_fg_color, err);
                        } else {
                            ui.label(egui::RichText::new(&doc.status).size(12.0));
                        }
                        if self.font_missing {
                            ui.separator();
                            ui.colored_label(
                                egui::Color32::from_rgb(220, 160, 40),
                                "未找到系统中文字体，中文可能显示异常",
                            );
                        }
                        if let Some(c) = &doc.frame_cache {
                            if c.fills_truncated || c.points_truncated {
                                ui.separator();
                                let what = match (c.fills_truncated, c.points_truncated) {
                                    (true, true) => "填充/点",
                                    (true, false) => "填充",
                                    _ => "点",
                                };
                                ui.colored_label(
                                    egui::Color32::from_rgb(220, 160, 40),
                                    format!("部分{what}显示已截断（放大查看细节）"),
                                );
                            }
                        }
                        if let Some(scene) = &doc.scene {
                            let tch = scene
                                .stats
                                .by_kind
                                .get("tch_entities")
                                .copied()
                                .unwrap_or(0);
                            let proxy_empty =
                                scene.stats.by_kind.get("proxy_empty").copied().unwrap_or(0);
                            if proxy_empty > 0 {
                                ui.colored_label(
                                    ui.visuals().warn_fg_color,
                                    "含代理对象但未保存代理图形，请导 T3 或 DXF",
                                );
                            } else if tch > 0 {
                                ui.colored_label(
                                    ui.visuals().warn_fg_color,
                                    if scene.stats.proxy_rendered > 0 {
                                        "含天正/自定义对象（已按代理图形只读显示）"
                                    } else {
                                        "含天正对象，请导 T3 或 DXF"
                                    },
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
                                    want_info = true;
                                }
                            }
                            if !doc.measure_text.is_empty() {
                                ui.colored_label(
                                    ui.visuals().error_fg_color,
                                    doc.measure_text.replace('\n', "  "),
                                );
                            } else if doc.hand_tool {
                                ui.label(
                                    egui::RichText::new("手型平移：左键拖动平移视图")
                                        .size(12.0)
                                        .weak(),
                                );
                            } else if doc.measure_kind != 0 {
                                let n = doc.measure_pts.len();
                                let hint = match doc.measure_kind {
                                    1 => format!("距离测量：已选 {n}/2 点"),
                                    2 => format!("面积测量：已选 {n} 点（双击完成）"),
                                    3 => format!("角度测量：已选 {n}/3 点"),
                                    4 => format!("半径测量：已选 {n}/3 点"),
                                    5 => format!("折线长度：已选 {n} 点（双击完成）"),
                                    6 => String::from("文字标注：点击放置位置"),
                                    _ => String::new(),
                                };
                                ui.label(egui::RichText::new(hint).size(12.0).weak());
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if let Some(scene) = &doc.scene {
                                        if !scene.layouts.is_empty() {
                                            let space = doc
                                                .layout
                                                .and_then(|i| scene.layouts.get(i))
                                                .map(|l| format!("布局: {}", l.name))
                                                .unwrap_or_else(|| String::from("模型"));
                                            ui.label(egui::RichText::new(space).size(12.0));
                                            ui.separator();
                                        }
                                    }
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "缩放 {:.3} px/单位",
                                            doc.view.scale
                                        ))
                                        .size(12.0),
                                    );
                                    ui.separator();
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "中心 ({:.2}, {:.2})",
                                            doc.view.center[0], doc.view.center[1]
                                        ))
                                        .size(12.0),
                                    );
                                    if let Some(w) = self.cursor_world {
                                        ui.separator();
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "光标 ({:.2}, {:.2})",
                                                w[0], w[1]
                                            ))
                                            .size(12.0),
                                        );
                                    }
                                },
                            );
                        }
                    } else {
                        ui.label(egui::RichText::new("就绪 — 打开 DWG/DXF 开始").size(12.0));
                    }
                });
            });
        if want_info {
            self.show_info = true;
        }
        // ===== 左侧图层面板（底部内嵌布局栏，宽度与面板一致） =====
        let active_idx = self.active_tab;
        let mut toggle_all: Option<bool> = None;
        let mut isolate: Option<usize> = None;
        let mut layer_toggle: Option<(usize, bool)> = None;
        let mut toggle_gray: Option<bool> = None;
        let mut highlight_color: Option<[u8; 3]> = None;
        let mut clear_overrides = false;
        let mut override_set: Option<(usize, Option<[u8; 3]>)> = None;
        let mut override_linetype: Option<(usize, Option<String>)> = None;
        let mut override_lineweight: Option<(usize, Option<f32>)> = None;
        let mut isolate_layer: Option<usize> = None;
        let mut highlight_layer: Option<usize> = None;
        let mut clear_layer: Option<usize> = None;
        let mut save_preset = false;
        let mut delete_preset: Option<usize> = None;
        let mut apply_preset: Option<LayerPreset> = None;
        let mut expand_layers = false;
        let mut collapse_layers = false;
        let layers_open = self.show_layers
            && self
                .tabs
                .get(active_idx)
                .map_or(false, |d| d.scene.is_some());
        if layers_open {
            let collapsed = self.layers_collapsed;
            let panel_w = if collapsed {
                44.0
            } else {
                self.layers_width.clamp(160.0, 640.0)
            };
            // 收窄和展开使用不同的面板 id，避免收窄时的 44px 覆盖展开后的记忆宽度。
            let panel_id = if collapsed {
                "layers_collapsed"
            } else {
                "layers"
            };
            let panel_resp = egui::Panel::left(panel_id)
                .resizable(!collapsed)
                .default_size(panel_w)
                .size_range(if collapsed { 44.0..=44.0 } else { 160.0..=640.0 })
                .show(ui, |ui| {
                    // 布局栏内嵌在图层面板底部：宽度自动与图层面板一致，放不下时用下拉菜单。
                    self.layout_bar(ui, &ctx);
                    if self.layers_collapsed {
                        ui.add_space(4.0);
                        ui.vertical_centered(|ui| {
                            if icons::button(ui, "layers", "展开图层面板", true, false, 30.0)
                                .clicked()
                            {
                                expand_layers = true;
                            }
                        });
                    } else {
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.strong("图层");
                            if ui.small_button("全部开").clicked() {
                                toggle_all = Some(true);
                            }
                            if ui.small_button("全部关").clicked() {
                                toggle_all = Some(false);
                            }
                            if ui.small_button("收窄").clicked() {
                                collapse_layers = true;
                            }
                        });
                        if let Some(doc) = self.tabs.get(active_idx) {
                            ui.add_space(2.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .selectable_label(doc.gray_mode, "灰显")
                                    .on_hover_text(
                                        "灰显模式：把没有标亮（无显示色覆盖）的图层统一按灰色显示；与“标亮”独立开关",
                                    )
                                    .clicked()
                                {
                                    toggle_gray = Some(!doc.gray_mode);
                                }
                                let mut hc = doc.highlight_color;
                                if ui
                                    .color_edit_button_srgb(&mut hc)
                                    .on_hover_text("当前标亮色：点图层右侧“标”按钮即把该层设为此色（每层可单独改色）")
                                    .changed()
                                {
                                    highlight_color = Some(hc);
                                }
                                if ui
                                    .small_button("全部还原")
                                    .on_hover_text("清除所有图层的颜色/线型/线宽覆盖，并关闭灰显")
                                    .clicked()
                                {
                                    clear_overrides = true;
                                }
                            });
                            // AutoCAD 标准索引色预置标亮色。
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new("标亮色").size(10.5).weak(),
                                );
                                for &(name, rgb) in crate::MORANDI_COLORS {
                                    let (rect, resp) = ui.allocate_exact_size(
                                        egui::vec2(16.0, 16.0),
                                        egui::Sense::click(),
                                    );
                                    let c = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                                    ui.painter().rect_filled(rect, 3.0, c);
                                    let active = doc.highlight_color == rgb;
                                    ui.painter().rect_stroke(
                                        rect,
                                        3.0,
                                        Stroke::new(
                                            if active { 2.0 } else { 1.0 },
                                            if active {
                                                ui.visuals().strong_text_color()
                                            } else {
                                                ui.visuals().widgets.noninteractive.bg_stroke.color
                                            },
                                        ),
                                        egui::StrokeKind::Middle,
                                    );
                                    if resp
                                        .on_hover_text(format!(
                                            "{name}  #{:02X}{:02X}{:02X}",
                                            rgb[0], rgb[1], rgb[2]
                                        ))
                                        .clicked()
                                    {
                                        highlight_color = Some(rgb);
                                    }
                                }
                            });
                        }
                        ui.add_space(2.0);
                        ui.separator();
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            if let Some(doc) = self.tabs.get(active_idx) {
                                if let Some(scene) = &doc.scene {
                                    for (i, layer) in scene.layers.iter().enumerate() {
                                        let vis = doc
                                            .layers_visible
                                            .get(i)
                                            .copied()
                                            .unwrap_or(true);
                                        let override_color = doc
                                            .layers_color_override
                                            .get(i)
                                            .copied()
                                            .flatten();
                                        let lt_override = doc
                                            .layers_linetype_override
                                            .get(i)
                                            .cloned()
                                            .flatten();
                                        let lw_override = doc
                                            .layers_lineweight_override
                                            .get(i)
                                            .copied()
                                            .flatten();
                                        let adjusted = override_color.is_some()
                                            || lt_override.is_some()
                                            || lw_override.is_some();
                                        ui.horizontal(|ui| {
                                            let mut v = vis;
                                            if ui.checkbox(&mut v, "").changed() {
                                                layer_toggle = Some((i, v));
                                            }
                                            let mut col = override_color.unwrap_or(layer.color);
                                            let resp = ui
                                                .color_edit_button_srgb(&mut col)
                                                .on_hover_text(
                                                    "点击设置该层显示色（标亮色）；右键可清除",
                                                );
                                            if resp.changed() {
                                                override_set = Some((i, Some(col)));
                                            }
                                            if ui
                                                .small_button("标")
                                                .on_hover_text(
                                                    "标亮此层：把该层设成当前标亮色（与“灰显”独立）",
                                                )
                                                .clicked()
                                            {
                                                highlight_layer = Some(i);
                                            }
                                            let label = if layer.name.is_empty() {
                                                format!("图层 {i}")
                                            } else {
                                                layer.name.clone()
                                            };
                                            let text_color = if vis {
                                                ui.visuals().text_color()
                                            } else {
                                                ui.visuals().weak_text_color()
                                            };
                                            // 有调整的图层加一个小圆点标记。
                                            let marker = if adjusted { "●" } else { "" };
                                            let full_name = label.clone();
                                            let resp = ui
                                                .add(
                                                    egui::Label::new(
                                                        egui::RichText::new(format!(
                                                            "{marker} {label}"
                                                        ))
                                                        .color(text_color),
                                                    )
                                                    .sense(egui::Sense::click())
                                                    .truncate(),
                                                )
                                                .on_hover_text(format!(
                                                    "{full_name}\n双击：独显该层（再次双击恢复全部）\n右键：标亮/线型/线宽等操作"
                                                ));
                                            if resp.double_clicked() {
                                                isolate = Some(i);
                                            }
                                            resp.context_menu(|ui| {
                                                ui.set_min_width(180.0);
                                                if icons::menu_item(
                                                    ui, "close", "隐藏此层", false, true,
                                                )
                                                .clicked()
                                                {
                                                    layer_toggle = Some((i, false));
                                                    ui.close();
                                                }
                                                if icons::menu_item(
                                                    ui, "eye", "显示此层", false, true,
                                                )
                                                .clicked()
                                                {
                                                    layer_toggle = Some((i, true));
                                                    ui.close();
                                                }
                                                if icons::menu_item(
                                                    ui, "sidebar", "仅显示此层", false, true,
                                                )
                                                .clicked()
                                                {
                                                    isolate_layer = Some(i);
                                                    ui.close();
                                                }
                                                if icons::menu_item(
                                                    ui,
                                                    "highlight",
                                                    "标亮此层（当前色）",
                                                    false,
                                                    true,
                                                )
                                                .clicked()
                                                {
                                                    highlight_layer = Some(i);
                                                    ui.close();
                                                }
                                                ui.separator();
                                                ui.menu_button("线型", |ui| {
                                                    for (lt, label) in LINETYPE_OPTIONS {
                                                        let cur = lt_override.as_deref()
                                                            == Some(lt);
                                                        if ui
                                                            .selectable_label(cur, *label)
                                                            .clicked()
                                                        {
                                                            override_linetype =
                                                                Some((i, Some(lt.to_string())));
                                                            ui.close();
                                                        }
                                                    }
                                                    if ui
                                                        .selectable_label(
                                                            lt_override.is_none(),
                                                            "默认",
                                                        )
                                                        .clicked()
                                                    {
                                                        override_linetype = Some((i, None));
                                                        ui.close();
                                                    }
                                                });
                                                ui.menu_button("线宽", |ui| {
                                                    for (label, lw) in LINEWEIGHT_OPTIONS {
                                                        let cur = lw_override == Some(*lw);
                                                        if ui
                                                            .selectable_label(cur, *label)
                                                            .clicked()
                                                        {
                                                            override_lineweight =
                                                                Some((i, Some(*lw)));
                                                            ui.close();
                                                        }
                                                    }
                                                    if ui
                                                        .selectable_label(
                                                            lw_override.is_none(),
                                                            "默认",
                                                        )
                                                        .clicked()
                                                    {
                                                        override_lineweight = Some((i, None));
                                                        ui.close();
                                                    }
                                                });
                                                ui.separator();
                                                if icons::menu_item(
                                                    ui,
                                                    "clear",
                                                    "恢复此层全部调整",
                                                    false,
                                                    adjusted,
                                                )
                                                .clicked()
                                                {
                                                    clear_layer = Some(i);
                                                    ui.close();
                                                }
                                            });
                                        });
                                    }
                                }
                            }
                        // 已调整图层摘要：列出存在颜色/线型/线宽覆盖的图层。
                        // 摘要与预设区并入图层列表滚动区：否则列表长时这部分被挤到
                        // 面板底部，溢出到下方 28px 的布局栏上，与布局标签重叠。
                        ui.separator();
                        let adjusted_summary: Vec<(String, String)> =
                            if let Some(doc) = self.tabs.get(active_idx) {
                                if let Some(scene) = &doc.scene {
                                    scene
                                        .layers
                                        .iter()
                                        .enumerate()
                                        .filter_map(|(i, layer)| {
                                            let color = doc
                                                .layers_color_override
                                                .get(i)
                                                .copied()
                                                .flatten();
                                            let lt = doc
                                                .layers_linetype_override
                                                .get(i)
                                                .cloned()
                                                .flatten();
                                            let lw = doc
                                                .layers_lineweight_override
                                                .get(i)
                                                .copied()
                                                .flatten();
                                            if color.is_none() && lt.is_none() && lw.is_none() {
                                                return None;
                                            }
                                            let mut tags = Vec::new();
                                            if let Some(c) = color {
                                                tags.push(format!(
                                                    "色 #{:02X}{:02X}{:02X}",
                                                    c[0], c[1], c[2]
                                                ));
                                            }
                                            if let Some(lt) = &lt {
                                                tags.push(format!("线型 {lt}"));
                                            }
                                            if let Some(lw) = lw {
                                                tags.push(format!("线宽 {:.2}mm", lw / 100.0));
                                            }
                                            let name = if layer.name.is_empty() {
                                                format!("图层 {i}")
                                            } else {
                                                layer.name.clone()
                                            };
                                            Some((name, tags.join(" · ")))
                                        })
                                        .collect()
                                } else {
                                    Vec::new()
                                }
                            } else {
                                Vec::new()
                            };
                        if adjusted_summary.is_empty() {
                            ui.label(
                                egui::RichText::new("无图层被调整").size(10.5).weak(),
                            );
                        } else {
                            ui.label(
                                egui::RichText::new("已调整图层").size(10.5).weak(),
                            );
                            egui::ScrollArea::vertical()
                                .max_height(120.0)
                                .show(ui, |ui| {
                                    for (name, tags) in &adjusted_summary {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                egui::RichText::new(name.as_str())
                                                    .size(11.5),
                                            );
                                            ui.label(
                                                egui::RichText::new(tags.as_str())
                                                    .size(10.0)
                                                    .weak(),
                                            );
                                        });
                                    }
                                });
                        }
                        ui.separator();
                        // 图层显示状态预设：保存/加载。
                        ui.label(
                            egui::RichText::new("图层状态预设").size(10.5).weak(),
                        );
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.preset_name)
                                    .hint_text("预设名称")
                                    .desired_width(90.0),
                            );
                            if ui.small_button("保存").clicked() {
                                save_preset = true;
                            }
                        });
                        if let Some(err) = &self.preset_error {
                            ui.label(egui::RichText::new(err).size(10.0).color(
                                ui.visuals().warn_fg_color,
                            ));
                        }
                        if self.layer_presets.is_empty() {
                            ui.label(
                                egui::RichText::new("还没有保存的预设").size(10.5).weak(),
                            );
                        } else {
                            egui::ScrollArea::vertical()
                                .id_salt("layer_preset_list")
                                .max_height(140.0)
                                .show(ui, |ui| {
                                    let mut to_apply: Option<usize> = None;
                                    let mut to_delete: Option<usize> = None;
                                    for (idx, p) in self.layer_presets.iter().enumerate() {
                                        ui.horizontal(|ui| {
                                            if ui
                                                .button(format!("▶ {}", p.name))
                                                .on_hover_text("应用该预设")
                                                .clicked()
                                            {
                                                to_apply = Some(idx);
                                            }
                                            if ui
                                                .small_button("✕")
                                                .on_hover_text("删除该预设")
                                                .clicked()
                                            {
                                                to_delete = Some(idx);
                                            }
                                        });
                                    }
                                    if let Some(idx) = to_apply {
                                        apply_preset = self.layer_presets.get(idx).cloned();
                                    }
                                    if let Some(idx) = to_delete {
                                        delete_preset = Some(idx);
                                    }
                                });
                        }
                        });
                    }
                });
            if !collapsed {
                let actual_w = panel_resp.response.rect.width();
                if (actual_w - self.layers_width).abs() > 0.5 {
                    self.layers_width = actual_w.clamp(160.0, 640.0);
                    self.layers_width_dirty = true;
                }
            }
        } else if self.layers_width_dirty {
            if !ctx.input(|i| i.pointer.any_down()) {
                self.save_cfg();
                self.layers_width_dirty = false;
            }
        }
        if self.layers_width_dirty && !ctx.input(|i| i.pointer.any_down()) {
            self.save_cfg();
            self.layers_width_dirty = false;
        }
        if expand_layers {
            self.layers_collapsed = false;
        }
        if collapse_layers {
            self.layers_collapsed = true;
        }
        let mut style_changed = false;
        if let Some((i, v)) = layer_toggle {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                if let Some(slot) = doc.layers_visible.get_mut(i) {
                    *slot = v;
                }
            }
            style_changed = true;
        }
        if let Some(v) = toggle_all {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                for slot in &mut doc.layers_visible {
                    *slot = v;
                }
            }
            style_changed = true;
        }
        if let Some(idx) = isolate {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                let only_this =
                    doc.layers_visible
                        .iter()
                        .enumerate()
                        .all(|(j, v)| if j == idx { *v } else { !*v });
                for (j, slot) in doc.layers_visible.iter_mut().enumerate() {
                    *slot = if only_this { true } else { j == idx };
                }
            }
            style_changed = true;
        }
        if let Some((i, c)) = override_set {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                let n = doc.scene.as_ref().map_or(0, |s| s.layers.len());
                if doc.layers_color_override.len() < n {
                    doc.layers_color_override.resize(n, None);
                }
                if let Some(slot) = doc.layers_color_override.get_mut(i) {
                    *slot = c;
                }
            }
            style_changed = true;
        }
        if let Some(v) = toggle_gray {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                doc.gray_mode = v;
            }
            style_changed = true;
        }
        if let Some(c) = highlight_color {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                doc.highlight_color = c;
                doc.status = format!("标亮颜色已改为 #{:02X}{:02X}{:02X}", c[0], c[1], c[2]);
            }
        }
        if let Some((i, lt)) = override_linetype {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                let n = doc.scene.as_ref().map_or(0, |s| s.layers.len());
                if doc.layers_linetype_override.len() < n {
                    doc.layers_linetype_override.resize(n, None);
                }
                if let Some(slot) = doc.layers_linetype_override.get_mut(i) {
                    *slot = lt;
                }
            }
            style_changed = true;
        }
        if let Some((i, lw)) = override_lineweight {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                let n = doc.scene.as_ref().map_or(0, |s| s.layers.len());
                if doc.layers_lineweight_override.len() < n {
                    doc.layers_lineweight_override.resize(n, None);
                }
                if let Some(slot) = doc.layers_lineweight_override.get_mut(i) {
                    *slot = lw;
                }
            }
            style_changed = true;
        }
        if clear_overrides {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                for slot in &mut doc.layers_color_override {
                    *slot = None;
                }
                for slot in &mut doc.layers_linetype_override {
                    *slot = None;
                }
                for slot in &mut doc.layers_lineweight_override {
                    *slot = None;
                }
                doc.gray_mode = false;
                doc.status = String::from("已还原全部图层的显示状态");
            }
            style_changed = true;
        }
        if let Some(layer_i) = isolate_layer {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                for (j, slot) in doc.layers_visible.iter_mut().enumerate() {
                    *slot = j == layer_i;
                }
                if let Some(slot) = doc.layers_visible.get_mut(layer_i) {
                    *slot = true;
                }
                let name = doc
                    .scene
                    .as_ref()
                    .and_then(|s| s.layers.get(layer_i))
                    .map(|l| l.name.clone())
                    .unwrap_or_default();
                doc.status = format!("仅显示图层「{name}」");
            }
            style_changed = true;
        }
        if let Some(layer_i) = highlight_layer {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                let n = doc.scene.as_ref().map_or(0, |s| s.layers.len());
                if doc.layers_color_override.len() < n {
                    doc.layers_color_override.resize(n, None);
                }
                let hc = doc.highlight_color;
                if let Some(slot) = doc.layers_color_override.get_mut(layer_i) {
                    *slot = Some(hc);
                }
                if let Some(slot) = doc.layers_visible.get_mut(layer_i) {
                    *slot = true;
                }
                let name = doc
                    .scene
                    .as_ref()
                    .and_then(|s| s.layers.get(layer_i))
                    .map(|l| l.name.clone())
                    .unwrap_or_default();
                doc.status = format!("已标亮图层「{name}」（如需灰度其它层请点“灰显”）");
            }
            style_changed = true;
        }
        if let Some(layer_i) = clear_layer {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                if let Some(slot) = doc.layers_color_override.get_mut(layer_i) {
                    *slot = None;
                }
                if let Some(slot) = doc.layers_linetype_override.get_mut(layer_i) {
                    *slot = None;
                }
                if let Some(slot) = doc.layers_lineweight_override.get_mut(layer_i) {
                    *slot = None;
                }
                let name = doc
                    .scene
                    .as_ref()
                    .and_then(|s| s.layers.get(layer_i))
                    .map(|l| l.name.clone())
                    .unwrap_or_default();
                doc.status = format!("已还原图层「{name}」的显示状态");
            }
            style_changed = true;
        }
        if save_preset {
            let name = self.preset_name.trim().to_string();
            if name.is_empty() {
                self.preset_error = Some(String::from("请输入预设名称"));
            } else {
                let preset = if let Some(doc) = self.tabs.get(active_idx) {
                    let scene = doc.scene.as_ref();
                    let mut layers = Vec::new();
                    for (i, layer) in scene
                        .map(|s| &s.layers[..])
                        .unwrap_or(&[])
                        .iter()
                        .enumerate()
                    {
                        let color = doc.layers_color_override.get(i).copied().flatten();
                        let linetype = doc.layers_linetype_override.get(i).cloned().flatten();
                        let lineweight = doc.layers_lineweight_override.get(i).copied().flatten();
                        if color.is_some() || linetype.is_some() || lineweight.is_some() {
                            layers.push(PresetLayer {
                                name: layer.name.clone(),
                                color,
                                linetype,
                                lineweight,
                            });
                        }
                    }
                    LayerPreset {
                        name: name.clone(),
                        layers,
                    }
                } else {
                    LayerPreset {
                        name: name.clone(),
                        layers: Vec::new(),
                    }
                };
                self.layer_presets.retain(|p| p.name != name);
                self.layer_presets.push(preset);
                match save_layer_presets(&self.rt.data_dir, &self.layer_presets) {
                    Ok(()) => {
                        self.preset_error = None;
                        if let Some(doc) = self.tabs.get_mut(active_idx) {
                            doc.status = format!("已保存图层预设「{name}」");
                        }
                    }
                    Err(e) => self.preset_error = Some(format!("保存失败：{e}")),
                }
            }
        }
        if let Some(idx) = delete_preset {
            if idx < self.layer_presets.len() {
                let name = self.layer_presets[idx].name.clone();
                self.layer_presets.remove(idx);
                if let Err(e) = save_layer_presets(&self.rt.data_dir, &self.layer_presets) {
                    self.preset_error = Some(format!("删除失败：{e}"));
                } else if let Some(doc) = self.tabs.get_mut(active_idx) {
                    doc.status = format!("已删除预设「{name}」");
                }
            }
        }
        if let Some(preset) = apply_preset {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                let n = doc.scene.as_ref().map_or(0, |s| s.layers.len());
                if doc.layers_color_override.len() < n {
                    doc.layers_color_override.resize(n, None);
                }
                if doc.layers_linetype_override.len() < n {
                    doc.layers_linetype_override.resize(n, None);
                }
                if doc.layers_lineweight_override.len() < n {
                    doc.layers_lineweight_override.resize(n, None);
                }
                let mut applied = 0usize;
                for (i, layer) in doc
                    .scene
                    .as_ref()
                    .map(|s| &s.layers[..])
                    .unwrap_or(&[])
                    .iter()
                    .enumerate()
                {
                    let Some(pl) = preset.layers.iter().find(|p| p.name == layer.name) else {
                        continue;
                    };
                    doc.layers_color_override[i] = pl.color;
                    doc.layers_linetype_override[i] = pl.linetype.clone();
                    doc.layers_lineweight_override[i] = pl.lineweight;
                    applied += 1;
                }
                doc.status = format!(
                    "已应用图层预设「{}」（匹配 {} 个图层）",
                    preset.name, applied
                );
            }
            style_changed = true;
        }
        if style_changed {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                doc.frame_cache = None;
                doc.poly_tile_cache.clear();
                doc.text_tile_cache.clear();
                doc.tile_scale = 0;
                doc.tile_layers = 0;
            }
        }

        // ===== 右侧信息面板 =====
        let mut expand_info = false;
        let mut collapse_info = false;
        let mut sheet_pick: Option<[f64; 4]> = None;
        let info_open = self.show_info
            && self
                .tabs
                .get(active_idx)
                .map_or(false, |d| d.scene.is_some());
        if info_open {
            let info_w = if self.info_collapsed { 44.0 } else { 230.0 };
            egui::Panel::right("info")
                .resizable(!self.info_collapsed)
                .default_size(info_w)
                .size_range(if self.info_collapsed {
                    44.0..=44.0
                } else {
                    180.0..=340.0
                })
                .show(ui, |ui| {
                    if self.info_collapsed {
                        ui.add_space(4.0);
                        ui.vertical_centered(|ui| {
                            if icons::button(ui, "info", "展开图纸信息", true, false, 30.0)
                                .clicked()
                            {
                                expand_info = true;
                            }
                        });
                    } else {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.strong("图纸信息");
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("收窄").clicked() {
                                        collapse_info = true;
                                    }
                                },
                            );
                        });
                        ui.add_space(2.0);
                        ui.separator();
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            if let Some(doc) = self.tabs.get(active_idx) {
                                if let Some(scene) = &doc.scene {
                                    egui::Grid::new("info-grid")
                                        .num_columns(2)
                                        .striped(true)
                                        .show(ui, |ui| {
                                            ui.label("版本");
                                            let dwg = scene.meta.dwg.as_str();
                                            let vlabel = dwg_version_label(dwg);
                                            ui.label(if vlabel.is_empty() {
                                                dwg.to_string()
                                            } else {
                                                format!("{dwg} · {vlabel}")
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
                                            if !scene.layouts.is_empty() {
                                                ui.label("布局数");
                                                ui.label(scene.layouts.len().to_string());
                                                ui.end_row();
                                            }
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
                                                        format!(
                                                            "（可显示 {}）",
                                                            scene.stats.proxy_rendered
                                                        )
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
                                                sheet_pick = Some(s.bbox);
                                            }
                                        }
                                    }
                                }
                            }
                        });
                    }
                });
        }
        if expand_info {
            self.info_collapsed = false;
        }
        if collapse_info {
            self.info_collapsed = true;
        }
        if let Some(bbox) = sheet_pick {
            if let Some(doc) = self.tabs.get_mut(active_idx) {
                doc.pending_fit_bbox = Some(bbox);
                doc.needs_fit = true;
            }
        }

        // ===== 中央画布 =====
        let mut canvas_cmd: Option<Cmd> = None;
        let mut new_cursor_world: Option<Option<[f64; 2]>> = None;
        let canvas_st = self.menu_state();
        let mut new_canvas_rect = self.canvas_rect;
        let toolbar_block = self.sel_toolbar_rect;
        let picking_window = self.view_pdf_picking;
        let modal_open = self.view_pdf_open
            || self.about_open
            || self.active().and_then(|d| d.note_at).is_some();
        let input_blocked = picking_window || modal_open;
        let mut pick_start_local = self.view_pdf_pick_start;
        let mut pick_done: Option<[f64; 4]> = None;
        let mut pick_cancel_click = false;
        egui::CentralPanel::default().show(ui, |ui| {
            let bg = ui.visuals().extreme_bg_color;
            let (response, painter) =
                ui.allocate_painter(ui.available_size(), egui::Sense::click_and_drag());
            let rect = response.rect;
            new_canvas_rect = rect;
            painter.rect_filled(rect, 0.0, bg);

            // 画布右键菜单：测量模式下右键用于退点/取消，不再弹菜单。
            if !picking_window && !modal_open && canvas_st.measure_kind == 0 {
                response.context_menu(|ui| {
                    if let Some(c) = commands::canvas_menu_ui(ui, &canvas_st) {
                        canvas_cmd = Some(c);
                    }
                });
            }

            let Some(doc) = self.tabs.get_mut(active_idx) else {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "点击「打开」或把 DWG/DXF 拖进窗口",
                    FontId::proportional(15.0),
                    ui.visuals().weak_text_color(),
                );
                return;
            };

            let vp = [rect.width() as f64, rect.height() as f64];

            // 3D 网格模式：轨道相机 + 线框绘制，跳过 2D 交互。
            if doc.mesh.is_some() {
                render_mesh_tab(doc, &response, &painter, rect, &ctx, ui, vp);
                return;
            }

            if let Some(b) = doc.pending_fit_bbox.take() {
                doc.view = kurisucad_render::fit_bbox(b, vp);
                doc.needs_fit = false;
                doc.last_interaction = std::time::Instant::now();
            } else if doc.needs_fit {
                if let Some(scene) = &doc.scene {
                    doc.view = kurisucad_render::fit_view(scene, vp);
                }
                doc.needs_fit = false;
                doc.last_interaction = std::time::Instant::now();
            }

            // 窗口选择模式：左键拖出 PDF 导出窗口（不触发平移/缩放/选择）
            if picking_window {
                if response.secondary_clicked() {
                    pick_cancel_click = true;
                }
                if response.drag_started() && ui.input(|i| i.pointer.primary_down()) {
                    pick_start_local = response.interact_pointer_pos();
                }
                if let Some(start) = pick_start_local {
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
                                let w1 = doc.view.screen_to_world(to_rel(min));
                                let w2 = doc.view.screen_to_world(to_rel(max));
                                pick_done = Some([
                                    w1[0].min(w2[0]),
                                    w1[1].min(w2[1]),
                                    w1[0].max(w2[0]),
                                    w1[1].max(w2[1]),
                                ]);
                            }
                        }
                        pick_start_local = None;
                    }
                }
            }

            // 平移：中键拖动，或空格+左键拖动，或手型工具+左键拖动
            let space_down = ui.input(|i| i.key_down(egui::Key::Space));
            if response.hovered() {
                let icon = if picking_window {
                    egui::CursorIcon::Crosshair
                } else if doc.hand_tool || space_down {
                    if response.dragged_by(egui::PointerButton::Primary)
                        || response.dragged_by(egui::PointerButton::Middle)
                    {
                        egui::CursorIcon::Grabbing
                    } else {
                        egui::CursorIcon::Grab
                    }
                } else if doc.measure_kind != 0 {
                    egui::CursorIcon::Crosshair
                } else {
                    egui::CursorIcon::Default
                };
                ui.ctx().set_cursor_icon(icon);
            }
            let panning = !input_blocked
                && (response.dragged_by(egui::PointerButton::Middle)
                    || (space_down && response.dragged_by(egui::PointerButton::Primary))
                    || (doc.hand_tool && response.dragged_by(egui::PointerButton::Primary))
                    || (doc.measure_kind != 2
                        && response.dragged_by(egui::PointerButton::Secondary)));
            if panning {
                let d = response.drag_delta();
                doc.view.center[0] -= d.x as f64 / doc.view.scale;
                doc.view.center[1] += d.y as f64 / doc.view.scale;
                doc.last_interaction = std::time::Instant::now();
            }

            // 缩放：滚轮以光标为中心；双击适应全图
            // 正在拖动时忽略滚轮，避免与平移/框选同时触发
            if !input_blocked && response.hovered() && !response.dragged() {
                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                if scroll.abs() > 0.01 {
                    if let Some(pos) = response.hover_pos() {
                        let anchor = [
                            (pos.x - rect.center().x) as f64,
                            (pos.y - rect.center().y) as f64,
                        ];
                        let factor = (scroll as f64 * 0.003).exp().clamp(0.5, 2.0);
                        doc.view.zoom_at(factor, anchor);
                        doc.last_interaction = std::time::Instant::now();
                    }
                }
            }
            if !input_blocked && response.double_clicked() && doc.measure_kind == 0 {
                doc.pending_fit_bbox = None;
                doc.needs_fit = true;
                doc.last_interaction = std::time::Instant::now();
            }

            // 框选（左键拖拽矩形选中实体；Shift+拖拽=框选缩放；手型/空格平移与测量模式除外）
            if !input_blocked && doc.measure_kind == 0 && !doc.hand_tool {
                let shift_down = ui.input(|i| i.modifiers.shift);
                if !space_down && response.drag_started() && ui.input(|i| i.pointer.primary_down())
                {
                    doc.box_start = response.interact_pointer_pos();
                    doc.box_mode = if shift_down {
                        BoxMode::Zoom
                    } else {
                        BoxMode::Select
                    };
                }
                if let Some(start) = doc.box_start {
                    if let Some(cur) = response.interact_pointer_pos() {
                        let min = Pos2::new(start.x.min(cur.x), start.y.min(cur.y));
                        let max = Pos2::new(start.x.max(cur.x), start.y.max(cur.y));
                        let br = Rect::from_min_max(min, max);
                        // AutoCAD 框选配色：左→右窗口选=蓝，右→左交叉选=绿；缩放框沿用主题色。
                        let is_select = doc.box_mode == BoxMode::Select;
                        let window_mode = cur.x >= start.x;
                        let accent = if is_select {
                            if window_mode {
                                Color32::from_rgb(0, 113, 189)
                            } else {
                                Color32::from_rgb(0, 150, 0)
                            }
                        } else {
                            ui.visuals().selection.bg_fill
                        };
                        painter.rect_filled(br, 0.0, accent.gamma_multiply(0.18));
                        painter.rect_stroke(
                            br,
                            0.0,
                            Stroke::new(1.2, accent),
                            egui::StrokeKind::Middle,
                        );
                    }
                    if response.drag_stopped() {
                        if let Some(cur) = response.interact_pointer_pos() {
                            let min = Pos2::new(start.x.min(cur.x), start.y.min(cur.y));
                            let max = Pos2::new(start.x.max(cur.x), start.y.max(cur.y));
                            let w = max.x - min.x > 6.0 && max.y - min.y > 6.0;
                            if !w && doc.box_mode == BoxMode::Select {
                                // 几乎点击（<6px 拖动）：egui 不触发 clicked()，这里补做拾取，避免手抖丢选择。
                                let res = pick_at(doc, cur, rect.center());
                                apply_pick(doc, res);
                            } else if w {
                                let to_rel = |p: Pos2| {
                                    [
                                        (p.x - rect.center().x) as f64,
                                        (p.y - rect.center().y) as f64,
                                    ]
                                };
                                let w1 = doc.view.screen_to_world(to_rel(min));
                                let w2 = doc.view.screen_to_world(to_rel(max));
                                if doc.box_mode == BoxMode::Zoom {
                                    // Shift+拖拽：框选缩放。
                                    let ww = (w2[0] - w1[0]).abs().max(1e-9);
                                    let hh = (w2[1] - w1[1]).abs().max(1e-9);
                                    doc.view.center =
                                        [(w1[0] + w2[0]) / 2.0, (w1[1] + w2[1]) / 2.0];
                                    doc.view.scale = ((rect.width() as f64 / ww)
                                        .min(rect.height() as f64 / hh))
                                    .clamp(1e-3, 1e5);
                                    doc.last_interaction = std::time::Instant::now();
                                } else {
                                    // 左键拖拽：框选实体。左→右=窗口选（完全包含），右→左=交叉选（相交即选）。
                                    let window_mode = cur.x >= start.x;
                                    let mode = if window_mode {
                                        markup::MarqueeMode::Window
                                    } else {
                                        markup::MarqueeMode::Crossing
                                    };
                                    let rw = [
                                        w1[0].min(w2[0]),
                                        w1[1].min(w2[1]),
                                        w1[0].max(w2[0]),
                                        w1[1].max(w2[1]),
                                    ];
                                    let picked = match (doc.flat.as_ref(), doc.scene.as_ref()) {
                                        (Some(flat), Some(scene)) => {
                                            let layers_visible = &doc.layers_visible;
                                            let visible = |l: u16| {
                                                layers_visible
                                                    .get(l as usize)
                                                    .copied()
                                                    .unwrap_or(true)
                                            };
                                            let mut sel = markup::pick_marquee(
                                                flat, scene, rw, &visible, mode,
                                            );
                                            // 数量兜底：超大框选截断，避免一次选中几万对象拖垮界面。
                                            if sel.len() > 500 {
                                                sel.truncate(500);
                                            }
                                            Some(sel)
                                        }
                                        _ => None,
                                    };
                                    if let Some(sel) = picked {
                                        let n = sel.len();
                                        doc.selected = sel;
                                        doc.pick_menu = None;
                                        doc.status = if n == 0 {
                                            String::from("框选范围内没有对象")
                                        } else if n == 1 {
                                            String::from("已选中 1 个对象")
                                        } else {
                                            let kind =
                                                if window_mode { "窗口" } else { "交叉" };
                                            format!("已{kind}选中 {n} 个对象")
                                        };
                                    }
                                }
                            }
                        }
                        doc.box_start = None;
                    }
                }
            } else {
                doc.box_start = None;
            }

            // 光标世界坐标与测量吸附（容差 10 屏幕像素）
            let mut hover_world: Option<[f64; 2]> = None;
            let mut snap_pt: Option<[f64; 2]> = None;
            if let Some(pos) = response.hover_pos() {
                if rect.contains(pos) {
                    let rel = [
                        (pos.x - rect.center().x) as f64,
                        (pos.y - rect.center().y) as f64,
                    ];
                    let w = doc.view.screen_to_world(rel);
                    hover_world = Some(w);
                    if doc.measure_kind != 0 && doc.measure_kind != 6 {
                        if let Some(flat) = &doc.flat {
                            let tol = 10.0 / doc.view.scale;
                            snap_pt = markup::find_snap(flat, w, tol);
                        }
                    }
                }
            }
            new_cursor_world = Some(hover_world);

            // 普通模式点击拾取对象（用于快捷显隐/标亮所在图层）。
            if doc.measure_kind == 0
                && !doc.hand_tool
                && !input_blocked
                && response.clicked()
                && !response.double_clicked()
            {
                let pos = response
                    .interact_pointer_pos()
                    .or_else(|| response.hover_pos());
                if pos.map_or(false, |p| toolbar_block.contains(p)) {
                    // 点击选中对象悬浮工具条不穿透到画布
                } else if let Some(pos) = pos {
                    let res = pick_at(doc, pos, rect.center());
                    apply_pick(doc, res);
                }
            }

            // 测量/标注点击
            if !input_blocked && doc.measure_kind != 0 && response.clicked() {
                let double = response.double_clicked();
                if let Some(w) = snap_pt.or(hover_world) {
                    match doc.measure_kind {
                        1 => {
                            if doc.measure_pts.len() >= 2 {
                                doc.measure_pts.clear();
                            }
                            doc.measure_pts.push(w);
                            if doc.measure_pts.len() == 2 {
                                commit_measurement(doc, 1);
                            }
                        }
                        2 => {
                            if double {
                                if doc.measure_pts.len() >= 3 {
                                    commit_measurement(doc, 2);
                                }
                            } else {
                                if doc.measure_pts.len() >= 64 {
                                    doc.measure_pts.clear();
                                }
                                doc.measure_pts.push(w);
                            }
                        }
                        3 => {
                            if doc.measure_pts.len() >= 3 {
                                doc.measure_pts.clear();
                            }
                            doc.measure_pts.push(w);
                            if doc.measure_pts.len() == 3 {
                                commit_measurement(doc, 3);
                            }
                        }
                        4 => {
                            if doc.measure_pts.len() >= 3 {
                                doc.measure_pts.clear();
                            }
                            doc.measure_pts.push(w);
                            if doc.measure_pts.len() == 3 {
                                commit_measurement(doc, 4);
                            }
                        }
                        5 => {
                            if double {
                                if doc.measure_pts.len() >= 2 {
                                    commit_measurement(doc, 5);
                                }
                            } else {
                                if doc.measure_pts.len() >= 64 {
                                    doc.measure_pts.clear();
                                }
                                doc.measure_pts.push(w);
                            }
                        }
                        6 => {
                            doc.note_at = Some(w);
                            doc.note_input.clear();
                        }
                        _ => {}
                    }
                }
            }
            if !input_blocked
                && (doc.measure_kind == 2 || doc.measure_kind == 5)
                && response.secondary_clicked()
            {
                doc.measure_pts.pop();
            }

            if let (Some(scene), Some(flat)) = (doc.scene.as_ref(), doc.flat.as_ref()) {
                let view = doc.view;
                let dark = self.dark;
                let layers_visible = &doc.layers_visible;
                let layer_visible =
                    |l: u16| layers_visible.get(l as usize).copied().unwrap_or(true);
                let clip_painter = painter.with_clip_rect(rect);
                let center = rect.center();
                let cull = rect.expand(8.0);

                // 视口范围：只比视口多留 8 屏幕像素给线宽/字形边缘。
                let half_w = rect.width() as f64 / 2.0 / view.scale.max(1e-12);
                let half_h = rect.height() as f64 / 2.0 / view.scale.max(1e-12);
                let margin_world = 8.0 / view.scale.max(1e-12);
                let vis_minx = view.center[0] - half_w - margin_world;
                let vis_maxx = view.center[0] + half_w + margin_world;
                let vis_miny = view.center[1] - half_h - margin_world;
                let vis_maxy = view.center[1] + half_h + margin_world;
                let vis_bbox = [vis_minx, vis_miny, vis_maxx, vis_maxy];

                let recent_interaction =
                    doc.last_interaction.elapsed() < std::time::Duration::from_millis(120);
                let fast_render = recent_interaction;
                let max_fills = 120usize;
                let max_points = 800usize;

                // 图层样式取色：显式覆盖色 > 灰显模式灰色 > 实体色/图层原色。
                let layer_overrides = &doc.layers_color_override;
                let lt_overrides = &doc.layers_linetype_override;
                let lw_overrides = &doc.layers_lineweight_override;
                let gray_mode = doc.gray_mode;
                let rgb_of = |l: u16, c: Option<[u8; 3]>| -> [u8; 3] {
                    if let Some(oc) = layer_overrides.get(l as usize).copied().flatten() {
                        oc
                    } else if gray_mode {
                        [136, 140, 146]
                    } else {
                        c.unwrap_or_else(|| {
                            scene
                                .layers
                                .get(l as usize)
                                .map(|x| x.color)
                                .unwrap_or([255, 255, 255])
                        })
                    }
                };

                // 帧间缓存：同一视图/图层/主题时直接复用已构建形状。
                let cache_key = FrameCacheKey {
                    center: [view.center[0].to_bits(), view.center[1].to_bits()],
                    scale: view.scale.to_bits(),
                    rect: [
                        rect.min.x.to_bits(),
                        rect.min.y.to_bits(),
                        rect.width().to_bits(),
                        rect.height().to_bits(),
                    ],
                    dark,
                    ppp: ctx.pixels_per_point().to_bits(),
                    layers_hash: hash_layers(
                        &doc.layers_visible,
                        &doc.layers_color_override,
                        &doc.layers_linetype_override,
                        &doc.layers_lineweight_override,
                        doc.gray_mode,
                    ),
                };
                let cache_hit = doc
                    .frame_cache
                    .as_ref()
                    .map_or(false, |c| c.key == cache_key);
                if !cache_hit {
                    let mut points_truncated = false;
                    let mut shapes: Vec<egui::Shape> = Vec::new();
                    let scene_w = (scene.meta.extmax[0] - scene.meta.extmin[0])
                        .abs()
                        .max(1e-9);
                    let scene_h = (scene.meta.extmax[1] - scene.meta.extmin[1])
                        .abs()
                        .max(1e-9);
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
                    // 块定义级本地几何缓存：同一块只展开一份本地几何。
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
                                lazy.ensure_local(scene, &it.key);
                            }
                            items
                        }
                        None => Vec::new(),
                    };

                    // 实心填充（HATCH solid）：先画填充，再画线；只处理视口相交块
                    let fills_truncated = draw_fills(
                        &mut shapes,
                        center,
                        &view,
                        scene,
                        flat,
                        vis_bbox,
                        max_fills,
                        dark,
                        &layer_visible,
                        &rgb_of,
                    );
                    // 惰性块几何中的实心填充（本地几何 + 实例变换）
                    if !lazy_items.is_empty() {
                        if let Some(lazy) = &flat.lazy {
                            let cache = lazy.local_cache.borrow();
                            for item in &lazy_items {
                                let Some(entry) = cache.get(&item.key.cache_key()) else {
                                    continue;
                                };
                                let xf = flatten::xf_from_bits(&item.key.xf);
                                let quota = if entry.fills.len() <= 256 {
                                    entry.fills.len()
                                } else {
                                    lazy_item_quota(item.score, 80.0, 1, 16)
                                };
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
                                        || !layer_visible(fill.layer)
                                    {
                                        continue;
                                    }
                                    let world_loops: Vec<Vec<[f64; 2]>> = fill
                                        .loops
                                        .iter()
                                        .map(|lp| lp.iter().map(|p| xf.apply(*p)).collect())
                                        .collect();
                                    let world_fill = flatten::FlatFill {
                                        handle: fill.handle,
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
                                        dark,
                                        &rgb_of,
                                    ) {
                                        item_drawn += 1;
                                    }
                                }
                            }
                        }
                    }

                    // 折线（固定世界瓦片候选缓存：同一缩放/图层下平移时复用已排序瓦片，
                    // 只查询新进入视口的瓦片，不再每帧全视口扫描 + 排序）。
                    let tile_world = (RENDER_TILE_PX / view.scale.max(1e-12)).max(1e-9);
                    let scale_bits = view.scale.to_bits();
                    if doc.tile_scale != scale_bits || doc.tile_layers != cache_key.layers_hash {
                        doc.poly_tile_cache.clear();
                        doc.text_tile_cache.clear();
                        doc.tile_scale = scale_bits;
                        doc.tile_layers = cache_key.layers_hash;
                    }
                    if doc.poly_tile_cache.len() > 4096 {
                        doc.poly_tile_cache.clear();
                    }
                    if doc.text_tile_cache.len() > 4096 {
                        doc.text_tile_cache.clear();
                    }
                    let tx0 = (vis_minx / tile_world).floor() as i64;
                    let tx1 = (vis_maxx / tile_world).floor() as i64;
                    let ty0 = (vis_miny / tile_world).floor() as i64;
                    let ty1 = (vis_maxy / tile_world).floor() as i64;
                    let mut tile_keys: Vec<(i64, i64)> = Vec::new();
                    let cols = tx1.saturating_sub(tx0).saturating_add(1);
                    let rows = ty1.saturating_sub(ty0).saturating_add(1);
                    if cols.saturating_mul(rows) <= 4096 {
                        for ty in ty0..=ty1 {
                            for tx in tx0..=tx1 {
                                tile_keys.push((tx, ty));
                            }
                        }
                    }
                    let mut poly_candidates: Vec<(f32, u32)> = Vec::new();
                    let mut poly_seen: HashSet<u32> = HashSet::new();
                    for key in &tile_keys {
                        if !doc.poly_tile_cache.contains_key(key) {
                            let mut bucket: Vec<(f32, u32)> = Vec::new();
                            let mut scanned = 0usize;
                            let tminx = key.0 as f64 * tile_world;
                            let tminy = key.1 as f64 * tile_world;
                            let q = [tminx, tminy, tminx + tile_world, tminy + tile_world];
                            flat.poly_bvh.for_each_in_where(
                                q,
                                |b| {
                                    ((b[2] - b[0]) * view.scale).max((b[3] - b[1]) * view.scale)
                                        >= min_poly_px
                                },
                                |idx| {
                                    if scanned >= 50_000 {
                                        return;
                                    }
                                    scanned += 1;
                                    let pl = &flat.polylines[idx];
                                    if !layer_visible(pl.layer) {
                                        return;
                                    }
                                    let score = ((pl.bbox[2] - pl.bbox[0]) * view.scale)
                                        .max((pl.bbox[3] - pl.bbox[1]) * view.scale);
                                    if score < min_poly_px {
                                        return;
                                    }
                                    let tcx = (pl.bbox[0] + pl.bbox[2]) * 0.5;
                                    let tcy = (pl.bbox[1] + pl.bbox[3]) * 0.5;
                                    let center_key = (
                                        (tcx / tile_world).floor() as i64,
                                        (tcy / tile_world).floor() as i64,
                                    );
                                    // 普通图元只归中心瓦片（保持每片配额稳定）；
                                    // 跨越多个瓦片的大图元（大于 384px）在覆盖到的每个瓦片都保留，
                                    // 避免中心在视口外时整条线消失。
                                    if center_key != *key && score <= RENDER_TILE_PX {
                                        return;
                                    }
                                    bucket.push((score as f32, idx as u32));
                                },
                            );
                            if bucket.len() > POLY_TILE_QUOTA {
                                bucket.select_nth_unstable_by(POLY_TILE_QUOTA, |a, b| {
                                    b.0.total_cmp(&a.0).then(a.1.cmp(&b.1))
                                });
                                bucket.truncate(POLY_TILE_QUOTA);
                            }
                            bucket.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
                            doc.poly_tile_cache.insert(*key, bucket);
                        }
                        if let Some(bucket) = doc.poly_tile_cache.get(key) {
                            for &(score, idx) in bucket {
                                if poly_seen.insert(idx) {
                                    poly_candidates.push((score, idx));
                                }
                            }
                        }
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
                            &layer_visible,
                            &|l, c| {
                                let rgb = rgb_of(l, c);
                                adapt_color(rgb, dark)
                            },
                            lt_overrides,
                            lw_overrides,
                        );
                    }

                    // 惰性块几何折线与点（本地几何 + 实例变换；按实例屏幕尺寸固定配额）
                    if !lazy_items.is_empty() {
                        if let Some(lazy) = &flat.lazy {
                            let cache = lazy.local_cache.borrow();
                            for item in &lazy_items {
                                let Some(entry) = cache.get(&item.key.cache_key()) else {
                                    continue;
                                };
                                let xf = flatten::xf_from_bits(&item.key.xf);
                                let quota = if entry.polylines.len() <= 512 {
                                    entry.polylines.len()
                                } else {
                                    lazy_item_quota(item.score, 20.0, 2, 64)
                                };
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
                                        &layer_visible,
                                        &|l, c| {
                                            let rgb = rgb_of(l, c);
                                            adapt_color(rgb, dark)
                                        },
                                        lt_overrides,
                                        lw_overrides,
                                    ) {
                                        item_drawn += 1;
                                    }
                                }
                            }
                        }

                        if let Some(lazy) = &flat.lazy {
                            let cache = lazy.local_cache.borrow();
                            for item in &lazy_items {
                                let Some(entry) = cache.get(&item.key.cache_key()) else {
                                    continue;
                                };
                                let xf = flatten::xf_from_bits(&item.key.xf);
                                let quota = if entry.points.len() <= 256 {
                                    entry.points.len()
                                } else {
                                    lazy_item_quota(item.score, 80.0, 1, 16)
                                };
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
                                        || !layer_visible(pt.layer)
                                    {
                                        continue;
                                    }
                                    let s = view.world_to_screen(world);
                                    let p = center + Vec2::new(s[0], s[1]);
                                    if rect.expand(8.0).contains(p) {
                                        item_drawn += 1;
                                        let color = adapt_color(rgb_of(pt.layer, pt.color), dark);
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

                    // 点（视口内 + 数量预算）
                    let mut drawn_points = 0usize;
                    flat.point_bvh.for_each_in_until(vis_bbox, |idx| {
                        if drawn_points >= max_points {
                            points_truncated = true;
                            return false;
                        }
                        let pt = &flat.points[idx];
                        if !layer_visible(pt.layer)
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
                            let color = adapt_color(rgb_of(pt.layer, pt.color), dark);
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

                    // 文字（固定世界瓦片候选缓存 + 最小可读字号 + 瓦片配额）
                    let min_text_px = if flat.texts.len() >= 200_000 {
                        12.0
                    } else {
                        5.0
                    };
                    let mut text_candidates: Vec<(f32, u32)> = Vec::new();
                    let mut text_seen: HashSet<u32> = HashSet::new();
                    for key in &tile_keys {
                        if !doc.text_tile_cache.contains_key(key) {
                            let mut bucket: Vec<(f32, u32)> = Vec::new();
                            let mut scanned = 0usize;
                            let tminx = key.0 as f64 * tile_world;
                            let tminy = key.1 as f64 * tile_world;
                            let q = [tminx, tminy, tminx + tile_world, tminy + tile_world];
                            flat.text_bvh.for_each_in_where(
                                q,
                                |b| (b[3] - b[1]) * view.scale >= min_text_px * 2.0,
                                |idx| {
                                    if scanned >= 50_000 {
                                        return;
                                    }
                                    scanned += 1;
                                    let ft = &flat.texts[idx];
                                    if !layer_visible(ft.layer) {
                                        return;
                                    }
                                    if (ft.bbox[3] - ft.bbox[1]) * view.scale < min_text_px * 2.0 {
                                        return;
                                    }
                                    let size_px = ft.text.height.abs() * view.scale;
                                    if !(size_px >= min_text_px) {
                                        return;
                                    }
                                    let center_key = (
                                        (ft.text.at[0] / tile_world).floor() as i64,
                                        (ft.text.at[1] / tile_world).floor() as i64,
                                    );
                                    if center_key != *key
                                        && (size_px as f32) <= RENDER_TILE_PX as f32
                                    {
                                        return;
                                    }
                                    bucket.push((size_px as f32, idx as u32));
                                },
                            );
                            if bucket.len() > TEXT_TILE_QUOTA {
                                bucket.select_nth_unstable_by(TEXT_TILE_QUOTA, |a, b| {
                                    b.0.total_cmp(&a.0).then(a.1.cmp(&b.1))
                                });
                                bucket.truncate(TEXT_TILE_QUOTA);
                            }
                            bucket.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
                            doc.text_tile_cache.insert(*key, bucket);
                        }
                        if let Some(bucket) = doc.text_tile_cache.get(key) {
                            for &(size, idx) in bucket {
                                if text_seen.insert(idx) {
                                    text_candidates.push((size, idx));
                                }
                            }
                        }
                    }
                    for (_, idx) in text_candidates {
                        let ft = &flat.texts[idx as usize];
                        let color = adapt_color(rgb_of(ft.layer, ft.color), dark);
                        if let Some(shape) =
                            text_shape(&clip_painter, center, &view, &ft.text, color, min_text_px)
                        {
                            shapes.push(shape);
                        }
                    }
                    // 标亮图层置顶：把有显示色覆盖的图层几何重画一遍，使它们显示在最前。
                    emit_highlight_overlay(
                        &mut shapes,
                        &clip_painter,
                        center,
                        &view,
                        rect,
                        scene,
                        flat,
                        vis_bbox,
                        dark,
                        &rgb_of,
                        lt_overrides,
                        lw_overrides,
                        &|l| layer_overrides.get(l as usize).copied().flatten().is_some(),
                        min_text_px,
                    );
                    doc.frame_cache = Some(FrameCache {
                        key: cache_key,
                        shapes: std::sync::Arc::new(cheapen_cached_shapes(&ctx, shapes)),
                        fills_truncated,
                        points_truncated,
                    });
                }
                if let Some(cache) = &doc.frame_cache {
                    // 缓存形状中 Path 已在构建时预离散为 Arc<Mesh>，此处 clone 只增引用计数。
                    for shape in cache.shapes.iter() {
                        clip_painter.add(shape.clone());
                    }
                }
                // 图纸空间：视口内按视图中心/高度投影显示模型空间内容（裁剪到视口框）。
                if doc.layout.is_some() && !flat.viewports.is_empty() {
                    if let Some(model_flat) = doc.model_flat.as_ref() {
                        draw_layout_viewports(
                            &clip_painter,
                            center,
                            &view,
                            rect,
                            scene,
                            model_flat,
                            &flat.viewports,
                            dark,
                            &layer_visible,
                            &rgb_of,
                        );
                    }
                }
                if !doc.selected.is_empty() {
                    // 多选：逐个绘制高亮（虚线 + 夹点，AutoCAD 风格）。
                    for sel in doc.selected.iter() {
                        markup::draw_selection(
                            &clip_painter,
                            center,
                            &view,
                            flat,
                            scene,
                            *sel,
                            None,
                        );
                    }
                }
                // 重叠选择菜单悬停预览：临时高亮鼠标指向的候选项（未选中的才画）。
                if let Some(hover_sel) = doc.pick_hover {
                    if !doc.selected.contains(&hover_sel) {
                        markup::draw_selection(
                            &clip_painter,
                            center,
                            &view,
                            flat,
                            scene,
                            hover_sel,
                            None,
                        );
                    }
                }
                markup::draw_annotations(
                    &clip_painter,
                    center,
                    &view,
                    rect,
                    &doc.annotations,
                    ui.visuals().error_fg_color,
                );
                if fast_render {
                    ctx.request_repaint_after(std::time::Duration::from_millis(120));
                }

                // 查找命中高亮：只通过文字 BVH 查询视口内块，视口外命中完全不参与计算
                let hl_limit = 200usize;
                if !doc.search_hit_set.is_empty() {
                    let current_idx = doc
                        .search_hits
                        .get(doc.search_current)
                        .map(|h| h.text_index);
                    let mut hl_drawn = 0usize;
                    let search_hit_set = &doc.search_hit_set;
                    flat.text_bvh.for_each_in_until(vis_bbox, |idx| {
                        if hl_drawn >= hl_limit {
                            return false;
                        }
                        if !search_hit_set.contains(&idx) {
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
                        let corners = vec![rot(x0, y0), rot(x1, y0), rot(x1, y1), rot(x0, y1)];
                        let col = if Some(idx) == current_idx {
                            Color32::from_rgba_unmultiplied(255, 120, 0, 80)
                        } else {
                            Color32::from_rgba_unmultiplied(255, 200, 0, 50)
                        };
                        clip_painter.add(egui::Shape::convex_polygon(corners, col, Stroke::NONE));
                        true
                    });
                }

                // 测量/标注预览：已定点、橡皮筋预览、吸附标记与实时读数
                if !doc.measure_pts.is_empty() || snap_pt.is_some() || doc.note_at.is_some() {
                    let accent = ui.visuals().selection.bg_fill;
                    let err_col = ui.visuals().error_fg_color;
                    let to_screen = |w: [f64; 2]| -> Pos2 {
                        let s = view.world_to_screen(w);
                        center + Vec2::new(s[0], s[1])
                    };
                    let pts: Vec<Pos2> = doc.measure_pts.iter().map(|w| to_screen(*w)).collect();
                    if let Some(np) = doc.note_at {
                        let p = to_screen(np);
                        clip_painter.circle_stroke(p, 6.0, Stroke::new(1.5, err_col));
                        clip_painter.line_segment(
                            [p - Vec2::new(9.0, 0.0), p + Vec2::new(9.0, 0.0)],
                            Stroke::new(1.0, err_col),
                        );
                        clip_painter.line_segment(
                            [p - Vec2::new(0.0, 9.0), p + Vec2::new(0.0, 9.0)],
                            Stroke::new(1.0, err_col),
                        );
                    }
                    if let Some(snap) = snap_pt {
                        let sp = to_screen(snap);
                        clip_painter.rect_stroke(
                            Rect::from_center_size(sp, egui::vec2(10.0, 10.0)),
                            1.0,
                            Stroke::new(1.5, accent),
                            egui::StrokeKind::Middle,
                        );
                    }
                    let target = snap_pt.or(hover_world);
                    let target_pos = target.map(&to_screen);
                    let dashed = |a: Pos2, b: Pos2, p: &egui::Painter| {
                        p.extend(egui::Shape::dashed_line(
                            &[a, b],
                            Stroke::new(1.0, accent),
                            4.0,
                            4.0,
                        ));
                    };
                    match doc.measure_kind {
                        1 => {
                            if let (Some(&first), Some(tp)) = (pts.first(), target_pos) {
                                dashed(first, tp, &clip_painter);
                            }
                            if pts.len() == 2 {
                                clip_painter
                                    .line_segment([pts[0], pts[1]], Stroke::new(1.5, err_col));
                                let d = kurisucad_measure::distance(
                                    doc.measure_pts[0],
                                    doc.measure_pts[1],
                                );
                                let (delta, ang) = kurisucad_measure::delta_and_angle(
                                    doc.measure_pts[0],
                                    doc.measure_pts[1],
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
                        }
                        2 => {
                            if pts.len() >= 2 {
                                clip_painter
                                    .add(egui::Shape::line(pts.clone(), Stroke::new(1.5, err_col)));
                            }
                            if pts.len() >= 3 {
                                clip_painter.line_segment(
                                    [pts[pts.len() - 1], pts[0]],
                                    Stroke::new(1.0, accent),
                                );
                            }
                            if let (Some(&last), Some(tp)) = (pts.last(), target_pos) {
                                dashed(last, tp, &clip_painter);
                            }
                            if doc.measure_pts.len() >= 3 {
                                let len =
                                    kurisucad_measure::polyline_length(&doc.measure_pts, true);
                                let area = kurisucad_measure::polygon_area(&doc.measure_pts);
                                let c = kurisucad_measure::polygon_centroid(&doc.measure_pts);
                                clip_painter.text(
                                    to_screen(c),
                                    egui::Align2::CENTER_CENTER,
                                    format!("周长 {len:.3}\n面积 {area:.3}"),
                                    FontId::proportional(13.0),
                                    err_col,
                                );
                            }
                        }
                        3 => {
                            if pts.len() == 1 {
                                if let Some(tp) = target_pos {
                                    dashed(pts[0], tp, &clip_painter);
                                }
                            } else if pts.len() >= 2 {
                                clip_painter
                                    .line_segment([pts[0], pts[1]], Stroke::new(1.5, err_col));
                                if let Some(tp) = target_pos {
                                    dashed(pts[1], tp, &clip_painter);
                                    let w3 = target.unwrap_or(doc.measure_pts[1]);
                                    let deg = kurisucad_measure::angle_deg(
                                        doc.measure_pts[0],
                                        doc.measure_pts[1],
                                        w3,
                                    );
                                    clip_painter.text(
                                        pts[1] + Vec2::new(12.0, -12.0),
                                        egui::Align2::LEFT_BOTTOM,
                                        format!("{deg:.2}°"),
                                        FontId::proportional(13.0),
                                        err_col,
                                    );
                                }
                            }
                        }
                        4 => {
                            if pts.len() == 1 {
                                if let Some(tp) = target_pos {
                                    dashed(pts[0], tp, &clip_painter);
                                }
                            } else if pts.len() >= 2 {
                                clip_painter
                                    .line_segment([pts[0], pts[1]], Stroke::new(1.5, err_col));
                                if let Some(tp) = target_pos {
                                    dashed(pts[1], tp, &clip_painter);
                                    let w3 = target.unwrap_or(doc.measure_pts[1]);
                                    if let Some((c, r)) = kurisucad_measure::circumcircle(
                                        doc.measure_pts[0],
                                        doc.measure_pts[1],
                                        w3,
                                    ) {
                                        let cpos = to_screen(c);
                                        let rpx = (r * view.scale) as f32;
                                        if rpx.is_finite() && rpx > 0.5 && rpx < 100_000.0 {
                                            let mut ring = Vec::with_capacity(65);
                                            for i in 0..=64 {
                                                let a = std::f64::consts::TAU * i as f64 / 64.0;
                                                ring.push(to_screen([
                                                    c[0] + r * a.cos(),
                                                    c[1] + r * a.sin(),
                                                ]));
                                            }
                                            clip_painter.add(egui::Shape::line(
                                                ring,
                                                Stroke::new(1.2, err_col),
                                            ));
                                        }
                                        clip_painter.text(
                                            cpos + Vec2::new(8.0, -8.0),
                                            egui::Align2::LEFT_BOTTOM,
                                            format!("R {r:.3}  Ø {:.3}", r * 2.0),
                                            FontId::proportional(13.0),
                                            err_col,
                                        );
                                    }
                                }
                            }
                        }
                        5 => {
                            if pts.len() >= 2 {
                                clip_painter
                                    .add(egui::Shape::line(pts.clone(), Stroke::new(1.5, err_col)));
                            }
                            if let (Some(&last), Some(tp)) = (pts.last(), target_pos) {
                                dashed(last, tp, &clip_painter);
                            }
                            if let Some(tp) = target_pos {
                                let mut total =
                                    kurisucad_measure::polyline_length(&doc.measure_pts, false);
                                if let Some(&last_w) = doc.measure_pts.last() {
                                    total += kurisucad_measure::distance(last_w, target.unwrap());
                                }
                                clip_painter.text(
                                    tp + Vec2::new(8.0, -8.0),
                                    egui::Align2::LEFT_BOTTOM,
                                    format!("总长 {total:.3}"),
                                    FontId::proportional(13.0),
                                    err_col,
                                );
                            }
                        }
                        _ => {}
                    }
                    for p in &pts {
                        clip_painter.circle_filled(*p, 3.0, accent);
                    }
                }
            } else {
                let msg = if let Some(err) = &doc.error {
                    err.as_str()
                } else if doc.loading {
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

            // 窗口框选提示与拖拽矩形（PDF 导出窗口）
            if picking_window {
                if let Some(start) = pick_start_local {
                    if let Some(cur) = response.interact_pointer_pos() {
                        let min = Pos2::new(start.x.min(cur.x), start.y.min(cur.y));
                        let max = Pos2::new(start.x.max(cur.x), start.y.max(cur.y));
                        let br = Rect::from_min_max(min, max);
                        let accent = Color32::from_rgb(255, 104, 0);
                        painter.rect_filled(
                            br,
                            0.0,
                            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 28),
                        );
                        painter.rect_stroke(
                            br,
                            0.0,
                            Stroke::new(1.8, accent),
                            egui::StrokeKind::Middle,
                        );
                    }
                }
                let hint = Rect::from_center_size(
                    Pos2::new(rect.center().x, rect.top() + 28.0),
                    egui::vec2(470.0, 28.0),
                );
                painter.rect_filled(hint, 4.0, Color32::from_rgba_unmultiplied(20, 20, 20, 190));
                painter.text(
                    hint.center(),
                    egui::Align2::CENTER_CENTER,
                    "在画布上拖动框选 PDF 导出窗口（松开确定，Esc / 右键取消）",
                    FontId::proportional(13.0),
                    Color32::WHITE,
                );
            }
        });
        self.canvas_rect = new_canvas_rect;
        self.view_pdf_pick_start = pick_start_local;
        if let Some(bbox) = pick_done {
            self.view_pdf_window = Some(bbox);
            self.view_pdf_scope = pdf_export::ViewPdfScope::Window;
            self.view_pdf_picking = false;
            self.view_pdf_pick_start = None;
            self.view_pdf_open = true;
            if let Some(doc) = self.active_mut() {
                doc.status = format!(
                    "已选择 PDF 导出窗口：{:.1} × {:.1} 单位",
                    (bbox[2] - bbox[0]).abs(),
                    (bbox[3] - bbox[1]).abs()
                );
            }
        }
        if pick_cancel_click {
            self.view_pdf_picking = false;
            self.view_pdf_pick_start = None;
            self.view_pdf_open = true;
            if let Some(doc) = self.active_mut() {
                doc.status = String::from("已取消 PDF 导出窗口框选");
            }
        }
        if let Some(w) = new_cursor_world {
            self.cursor_world = w;
        }
        if let Some(c) = canvas_cmd {
            self.run_cmd(c, &ctx);
        }

        // ===== 重叠对象选择菜单 =====
        if let Some(doc) = self.tabs.get(self.active_tab) {
            if let Some(pm) = doc.pick_menu.clone() {
                let tab_id = doc.id;
                let current_selected = doc.selected.first().copied();
                let mut chosen: Option<PickMenuItem> = None;
                let mut hovered: Option<PickMenuItem> = None;
                let menu_pos = pm.pos + egui::vec2(6.0, 6.0);
                let area = egui::Area::new(egui::Id::unique(("pick_overlap_menu", tab_id)))
                    .order(egui::Order::Foreground)
                    .fixed_pos(menu_pos)
                    .show(&ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.set_min_width(280.0);
                            ui.set_max_width(460.0);
                            ui.strong(format!(
                                "此处有 {} 个重叠对象，选择要选中的对象：",
                                pm.items.len()
                            ));
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .max_height(300.0)
                                .show(ui, |ui| {
                                    for item in &pm.items {
                                        let is_sel = current_selected == Some(item.sel);
                                        let resp = ui
                                            .selectable_label(is_sel, &item.label)
                                            .on_hover_text("点击选中此对象并高亮显示");
                                        if resp.clicked() {
                                            chosen = Some(item.clone());
                                            ui.close();
                                        }
                                        if resp.hovered() {
                                            hovered = Some(item.clone());
                                        }
                                    }
                                });
                            ui.separator();
                            if ui.small_button("取消选择").clicked() {
                                ui.close();
                            }
                        });
                    });
                let menu_rect = area.response.rect;
                let pointer_clicked_outside = !pm.just_opened
                    && ctx.input(|i| {
                        i.pointer.any_click()
                            && i.pointer
                                .interact_pos()
                                .map_or(true, |p| !menu_rect.contains(p))
                    });
                let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
                if let Some(doc) = self.tabs.get_mut(self.active_tab) {
                    if let Some(item) = chosen {
                        doc.selected = vec![item.sel];
                        doc.pick_menu = None;
                        doc.pick_hover = None;
                        doc.status = format!("已选中：{}", item.label);
                    } else if pointer_clicked_outside || esc {
                        doc.pick_menu = None;
                        doc.pick_hover = None;
                    } else if let Some(pm_mut) = doc.pick_menu.as_mut() {
                        pm_mut.just_opened = false;
                        doc.pick_hover = hovered.map(|h| h.sel);
                    }
                }
            }
        }

        // ===== 选中对象悬浮工具条 =====
        self.selection_toolbar_ui(&ctx);
        // ===== 当前视图/窗口 PDF 导出对话框 =====
        self.view_pdf_dialog_ui(&ctx);

        // ===== 文字标注输入窗口 =====
        if self.active().and_then(|d| d.note_at).is_some() {
            let active_note = self.active_tab;
            let mut confirm = false;
            let mut cancel = false;
            egui::Window::new("添加文字标注")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label("输入要放置到图纸上的标注文字：");
                    if let Some(doc) = self.tabs.get_mut(active_note) {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut doc.note_input)
                                .desired_width(280.0)
                                .hint_text("例如：此处待深化 / 复核标高"),
                        );
                        resp.request_focus();
                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            confirm = true;
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            cancel = true;
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui.button("添加").clicked() {
                            confirm = true;
                        }
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                    });
                });
            if confirm {
                if let Some(doc) = self.tabs.get_mut(active_note) {
                    let txt = doc.note_input.trim().to_string();
                    if !txt.is_empty() {
                        if let Some(at) = doc.note_at.take() {
                            doc.record_annotations_undo();
                            doc.annotations.push(markup::Annotation {
                                kind: markup::AnnotationKind::Text,
                                pts: vec![at],
                                text: txt.clone(),
                                label_at: at,
                            });
                            doc.measure_text = format!("标注：{txt}");
                            doc.status = match persist_annotations(doc) {
                                Ok(()) => format!("已添加文字标注：{txt}"),
                                Err(e) => format!("已添加文字标注（保存失败：{e}）"),
                            };
                        }
                        doc.note_input.clear();
                    } else {
                        doc.note_at = None;
                    }
                }
            } else if cancel {
                if let Some(doc) = self.tabs.get_mut(active_note) {
                    doc.note_at = None;
                    doc.note_input.clear();
                }
            }
        }

        // ===== 关于窗口 =====
        if self.about_open {
            let mut open = true;
            let mut close_btn = false;
            egui::Window::new("帮助与关于 KURISUcad")
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_width(560.0)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.set_max_width(560.0);
                    egui::ScrollArea::vertical()
                        .max_height(460.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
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
                                    ui.label(format!("AC1032 自 AutoCAD 2018 起沿用，覆盖 {AC1032_YEARS}"));
                                    ui.label("文字最大绘制 400 px（超大字号封顶，避免拖慢界面）");
                                }
                                Some(Err(e)) => {
                                    ui.colored_label(
                                        ui.visuals().error_fg_color,
                                        format!("引擎自检失败：{e}"),
                                    );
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
                                        ("Ctrl+O", "打开图纸（多选时各开一个标签页）"),
                                        ("Ctrl+W", "关闭当前标签页"),
                                        ("Ctrl+Tab / Ctrl+Shift+Tab", "下一个 / 上一个标签页"),
                                        ("Ctrl+N", "新建空白标签页"),
                                        ("F5", "重新加载当前图纸"),
                                        ("中键 / 空格+左键 / 右键拖动", "平移"),
                                        ("H 手型工具 + 左键拖动", "平移视图（手型开启时左键不再框选缩放）"),
                                        ("滚轮 / + - / Ctrl+=", "以光标为中心缩放"),
                                        ("左键拖出矩形（非手型）", "框选缩放；单击对象亮橙高亮并操作所在图层"),
                                        ("对象重叠时", "单击后弹出菜单选择要选中的对象"),
                                        ("选中对象悬浮工具条", "隐藏此层 / 仅显示 / 灰显并标亮 / 清除选择"),
                                        ("双击 / F / Home", "适应全图"),
                                        ("左侧面板底部「模型 / 布局」", "切换模型空间与图纸空间布局；宽度不够时用下拉菜单"),
                                        ("H", "手型平移工具（Esc 退出）"),
                                        ("M", "两点距离测量（端点/中点/最近点吸附）"),
                                        ("L", "连续长度（折线；双击完成）"),
                                        ("A", "面积/周长测量（双击完成，右键退一点）"),
                                        ("G", "三点角度测量（中间点为顶点）"),
                                        ("R", "三点定圆测半径/直径/周长/面积"),
                                        ("T", "文字标注"),
                                        ("Ctrl+F / F3 / Shift+F3", "查找文字 / 下一个 / 上一个命中"),
                                        ("Esc", "关闭帮助 / 退出工具或清除选择"),
                                        ("F11", "切换全屏"),
                                        ("右键菜单", "画布：选中图层显隐/标亮、测量、视图/导出；标签：关闭/重载/复制路径"),
                                        ("导出当前视图/窗口 PDF", "工具栏打印机图标或「导出」菜单：可选当前视图/画布框选窗口、A0–A4 图幅、标准比例尺并自动检测适配"),
                                        ("F1", "打开/关闭本窗口"),
                                    ] {
                                        ui.label(k);
                                        ui.label(d);
                                        ui.end_row();
                                    }
                                });
                            ui.separator();
                            ui.strong("图层显示样式");
                            ui.label("拖动图层面板右边缘可调整宽度，布局栏宽度与面板同步；布局放不下时用下拉菜单。");
                            ui.label("图层面板勾选显隐；单击对象后以亮橙色描边高亮，并在对象旁弹出悬浮工具条：隐藏此层 / 仅显示 / 灰显并标亮 / 清除选择。");
                            ui.label("「灰显」为标准式样：未标亮图层显示为灰色，点击色块或“灰显并标亮”");
                            ui.label("可指定感兴趣图层的标亮颜色。");
                            ui.separator();
                            ui.strong("天正 / 浩辰");
                            ui.label("普通 DWG/DXF 直接打开；含天正对象时：有代理图形按只读预览显示，");
                            ui.label("否则请在天正「图形导出」选 T3 格式后再看（见 docs\\tianzheng-haochen.md）。");
                            ui.separator();
                            ui.strong("运行信息");
                            ui.label(format!("数据目录：{}", self.rt.data_dir.display()));
                            ui.label("日志：data\\logs\\kurisucad-YYYYMMDD.log");
                            ui.separator();
                            ui.label("许可：go-cad Apache-2.0；Rust 依赖 MIT/Apache-2.0");
                            ui.label("图标：Tabler / Lucide / Phosphor");
                            ui.label("渲染后端：OpenGL (glow)，静态 CRT，不依赖 WebView2 / VC 运行库");
                        });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("关闭").clicked() {
                            close_btn = true;
                        }
                        ui.label(egui::RichText::new("按 Esc 也可关闭").small().weak());
                    });
                });
            if !open || close_btn || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.about_open = false;
            }
        }
        if let Some(start) = bench_start {
            if let Some(mut b) = self.bench.take() {
                b.end_frame(self, &ctx, start);
                self.bench = Some(b);
            }
        }
    }
}

/// 路径比较键：绝对化并统一大小写，Windows 下同一文件只开一个标签。
fn path_key(p: &Path) -> String {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    abs.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// 把视图对准某条文字：必要时放大到文字可读（高度约 16px）。
fn focus_on_text(view: &mut View, t: &kurisucad_core::Text) {
    view.center = t.at;
    if t.height > 0.0 {
        let min_scale = (16.0 / t.height).min(1e6);
        if view.scale < min_scale {
            view.scale = min_scale;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn annotation_undo_redo_restores_snapshots() {
        let mut doc = super::TabState::new(1);
        let a = super::markup::make_measurement(1, &[[0.0, 0.0], [3.0, 4.0]]).unwrap();
        doc.record_annotations_undo();
        doc.annotations.push(a.clone());
        doc.record_annotations_undo();
        doc.annotations.clear();
        assert!(doc.annotations.is_empty());
        assert!(doc.undo_annotations());
        assert_eq!(doc.annotations.len(), 1);
        assert_eq!(doc.annotations[0].text, a.text);
        assert!(doc.undo_annotations());
        assert!(doc.annotations.is_empty());
        assert!(!doc.undo_annotations());
        assert!(doc.redo_annotations());
        assert_eq!(doc.annotations.len(), 1);
        assert!(doc.redo_annotations());
        assert!(doc.annotations.is_empty());
        assert!(!doc.redo_annotations());
        // 新编辑会清空重做栈。
        doc.record_annotations_undo();
        doc.annotations.push(a);
        assert!(doc.redo_stack.is_empty());
    }

    use super::*;

    #[test]
    fn path_key_normalizes_case_and_separators() {
        let a = path_key(Path::new("C:/Users/Example/Plan.DWG"));
        let b = path_key(Path::new(r"c:\users\example\plan.dwg"));
        assert_eq!(a, b);
        assert!(!a.contains('/'));
    }

    #[test]
    fn focus_on_text_zooms_only_when_needed() {
        let mut view = View {
            center: [0.0, 0.0],
            scale: 2.0,
        };
        let t = Text {
            handle: 0,
            layer: 0,
            text: String::new(),
            at: [10.0, 20.0],
            height: 1.0,
            rotation: 0.0,
            halign: 0,
            valign: 0,
            style: String::new(),
        };
        focus_on_text(&mut view, &t);
        assert_eq!(view.center, [10.0, 20.0]);
        assert!((view.scale - 16.0).abs() < 1e-9);
        // 已足够大时不缩小
        view.scale = 50.0;
        focus_on_text(&mut view, &t);
        assert_eq!(view.scale, 50.0);
    }

    #[test]
    fn cheapen_cached_shapes_turns_paths_into_arc_meshes() {
        let ctx = egui::Context::default();
        let mut cached = Vec::new();
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            let shapes = vec![
                egui::Shape::line(
                    vec![egui::pos2(0.0, 0.0), egui::pos2(10.0, 0.0)],
                    egui::Stroke::new(1.0, egui::Color32::BLACK),
                ),
                egui::Shape::line_segment(
                    [egui::pos2(0.0, 0.0), egui::pos2(5.0, 5.0)],
                    egui::Stroke::new(1.0, egui::Color32::BLACK),
                ),
            ];
            cached = cheapen_cached_shapes(ui.ctx(), shapes);
        });
        full.textures_delta.clear();
        assert_eq!(cached.len(), 2);
        assert!(matches!(&cached[0], egui::Shape::Mesh(m) if !m.is_empty()));
        assert!(matches!(&cached[1], egui::Shape::LineSegment { .. }));
        // 命中缓存再 clone 只增 Arc 引用计数。
        let egui::Shape::Mesh(arc) = &cached[0] else {
            panic!()
        };
        let before = std::sync::Arc::strong_count(arc);
        let _cloned = cached[0].clone();
        assert_eq!(std::sync::Arc::strong_count(arc), before + 1);
    }
}

/// 缓存形状里的 Path（折线 PathShape 持有 Vec<Pos2>，逐帧 clone 会深拷贝整条点列）
/// 在缓存构建时预离散成 Arc<Mesh>（hit 时 clone 只增引用计数，且省掉逐帧重复离散）；
/// 文字保持 Shape::Text（galley 本身是 Arc，字体图集增长会重排，不能预烘焙 UV）。
fn cheapen_cached_shapes(ctx: &egui::Context, shapes: Vec<egui::Shape>) -> Vec<egui::Shape> {
    let ppp = ctx.pixels_per_point();
    let opts = ctx.tessellation_options(|o| *o);
    let font_res = ctx.fonts(|f| f.font_image_resolution());
    let mut tess = egui::epaint::tessellator::Tessellator::new(ppp, opts, font_res, Vec::new());
    let mut out = Vec::with_capacity(shapes.len());
    for shape in shapes {
        if matches!(&shape, egui::Shape::Path(_)) {
            let mut mesh = egui::epaint::Mesh::default();
            tess.tessellate_shape(shape, &mut mesh);
            if !mesh.is_empty() {
                out.push(egui::Shape::Mesh(std::sync::Arc::new(mesh)));
            }
        } else {
            out.push(shape);
        }
    }
    out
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
        shapes.push(egui::Shape::line(
            screen.to_vec(),
            Stroke::new(width, color),
        ));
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
    let inside =
        |p: [f64; 2], b: &[f64; 4]| p[0] >= b[0] && p[0] <= b[2] && p[1] >= b[1] && p[1] <= b[3];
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

/// AC1032 兼容年份范围的唯一代码文案来源；改这里时同步 README.md 与 packaging/使用说明.txt。
const AC1032_YEARS: &str = "2018–2027+";

/// DWG 文件头版本 → 对应 AutoCAD 年份说明。
/// AutoCAD 2018 引入 AC1032 后未再换格式，2019–2027+ 的存盘同为 AC1032。
fn dwg_version_label(v: &str) -> String {
    match v {
        "AC1004" => "R9".into(),
        "AC1006" => "R10".into(),
        "AC1009" => "R11/R12".into(),
        "AC1012" => "R13".into(),
        "AC1014" => "R14".into(),
        "AC1015" => "2000".into(),
        "AC1018" => "2004".into(),
        "AC1021" => "2007".into(),
        "AC1024" => "2010".into(),
        "AC1027" => "2013".into(),
        "AC1032" => format!("2018 起（{AC1032_YEARS} 同格式）"),
        _ => String::new(),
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
) -> bool {
    let _ = scene;
    let mut truncated = false;
    let mut candidates: Vec<u32> = Vec::new();
    flat.fill_bvh.for_each_in_until(vis_bbox, |idx| {
        if candidates.len() >= max_fills * 4 {
            truncated = true;
            return false;
        }
        let fill = &flat.fills[idx];
        if visible(fill.layer) {
            candidates.push(idx as u32);
        }
        true
    });
    if candidates.len() > max_fills {
        truncated = true;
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
    truncated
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
fn xf_bbox(bbox: &[f64; 4], xf: &kurisucad_render::Xform) -> [f64; 4] {
    let pts = [
        [bbox[0], bbox[1]],
        [bbox[2], bbox[1]],
        [bbox[2], bbox[3]],
        [bbox[0], bbox[3]],
    ];
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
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
    xf: &kurisucad_render::Xform,
    visible: &dyn Fn(u16) -> bool,
    color_of: &dyn Fn(u16, Option<[u8; 3]>) -> Color32,
    lt_overrides: &[Option<String>],
    lw_overrides: &[Option<f32>],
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
        .or_else(|| {
            lt_overrides
                .get(pl.layer as usize)
                .and_then(|o| o.as_deref())
        })
        .unwrap_or_else(|| layer.map(|l| l.linetype.as_str()).unwrap_or("CONTINUOUS"));
    let lw = pl
        .lineweight
        .filter(|v| *v > 0.0)
        .or_else(|| lw_overrides.get(pl.layer as usize).copied().flatten())
        .or_else(|| layer.map(|l| l.lineweight).filter(|v| *v > 0.0))
        .unwrap_or(-3.0);
    let w = kurisucad_render::lineweight_px(lw);
    let dash = kurisucad_render::linetype_pattern(lt_name)
        .map(|p| kurisucad_render::dash_px(&p, view.scale));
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
    lt_overrides: &[Option<String>],
    lw_overrides: &[Option<f32>],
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
        .or_else(|| {
            lt_overrides
                .get(pl.layer as usize)
                .and_then(|o| o.as_deref())
        })
        .unwrap_or_else(|| layer.map(|l| l.linetype.as_str()).unwrap_or("CONTINUOUS"));
    let lw = pl
        .lineweight
        .filter(|v| *v > 0.0)
        .or_else(|| lw_overrides.get(pl.layer as usize).copied().flatten())
        .or_else(|| layer.map(|l| l.lineweight).filter(|v| *v > 0.0))
        .unwrap_or(-3.0);
    let w = kurisucad_render::lineweight_px(lw);
    let dash = kurisucad_render::linetype_pattern(lt_name)
        .map(|p| kurisucad_render::dash_px(&p, view.scale));
    draw_polyline(shapes, screen, color, w, dash.as_deref());
    true
}

/// 把“标亮图层”（有显示色覆盖）的几何在普通图层之后重画一遍，使其显示在最前。
#[allow(clippy::too_many_arguments)]
fn emit_highlight_overlay(
    shapes: &mut Vec<egui::Shape>,
    painter: &egui::Painter,
    center: Pos2,
    view: &View,
    rect: Rect,
    scene: &Scene,
    flat: &flatten::FlatScene,
    vis_bbox: [f64; 4],
    dark: bool,
    rgb_of: &dyn Fn(u16, Option<[u8; 3]>) -> [u8; 3],
    lt_overrides: &[Option<String>],
    lw_overrides: &[Option<f32>],
    highlighted: &dyn Fn(u16) -> bool,
    min_text_px: f64,
) {
    let color_of = &|l: u16, c: Option<[u8; 3]>| adapt_color(rgb_of(l, c), dark);
    let cull = rect.expand(8.0);

    // 实心填充
    flat.fill_bvh.for_each_in(vis_bbox, |idx| {
        let fill = &flat.fills[idx];
        if highlighted(fill.layer) {
            draw_fill_one(shapes, center, view, fill, dark, rgb_of);
        }
    });

    // 折线
    let mut scratch: Vec<Pos2> = Vec::with_capacity(64);
    flat.poly_bvh.for_each_in(vis_bbox, |idx| {
        let pl = &flat.polylines[idx];
        if highlighted(pl.layer) {
            let _ = emit_flat_polyline(
                shapes,
                &mut scratch,
                center,
                view,
                cull,
                scene,
                pl,
                &|_| true,
                color_of,
                lt_overrides,
                lw_overrides,
            );
        }
    });

    // 点
    flat.point_bvh.for_each_in(vis_bbox, |idx| {
        let pt = &flat.points[idx];
        if highlighted(pt.layer) {
            let s = view.world_to_screen(pt.at);
            let p = center + Vec2::new(s[0], s[1]);
            if rect.expand(8.0).contains(p) {
                let color = color_of(pt.layer, pt.color);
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
    });

    // 文字
    flat.text_bvh.for_each_in(vis_bbox, |idx| {
        let ft = &flat.texts[idx];
        if highlighted(ft.layer) {
            let color = color_of(ft.layer, ft.color);
            if let Some(shape) = text_shape(painter, center, view, &ft.text, color, min_text_px) {
                shapes.push(shape);
            }
        }
    });

    // 惰性块几何
    if let Some(lazy) = &flat.lazy {
        let items = lazy.collect_visible(scene, vis_bbox, 1.0, 0.0, 512);
        for item in &items {
            lazy.ensure_local(scene, &item.key);
        }
        let cache = lazy.local_cache.borrow();
        for item in &items {
            let Some(entry) = cache.get(&item.key.cache_key()) else {
                continue;
            };
            let xf = flatten::xf_from_bits(&item.key.xf);
            for fill in &entry.fills {
                if !highlighted(fill.layer) {
                    continue;
                }
                let wb = xf_bbox(&fill.bbox, &xf);
                if wb[2] < vis_bbox[0]
                    || wb[0] > vis_bbox[2]
                    || wb[3] < vis_bbox[1]
                    || wb[1] > vis_bbox[3]
                {
                    continue;
                }
                let world_loops: Vec<Vec<[f64; 2]>> = fill
                    .loops
                    .iter()
                    .map(|lp| lp.iter().map(|p| xf.apply(*p)).collect())
                    .collect();
                let world_fill = flatten::FlatFill {
                    handle: fill.handle,
                    layer: fill.layer,
                    color: fill.color,
                    bbox: wb,
                    loops: world_loops,
                };
                draw_fill_one(shapes, center, view, &world_fill, dark, rgb_of);
            }
            for pl in &entry.polylines {
                if !highlighted(pl.layer) {
                    continue;
                }
                let wb = xf_bbox(&pl.bbox, &xf);
                if wb[2] < vis_bbox[0]
                    || wb[0] > vis_bbox[2]
                    || wb[3] < vis_bbox[1]
                    || wb[1] > vis_bbox[3]
                {
                    continue;
                }
                let _ = emit_xformed_polyline(
                    shapes,
                    &mut scratch,
                    center,
                    view,
                    cull,
                    scene,
                    pl,
                    &xf,
                    &|_| true,
                    color_of,
                    lt_overrides,
                    lw_overrides,
                );
            }
            for pt in &entry.points {
                if !highlighted(pt.layer) {
                    continue;
                }
                let world = xf.apply(pt.at);
                let s = view.world_to_screen(world);
                let p = center + Vec2::new(s[0], s[1]);
                if rect.expand(8.0).contains(p) {
                    let color = color_of(pt.layer, pt.color);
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

/// 画布点击拾取：返回 (最优选择, 重叠选择菜单)。只读借用 doc，结果交给调用方写回。

/// 3D 网格标签页绘制与交互（轨道相机 + 线框）。
fn render_mesh_tab(
    doc: &mut TabState,
    response: &egui::Response,
    painter: &egui::Painter,
    rect: Rect,
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    vp: [f64; 2],
) {
    let Some(scene) = doc.mesh.as_ref() else {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "3D 网格未加载",
            FontId::proportional(15.0),
            ctx.global_style().visuals.weak_text_color(),
        );
        return;
    };

    // 取景
    if doc.mesh_needs_fit {
        view3d::fit_camera(&mut doc.mesh_camera, &scene.bounds, vp);
        doc.mesh_needs_fit = false;
        doc.last_interaction = std::time::Instant::now();
    }

    // 交互：左键拖拽旋转，中键/右键拖拽平移，滚轮缩放，双击适应
    if response.dragged() {
        let delta = response.drag_delta();
        if response.dragged_by(egui::PointerButton::Primary) {
            doc.mesh_camera.rotate(
                -(delta.x as f64) / (vp[0].max(1.0)),
                (delta.y as f64) / (vp[1].max(1.0)),
            );
            doc.last_interaction = std::time::Instant::now();
        } else if response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Secondary)
        {
            let r = doc.mesh_camera.right();
            let u = doc.mesh_camera.camera_up();
            let pan = doc.mesh_camera.distance * 0.002;
            doc.mesh_camera.pan(
                [
                    -r[0] * delta.x as f64 * pan,
                    -r[1] * delta.x as f64 * pan,
                    -r[2] * delta.x as f64 * pan,
                ],
                [
                    u[0] * delta.y as f64 * pan,
                    u[1] * delta.y as f64 * pan,
                    u[2] * delta.y as f64 * pan,
                ],
                1.0,
            );
            doc.last_interaction = std::time::Instant::now();
        }
    }
    if response.hovered() && !response.dragged() {
        // 滚轮缩放：平滑滚轮 + 每帧重绘直至衰减完成（egui smooth_scroll_delta 逐帧衰减）
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.0 {
            let factor = (1.0 - scroll as f64 * 0.005).clamp(0.8, 1.25);
            doc.mesh_camera.zoom(factor);
            doc.last_interaction = std::time::Instant::now();
            ui.ctx().request_repaint();
        }
    }
    if response.double_clicked() {
        view3d::fit_camera(&mut doc.mesh_camera, &scene.bounds, vp);
        doc.mesh_needs_fit = false;
        doc.last_interaction = std::time::Instant::now();
    }

    let stroke_color = if ctx.global_style().visuals.dark_mode {
        Color32::from_rgb(140, 200, 255)
    } else {
        Color32::from_rgb(30, 90, 160)
    };
    let point_color = if ctx.global_style().visuals.dark_mode {
        Color32::from_rgb(255, 210, 120)
    } else {
        Color32::from_rgb(180, 80, 20)
    };

    let origin = rect.left_top();
    let to_screen = |p: [f64; 3]| -> Option<Pos2> {
        doc.mesh_camera
            .world_to_screen(p, vp)
            .map(|s| Pos2::new(origin.x + s[0], origin.y + s[1]))
    };

    // 线段投影 + 视口 2D 裁剪（超界仍画可见段；相机后方才丢）
    let draw_wire_line = |painter: &egui::Painter,
                          world_mat: &[f64; 16],
                          prim: &kurisucad_mesh::scene::Primitive,
                          a: usize,
                          b: usize,
                          stroke_color: Color32,
                          vp_w: f32,
                          vp_h: f32,
                          ox: f32,
                          oy: f32| {
        let pa = view3d::transform_vec4(world_mat, prim.positions[a]);
        let pb = view3d::transform_vec4(world_mat, prim.positions[b]);
        let pa_s = doc
            .mesh_camera
            .world_to_screen_any(pa, [vp_w as f64, vp_h as f64])?;
        let pb_s = doc
            .mesh_camera
            .world_to_screen_any(pb, [vp_w as f64, vp_h as f64])?;
        let (ax, ay) = (pa_s[0] + ox, pa_s[1] + oy);
        let (bx, by) = (pb_s[0] + ox, pb_s[1] + oy);
        let (cx, cy, ex, ey) = view3d::clip_segment_2d(ax, ay, bx, by, vp_w, vp_h)?;
        painter.line_segment(
            [egui::Pos2::new(cx, cy), egui::Pos2::new(ex, ey)],
            egui::Stroke::new(1.0, stroke_color),
        );
        Some(())
    };

    let draw_wire = matches!(
        doc.mesh_mode,
        view3d::MeshViewMode::Wireframe | view3d::MeshViewMode::WireframeAndPoints
    );
    let draw_pts = matches!(
        doc.mesh_mode,
        view3d::MeshViewMode::Points | view3d::MeshViewMode::WireframeAndPoints
    );

    let mut line_count = 0usize;
    let max_lines = 200_000usize; // 防止超大模型卡死 UI

    // 找根节点：没有其他节点把它当 child 的
    let mut is_child = vec![false; scene.nodes.len()];
    for n in &scene.nodes {
        for &c in &n.children {
            if c < is_child.len() {
                is_child[c] = true;
            }
        }
    }
    let mut stack: Vec<(usize, [f64; 16])> = (0..scene.nodes.len())
        .filter(|i| !is_child[*i])
        .map(|i| (i, IDENTITY_MAT4))
        .collect();

    while let Some((ni, parent_mat)) = stack.pop() {
        let Some(node) = scene.nodes.get(ni) else {
            continue;
        };
        if !node.visible {
            continue;
        }
        let world_mat = multiply_mat4(&parent_mat, &node.transform);
        if let Some(mi) = node.mesh {
            if let Some(mesh) = scene.meshes.get(mi) {
                for prim in &mesh.primitives {
                    match prim.mode {
                        kurisucad_mesh::scene::PrimitiveMode::Triangles => {
                            if draw_wire {
                                let idxs: Vec<u32> = if prim.indices.is_empty() {
                                    (0..prim.positions.len() as u32).collect()
                                } else {
                                    prim.indices.clone()
                                };
                                let mut i = 0usize;
                                while i + 2 < idxs.len() && line_count < max_lines {
                                    let a = idxs[i] as usize;
                                    let b = idxs[i + 1] as usize;
                                    let c = idxs[i + 2] as usize;
                                    if a < prim.positions.len()
                                        && b < prim.positions.len()
                                        && c < prim.positions.len()
                                    {
                                        if draw_wire_line(
                                            painter,
                                            &world_mat,
                                            prim,
                                            a,
                                            b,
                                            stroke_color,
                                            vp[0] as f32,
                                            vp[1] as f32,
                                            origin.x,
                                            origin.y,
                                        )
                                        .is_some()
                                        {
                                            line_count += 1;
                                        }
                                        if draw_wire_line(
                                            painter,
                                            &world_mat,
                                            prim,
                                            b,
                                            c,
                                            stroke_color,
                                            vp[0] as f32,
                                            vp[1] as f32,
                                            origin.x,
                                            origin.y,
                                        )
                                        .is_some()
                                        {
                                            line_count += 1;
                                        }
                                        if draw_wire_line(
                                            painter,
                                            &world_mat,
                                            prim,
                                            c,
                                            a,
                                            stroke_color,
                                            vp[0] as f32,
                                            vp[1] as f32,
                                            origin.x,
                                            origin.y,
                                        )
                                        .is_some()
                                        {
                                            line_count += 1;
                                        }
                                    }
                                    i += 3;
                                }
                            }
                            if draw_pts {
                                for p in &prim.positions {
                                    let wp = view3d::transform_vec4(&world_mat, *p);
                                    if let Some(sp) = to_screen(wp) {
                                        painter.circle_filled(sp, 1.5, point_color);
                                    }
                                }
                            }
                        }
                        kurisucad_mesh::scene::PrimitiveMode::Lines => {
                            let idxs: Vec<u32> = if prim.indices.is_empty() {
                                (0..prim.positions.len() as u32).collect()
                            } else {
                                prim.indices.clone()
                            };
                            let mut i = 0usize;
                            while i + 1 < idxs.len() && line_count < max_lines {
                                let a = idxs[i] as usize;
                                let b = idxs[i + 1] as usize;
                                if a < prim.positions.len() && b < prim.positions.len() {
                                    if draw_wire_line(
                                        painter,
                                        &world_mat,
                                        prim,
                                        a,
                                        b,
                                        stroke_color,
                                        vp[0] as f32,
                                        vp[1] as f32,
                                        origin.x,
                                        origin.y,
                                    )
                                    .is_some()
                                    {
                                        line_count += 1;
                                    }
                                }
                                i += 2;
                            }
                        }
                        kurisucad_mesh::scene::PrimitiveMode::Points => {
                            for p in &prim.positions {
                                let wp = view3d::transform_vec4(&world_mat, *p);
                                if let Some(sp) = to_screen(wp) {
                                    painter.circle_filled(sp, 1.8, point_color);
                                }
                            }
                        }
                    }
                }
            }
        }
        for &c in &node.children {
            stack.push((c, world_mat));
        }
    }

    // 左下角提示
    let hint = format!(
        "3D {}  线段 {}  |  左键旋转  滚轮缩放  中键平移  双击适应",
        scene.meta.format, line_count
    );
    painter.text(
        rect.left_bottom() + Vec2::new(8.0, -8.0),
        egui::Align2::LEFT_BOTTOM,
        hint,
        FontId::proportional(12.0),
        ctx.global_style().visuals.weak_text_color(),
    );
}
fn pick_at(
    doc: &TabState,
    pos: Pos2,
    canvas_center: Pos2,
) -> Option<(Option<markup::Selection>, Option<PickMenu>)> {
    let flat = doc.flat.as_ref()?;
    let scene = doc.scene.as_ref()?;
    let w_rel = [
        (pos.x - canvas_center.x) as f64,
        (pos.y - canvas_center.y) as f64,
    ];
    let w = doc.view.screen_to_world(w_rel);
    let layers_visible = &doc.layers_visible;
    let visible = |l: u16| layers_visible.get(l as usize).copied().unwrap_or(true);
    let candidates =
        markup::pick_candidates(flat, scene, w, 8.0 / doc.view.scale.max(1e-12), &visible);
    let picked = candidates.first().map(|c| c.sel);
    let menu = if candidates.len() > 1 {
        let items: Vec<PickMenuItem> = candidates
            .into_iter()
            .take(24)
            .map(|c| PickMenuItem {
                sel: c.sel,
                label: markup::describe_selection(flat, scene, c.sel),
            })
            .collect();
        Some(PickMenu {
            pos,
            items,
            just_opened: true,
        })
    } else {
        None
    };
    Some((picked, menu))
}

/// 把拾取结果写回文档（选中集合 + 重叠菜单 + 状态栏）。
fn apply_pick(doc: &mut TabState, res: Option<(Option<markup::Selection>, Option<PickMenu>)>) {
    match res {
        Some((picked, menu)) => {
            doc.selected = picked.into_iter().collect();
            doc.pick_menu = menu;
            if let Some(pm) = &doc.pick_menu {
                doc.status = format!("此处有 {} 个重叠对象，请在弹出菜单选择", pm.items.len());
            } else if let Some(sel) = picked {
                let lname = doc
                    .scene
                    .as_ref()
                    .and_then(|s| s.layers.get(sel.layer as usize))
                    .map(|l| l.name.clone())
                    .unwrap_or_else(|| format!("图层 {}", sel.layer));
                doc.status = format!("已选中{}（图层 {}）", sel.kind_label(), lname);
            } else if doc.flat.is_some() {
                doc.status = String::from("未选中对象");
            }
        }
        None => {
            doc.selected.clear();
            doc.pick_menu = None;
            if doc.flat.is_some() {
                doc.status = String::from("未选中对象");
            }
        }
    }
}

/// 把标注落盘到图纸同目录的 `<stem>.kurisu.json`（没有图纸路径时仅留在内存）。
fn persist_annotations(doc: &TabState) -> Result<(), String> {
    let Some(path) = doc.file.as_ref() else {
        return Ok(());
    };
    markup::save_annotations(path, &doc.annotations)
}

fn commit_measurement(doc: &mut TabState, kind: u8) {
    match markup::make_measurement(kind, &doc.measure_pts) {
        Some(ann) => {
            doc.measure_text = ann.text.replace('\n', "  ");
            doc.record_annotations_undo();
            doc.annotations.push(ann);
            doc.status = match persist_annotations(doc) {
                Ok(()) => String::from("已添加标注"),
                Err(e) => format!("已添加标注（保存失败：{e}）"),
            };
        }
        None if kind == 4 && doc.measure_pts.len() >= 3 => {
            doc.measure_text = String::from("三点共线，无法确定圆");
            doc.status = String::from("半径测量失败：三点共线");
        }
        None => {}
    }
    doc.measure_pts.clear();
}

/// 图纸空间视口：把模型空间内容按视口视图中心/高度投影并裁剪到视口框内。
#[allow(clippy::too_many_arguments)]
fn draw_layout_viewports(
    painter: &egui::Painter,
    center: Pos2,
    view: &View,
    rect: Rect,
    scene: &Scene,
    model_flat: &flatten::FlatScene,
    viewports: &[flatten::FlatViewport],
    dark: bool,
    visible: &dyn Fn(u16) -> bool,
    rgb_of: &dyn Fn(u16, Option<[u8; 3]>) -> [u8; 3],
) {
    for vp in viewports {
        if !visible(vp.layer) {
            continue;
        }
        let s0 = view.world_to_screen([vp.bbox[0], vp.bbox[3]]);
        let s1 = view.world_to_screen([vp.bbox[2], vp.bbox[1]]);
        let p0 = Pos2::new(center.x + s0[0], center.y + s0[1]);
        let p1 = Pos2::new(center.x + s1[0], center.y + s1[1]);
        // 完整视口矩形（未裁剪）：内容投影的比例、中心和查询范围必须用它。
        // 若用裁剪后的 vrect，视口部分出界或大于画布时高度被截断，
        // model_scale 变小，视口内模型内容被压扁——滚动/缩放时比例漂移。
        let full = Rect::from_two_pos(p0, p1);
        let vrect = full.intersect(rect);
        if vrect.width() <= 2.0 || vrect.height() <= 2.0 {
            continue;
        }
        let frame_color = adapt_color(rgb_of(vp.layer, vp.color), dark);
        if vp.view_size > 0.0 {
            let model_scale = (full.height() as f64 / vp.view_size).max(1e-12);
            let mview = View {
                center: vp.view_ctr,
                scale: model_scale,
            };
            let mcenter = full.center();
            let half_w = full.width() as f64 / 2.0 / model_scale;
            let half_h = vp.view_size / 2.0;
            let mbbox = [
                vp.view_ctr[0] - half_w,
                vp.view_ctr[1] - half_h,
                vp.view_ctr[0] + half_w,
                vp.view_ctr[1] + half_h,
            ];
            let vp_painter = painter.with_clip_rect(vrect);
            let mut shapes: Vec<egui::Shape> = Vec::new();
            draw_fills(
                &mut shapes,
                mcenter,
                &mview,
                scene,
                model_flat,
                mbbox,
                60,
                dark,
                visible,
                rgb_of,
            );
            let mut scratch: Vec<Pos2> = Vec::with_capacity(64);
            let mut drawn_poly = 0usize;
            model_flat.poly_bvh.for_each_in_until(mbbox, |idx| {
                if drawn_poly >= 6000 {
                    return false;
                }
                let pl = &model_flat.polylines[idx];
                if !visible(pl.layer) {
                    return true;
                }
                if emit_flat_polyline(
                    &mut shapes,
                    &mut scratch,
                    mcenter,
                    &mview,
                    vrect.expand(4.0),
                    scene,
                    pl,
                    visible,
                    &|l, c| adapt_color(rgb_of(l, c), dark),
                    &[],
                    &[],
                ) {
                    drawn_poly += 1;
                }
                true
            });
            // 大图惰性模式：视口内按需展开块实例（本地缓存 + 实例变换）。
            if let Some(lazy) = &model_flat.lazy {
                let items = lazy.collect_visible(scene, mbbox, model_scale, 0.5, 512);
                for it in &items {
                    lazy.ensure_local(scene, &it.key);
                }
                let cache = lazy.local_cache.borrow();
                for item in &items {
                    let Some(entry) = cache.get(&item.key.cache_key()) else {
                        continue;
                    };
                    let xf = flatten::xf_from_bits(&item.key.xf);
                    for fill in &entry.fills {
                        if !visible(fill.layer) {
                            continue;
                        }
                        let wb = xf_bbox(&fill.bbox, &xf);
                        if wb[2] < mbbox[0]
                            || wb[0] > mbbox[2]
                            || wb[3] < mbbox[1]
                            || wb[1] > mbbox[3]
                        {
                            continue;
                        }
                        let world_loops: Vec<Vec<[f64; 2]>> = fill
                            .loops
                            .iter()
                            .map(|lp| lp.iter().map(|p| xf.apply(*p)).collect())
                            .collect();
                        let world_fill = flatten::FlatFill {
                            handle: fill.handle,
                            layer: fill.layer,
                            color: fill.color,
                            bbox: wb,
                            loops: world_loops,
                        };
                        draw_fill_one(&mut shapes, mcenter, &mview, &world_fill, dark, rgb_of);
                    }
                }
                for item in &items {
                    let Some(entry) = cache.get(&item.key.cache_key()) else {
                        continue;
                    };
                    let xf = flatten::xf_from_bits(&item.key.xf);
                    let quota = if entry.polylines.len() <= 512 {
                        entry.polylines.len()
                    } else {
                        lazy_item_quota(item.score, 24.0, 2, 64)
                    };
                    let mut drawn = 0usize;
                    for pl in entry.polylines.iter().take((quota * 8).max(32)) {
                        if drawn >= quota {
                            break;
                        }
                        if !visible(pl.layer) {
                            continue;
                        }
                        let wb = xf_bbox(&pl.bbox, &xf);
                        if wb[2] < mbbox[0]
                            || wb[0] > mbbox[2]
                            || wb[3] < mbbox[1]
                            || wb[1] > mbbox[3]
                        {
                            continue;
                        }
                        if emit_xformed_polyline(
                            &mut shapes,
                            &mut scratch,
                            mcenter,
                            &mview,
                            vrect.expand(4.0),
                            scene,
                            pl,
                            &xf,
                            visible,
                            &|l, c| adapt_color(rgb_of(l, c), dark),
                            &[],
                            &[],
                        ) {
                            drawn += 1;
                        }
                    }
                }
            }
            let mut drawn_text = 0usize;
            model_flat.text_bvh.for_each_in_until(mbbox, |idx| {
                if drawn_text >= 1200 {
                    return false;
                }
                let ft = &model_flat.texts[idx];
                if !visible(ft.layer) {
                    return true;
                }
                let color = adapt_color(rgb_of(ft.layer, ft.color), dark);
                if let Some(shape) = text_shape(&vp_painter, mcenter, &mview, &ft.text, color, 4.0)
                {
                    shapes.push(shape);
                    drawn_text += 1;
                }
                true
            });
            for shape in shapes {
                vp_painter.add(shape);
            }
        }
        painter.rect_stroke(
            vrect,
            0.0,
            Stroke::new(1.0, frame_color.gamma_multiply(0.75)),
            egui::StrokeKind::Middle,
        );
    }
}

/// 文字字体选择：SHX 工程字体（simplex/txt/mono/romans 等）用等宽字体替代，其余用比例字体。
fn text_font_id(size: f32, style: &str) -> FontId {
    let s = style.to_ascii_lowercase();
    let mono = s.contains("shx")
        || s.contains("txt")
        || s.contains("simplex")
        || s.contains("romans")
        || s.contains("mono");
    if mono {
        FontId::new(size, egui::FontFamily::Monospace)
    } else {
        FontId::proportional(size)
    }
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
    // 字体按内容/样式自动选择：SHX 工程字体（simplex/txt/mono/romans）用等宽替代；
    // 其余用比例字体；CJK 字形经字体族回退自动落到 cjk 字体，无需显式判断。
    let font = text_font_id(draw_px, &t.style);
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

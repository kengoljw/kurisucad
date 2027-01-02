//! 常用命令：键盘、工具栏菜单、画布右键菜单共用同一套命令与执行逻辑。

use crate::{icons, CadviewApp};
use eframe::egui;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Cmd {
    Open,
    NewTab,
    Reload,
    CloseTab,
    CloseOtherTabs,
    CloseAllTabs,
    NextTab,
    PrevTab,
    Quit,
    Fullscreen,
    Fit,
    ZoomIn,
    ZoomOut,
    ToggleLayers,
    ToggleInfo,
    ToggleTheme,
    HandTool,
    MeasureDistance,
    MeasureArea,
    MeasurePolyline,
    MeasureAngle,
    MeasureRadius,
    TextNote,
    ClearAnnotations,
    Undo,
    Redo,
    HideSelectedLayer,
    IsolateSelectedLayer,
    HighlightSelectedLayer,
    ClearSelection,
    ToggleGray,
    ClearLayerOverrides,
    CancelTool,
    FocusSearch,
    NextHit,
    PrevHit,
    CopyCursor,
    ExportViewPng,
    ExportViewPdf,
    ExportPng,
    ExportSvg,
    ExportPdf,
    ExportSheetsPdf,
    ExportAnnotationsCsv,
    About,
    /// SketchUp 线稿投影方式（Top/Front/Side/Isometric）。
    SkpProjection(kurisucad_skp::Projection),
}

/// 渲染菜单时只需读取的快照，避免菜单闭包里再借用整个应用状态。
#[derive(Clone, Copy)]
pub(crate) struct MenuState {
    pub has_scene: bool,
    pub has_file: bool,
    pub loading: bool,
    pub can_export: bool,
    pub exporting: bool,
    pub tab_count: usize,
    pub has_tabs: bool,
    pub measure_kind: u8,
    pub hand_tool: bool,
    pub show_layers: bool,
    pub show_info: bool,
    pub fullscreen: bool,
    pub dark: bool,
    pub has_hits: bool,
    pub has_cursor: bool,
    pub selected_layer: Option<u16>,
    pub gray_mode: bool,
    pub has_annotations: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub in_layout: bool,
    /// 当前标签页是否为 SketchUp .skp（决定是否显示投影切换菜单）。
    pub is_skp: bool,
    /// 当前 .skp 投影方式。
    pub skp_projection: Option<kurisucad_skp::Projection>,
    /// 加载中（投影切换需禁用）。
    pub skp_loading: bool,
}

fn mi(ui: &mut egui::Ui, icon: &str, text: &str, selected: bool, enabled: bool) -> bool {
    let clicked = icons::menu_item(ui, icon, text, selected, enabled).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

fn section(ui: &mut egui::Ui, label: &str) {
    ui.add_space(2.0);
    ui.label(egui::RichText::new(label).small().weak());
}

pub(crate) fn file_menu_ui(ui: &mut egui::Ui, st: &MenuState) -> Option<Cmd> {
    let mut cmd = None;
    if mi(ui, "open", "打开图纸…  Ctrl+O", false, true) {
        cmd = Some(Cmd::Open);
    }
    if mi(ui, "page_new", "新建空白标签页  Ctrl+N", false, true) {
        cmd = Some(Cmd::NewTab);
    }
    if mi(
        ui,
        "rotate",
        "重新加载  F5",
        false,
        st.has_file && !st.loading,
    ) {
        cmd = Some(Cmd::Reload);
    }
    ui.separator();
    if mi(ui, "close", "关闭当前标签页  Ctrl+W", false, st.has_tabs) {
        cmd = Some(Cmd::CloseTab);
    }
    if mi(ui, "clear", "关闭其它标签页", false, st.tab_count > 1) {
        cmd = Some(Cmd::CloseOtherTabs);
    }
    if mi(ui, "close", "关闭全部标签页", false, st.has_tabs) {
        cmd = Some(Cmd::CloseAllTabs);
    }
    ui.separator();
    if mi(ui, "close", "退出  Ctrl+Q", false, true) {
        cmd = Some(Cmd::Quit);
    }
    cmd
}

pub(crate) fn view_menu_ui(ui: &mut egui::Ui, st: &MenuState) -> Option<Cmd> {
    let mut cmd = None;
    if mi(ui, "fit_page", "适应窗口  F / Home", false, st.has_scene) {
        cmd = Some(Cmd::Fit);
    }
    if mi(ui, "zoom_in", "放大  Ctrl+=", false, st.has_scene) {
        cmd = Some(Cmd::ZoomIn);
    }
    if mi(ui, "zoom_out", "缩小  Ctrl+-", false, st.has_scene) {
        cmd = Some(Cmd::ZoomOut);
    }
    if mi(ui, "fit_page", "切换全屏  F11", st.fullscreen, true) {
        cmd = Some(Cmd::Fullscreen);
    }
    ui.separator();
    if mi(ui, "sidebar", "图层面板", st.show_layers, true) {
        cmd = Some(Cmd::ToggleLayers);
    }
    if mi(ui, "list", "图纸信息面板", st.show_info, true) {
        cmd = Some(Cmd::ToggleInfo);
    }
    if mi(
        ui,
        if st.dark { "theme_light" } else { "theme_dark" },
        "切换深浅主题",
        false,
        true,
    ) {
        cmd = Some(Cmd::ToggleTheme);
    }
    ui.separator();
    section(ui, "图层显示样式");
    if mi(ui, "eye", "灰显：未标亮图层按灰色显示", st.gray_mode, true) {
        cmd = Some(Cmd::ToggleGray);
    }
    if mi(ui, "clear", "还原全部图层显示状态", false, true) {
        cmd = Some(Cmd::ClearLayerOverrides);
    }
    // SketchUp 线稿投影切换（仅 .skp 标签页显示）。
    if st.is_skp {
        ui.separator();
        section(ui, "SketchUp 投影");
        let cur = st.skp_projection.unwrap_or_default();
        for p in [
            kurisucad_skp::Projection::Top,
            kurisucad_skp::Projection::Front,
            kurisucad_skp::Projection::Side,
            kurisucad_skp::Projection::Isometric,
        ] {
            let label = format!("{}投影", p.label());
            if mi(ui, "fit_page", &label, cur == p, !st.skp_loading) {
                cmd = Some(Cmd::SkpProjection(p));
            }
        }
    }
    cmd
}

pub(crate) fn tools_menu_ui(ui: &mut egui::Ui, st: &MenuState) -> Option<Cmd> {
    let mut cmd = None;
    if mi(ui, "mode_hand", "手型平移  H", st.hand_tool, st.has_scene) {
        cmd = Some(Cmd::HandTool);
    }
    if mi(
        ui,
        "measure_len",
        "测量两点距离  M",
        st.measure_kind == 1,
        st.has_scene,
    ) {
        cmd = Some(Cmd::MeasureDistance);
    }
    if mi(
        ui,
        "measure_area",
        "面积/周长测量  A",
        st.measure_kind == 2,
        st.has_scene,
    ) {
        cmd = Some(Cmd::MeasureArea);
    }
    if mi(
        ui,
        "polyline",
        "连续长度（折线）  L",
        st.measure_kind == 5,
        st.has_scene,
    ) {
        cmd = Some(Cmd::MeasurePolyline);
    }
    if mi(
        ui,
        "angle",
        "三点角度测量  G",
        st.measure_kind == 3,
        st.has_scene,
    ) {
        cmd = Some(Cmd::MeasureAngle);
    }
    if mi(
        ui,
        "radius",
        "三点半径/直径测量  R",
        st.measure_kind == 4,
        st.has_scene,
    ) {
        cmd = Some(Cmd::MeasureRadius);
    }
    if mi(
        ui,
        "text",
        "文字标注  T",
        st.measure_kind == 6,
        st.has_scene,
    ) {
        cmd = Some(Cmd::TextNote);
    }
    if mi(ui, "undo", "撤销标注编辑  Ctrl+Z", false, st.can_undo) {
        cmd = Some(Cmd::Undo);
    }
    if mi(ui, "redo", "重做标注编辑  Ctrl+Y", false, st.can_redo) {
        cmd = Some(Cmd::Redo);
    }
    if mi(ui, "undo", "撤销标注编辑  Ctrl+Z", false, st.can_undo) {
        cmd = Some(Cmd::Undo);
    }
    if mi(ui, "redo", "重做标注编辑  Ctrl+Y", false, st.can_redo) {
        cmd = Some(Cmd::Redo);
    }
    if mi(ui, "clear", "清除全部标注", false, st.has_annotations) {
        cmd = Some(Cmd::ClearAnnotations);
    }
    if mi(
        ui,
        "close",
        "取消当前工具  Esc",
        false,
        st.hand_tool || st.measure_kind != 0,
    ) {
        cmd = Some(Cmd::CancelTool);
    }
    ui.separator();
    if mi(ui, "search", "查找文字  Ctrl+F", false, st.has_scene) {
        cmd = Some(Cmd::FocusSearch);
    }
    if mi(ui, "prev", "上一个命中  Shift+F3", false, st.has_hits) {
        cmd = Some(Cmd::PrevHit);
    }
    if mi(ui, "next", "下一个命中  F3", false, st.has_hits) {
        cmd = Some(Cmd::NextHit);
    }
    ui.separator();
    if mi(ui, "copy", "复制光标坐标", false, st.has_cursor) {
        cmd = Some(Cmd::CopyCursor);
    }
    cmd
}

pub(crate) fn export_menu_ui(ui: &mut egui::Ui, st: &MenuState) -> Option<Cmd> {
    let mut cmd = None;
    if mi(
        ui,
        "export",
        "导出当前视图 PNG…",
        false,
        st.has_scene && !st.loading,
    ) {
        cmd = Some(Cmd::ExportViewPng);
    }
    if mi(
        ui,
        "printer",
        "导出当前视图/窗口 PDF（可选比例尺与图幅）…",
        false,
        st.has_scene && !st.loading && !st.exporting,
    ) {
        cmd = Some(Cmd::ExportViewPdf);
    }
    if mi(
        ui,
        "csv",
        "导出标注 CSV…",
        false,
        st.has_annotations,
    ) {
        cmd = Some(Cmd::ExportAnnotationsCsv);
    }
    ui.separator();
    if mi(
        ui,
        "photo",
        "导出 PNG（当前模型/布局）…",
        false,
        st.can_export,
    ) {
        cmd = Some(Cmd::ExportPng);
    }
    if mi(
        ui,
        "file",
        "导出 SVG（当前模型/布局）…",
        false,
        st.can_export,
    ) {
        cmd = Some(Cmd::ExportSvg);
    }
    if mi(
        ui,
        "pdf",
        if st.in_layout {
            "打印 / 导出当前布局 PDF…"
        } else {
            "打印 / 导出模型 PDF…"
        },
        false,
        st.can_export,
    ) {
        cmd = Some(Cmd::ExportPdf);
    }
    if mi(
        ui,
        "pages",
        if st.in_layout {
            "导出拆图 PDF（当前布局按图框多页）…"
        } else {
            "导出拆图 PDF（模型空间按图框多页）…"
        },
        false,
        st.can_export,
    ) {
        cmd = Some(Cmd::ExportSheetsPdf);
    }
    cmd
}

pub(crate) fn help_menu_ui(ui: &mut egui::Ui, _st: &MenuState) -> Option<Cmd> {
    let mut cmd = None;
    if mi(ui, "help", "快捷键与帮助  F1", false, true) {
        cmd = Some(Cmd::About);
    }
    cmd
}

/// 画布右键菜单：不依赖画布绘制闭包里的应用状态，命令通过返回值交回。
pub(crate) fn canvas_menu_ui(ui: &mut egui::Ui, st: &MenuState) -> Option<Cmd> {
    let mut cmd = None;
    ui.set_min_width(230.0);
    if st.selected_layer.is_some() {
        section(ui, "选中对象图层");
        if mi(ui, "sidebar", "隐藏选中对象图层", false, true) {
            cmd = Some(Cmd::HideSelectedLayer);
        }
        if mi(ui, "eye", "仅显示选中对象图层", false, true) {
            cmd = Some(Cmd::IsolateSelectedLayer);
        }
        if mi(ui, "highlight", "标亮此层（当前标亮色）", false, true) {
            cmd = Some(Cmd::HighlightSelectedLayer);
        }
        if mi(ui, "close", "取消选择", false, true) {
            cmd = Some(Cmd::ClearSelection);
        }
        ui.separator();
    }
    section(ui, "模式");
    if mi(ui, "mode_hand", "手型平移  H", st.hand_tool, st.has_scene) {
        cmd = Some(Cmd::HandTool);
    }
    if mi(
        ui,
        "measure_len",
        "两点距离测量  M",
        st.measure_kind == 1,
        st.has_scene,
    ) {
        cmd = Some(Cmd::MeasureDistance);
    }
    if mi(
        ui,
        "measure_area",
        "面积/周长测量  A",
        st.measure_kind == 2,
        st.has_scene,
    ) {
        cmd = Some(Cmd::MeasureArea);
    }
    if mi(
        ui,
        "polyline",
        "连续长度（折线）  L",
        st.measure_kind == 5,
        st.has_scene,
    ) {
        cmd = Some(Cmd::MeasurePolyline);
    }
    if mi(
        ui,
        "angle",
        "三点角度测量  G",
        st.measure_kind == 3,
        st.has_scene,
    ) {
        cmd = Some(Cmd::MeasureAngle);
    }
    if mi(
        ui,
        "radius",
        "三点半径/直径测量  R",
        st.measure_kind == 4,
        st.has_scene,
    ) {
        cmd = Some(Cmd::MeasureRadius);
    }
    if mi(
        ui,
        "text",
        "文字标注  T",
        st.measure_kind == 6,
        st.has_scene,
    ) {
        cmd = Some(Cmd::TextNote);
    }
    if mi(ui, "clear", "清除全部标注", false, st.has_annotations) {
        cmd = Some(Cmd::ClearAnnotations);
    }
    if mi(
        ui,
        "close",
        "取消当前工具  Esc",
        false,
        st.hand_tool || st.measure_kind != 0,
    ) {
        cmd = Some(Cmd::CancelTool);
    }
    ui.separator();
    section(ui, "视图");
    if mi(ui, "fit_page", "适应窗口  F / Home", false, st.has_scene) {
        cmd = Some(Cmd::Fit);
    }
    if mi(ui, "zoom_in", "放大  Ctrl+=", false, st.has_scene) {
        cmd = Some(Cmd::ZoomIn);
    }
    if mi(ui, "zoom_out", "缩小  Ctrl+-", false, st.has_scene) {
        cmd = Some(Cmd::ZoomOut);
    }
    if mi(ui, "fit_page", "切换全屏  F11", st.fullscreen, true) {
        cmd = Some(Cmd::Fullscreen);
    }
    if mi(ui, "sidebar", "图层面板", st.show_layers, true) {
        cmd = Some(Cmd::ToggleLayers);
    }
    if mi(ui, "list", "图纸信息面板", st.show_info, true) {
        cmd = Some(Cmd::ToggleInfo);
    }
    if mi(
        ui,
        if st.dark { "theme_light" } else { "theme_dark" },
        "切换深浅主题",
        false,
        true,
    ) {
        cmd = Some(Cmd::ToggleTheme);
    }
    ui.separator();
    section(ui, "查找与复制");
    if mi(ui, "search", "查找文字  Ctrl+F", false, st.has_scene) {
        cmd = Some(Cmd::FocusSearch);
    }
    if mi(ui, "next", "下一个命中  F3", false, st.has_hits) {
        cmd = Some(Cmd::NextHit);
    }
    if mi(ui, "prev", "上一个命中  Shift+F3", false, st.has_hits) {
        cmd = Some(Cmd::PrevHit);
    }
    if mi(ui, "copy", "复制光标坐标", false, st.has_cursor) {
        cmd = Some(Cmd::CopyCursor);
    }
    ui.separator();
    section(ui, "文件");
    if mi(ui, "open", "打开图纸…  Ctrl+O", false, true) {
        cmd = Some(Cmd::Open);
    }
    if mi(
        ui,
        "rotate",
        "重新加载  F5",
        false,
        st.has_file && !st.loading,
    ) {
        cmd = Some(Cmd::Reload);
    }
    if mi(ui, "close", "关闭当前标签页  Ctrl+W", false, st.has_tabs) {
        cmd = Some(Cmd::CloseTab);
    }
    ui.separator();
    section(ui, "导出");
    if mi(
        ui,
        "export",
        "导出当前视图 PNG…",
        false,
        st.has_scene && !st.loading,
    ) {
        cmd = Some(Cmd::ExportViewPng);
    }
    if mi(
        ui,
        "printer",
        "导出当前视图/窗口 PDF…",
        false,
        st.has_scene && !st.loading && !st.exporting,
    ) {
        cmd = Some(Cmd::ExportViewPdf);
    }
    if mi(ui, "photo", "导出 PNG 整图…", false, st.can_export) {
        cmd = Some(Cmd::ExportPng);
    }
    cmd
}

impl CadviewApp {
    pub(crate) fn menu_state(&self) -> MenuState {
        let tab = self.active();
        let has_scene = tab.map_or(false, |t| t.scene.is_some());
        let loading = tab.map_or(false, |t| t.loading);
        MenuState {
            has_scene,
            has_file: tab.and_then(|t| t.file.as_ref()).is_some(),
            loading,
            can_export: has_scene
                && !self.exporting
                && self.export_dialog_rx.is_none()
                && self.view_pdf_dialog_rx.is_none()
                && !loading,
            exporting: self.exporting,
            tab_count: self.tabs.len(),
            has_tabs: !self.tabs.is_empty(),
            measure_kind: tab.map_or(0, |t| t.measure_kind),
            hand_tool: tab.map_or(false, |t| t.hand_tool),
            show_layers: self.show_layers,
            show_info: self.show_info,
            fullscreen: self.fullscreen,
            dark: self.dark,
            has_hits: tab.map_or(false, |t| !t.search_hits.is_empty()),
            has_cursor: self.cursor_world.is_some(),
            selected_layer: tab.and_then(|t| t.selected.first().map(|s| s.layer)),
            gray_mode: tab.map_or(false, |t| t.gray_mode),
            has_annotations: tab.map_or(false, |t| !t.annotations.is_empty()),
            can_undo: tab.map_or(false, |t| !t.undo_stack.is_empty()),
            can_redo: tab.map_or(false, |t| !t.redo_stack.is_empty()),
            in_layout: tab.map_or(false, |t| t.layout.is_some()),
            is_skp: tab.map_or(false, |t| {
                t.file
                    .as_ref()
                    .map(|p| {
                        p.extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.eq_ignore_ascii_case("skp"))
                            .unwrap_or(false)
                    })
                    .unwrap_or(false)
            }),
            skp_projection: tab.and_then(|t| t.skp_projection),
            skp_loading: loading,
        }
    }

    fn set_measure_tool(&mut self, kind: u8) {
        if let Some(doc) = self.active_mut() {
            doc.measure_kind = if doc.measure_kind == kind { 0 } else { kind };
            doc.measure_pts.clear();
            doc.note_at = None;
            doc.note_input.clear();
            if doc.measure_kind != 0 {
                doc.hand_tool = false;
                doc.selected = Vec::new();
                doc.pick_menu = None;
                doc.box_start = None;
            }
        }
    }

    fn invalidate_view_cache(&mut self, idx: usize) {
        if let Some(doc) = self.tabs.get_mut(idx) {
            doc.frame_cache = None;
            doc.poly_tile_cache.clear();
            doc.text_tile_cache.clear();
            doc.tile_scale = 0;
            doc.tile_layers = 0;
        }
    }

    pub(crate) fn run_cmd(&mut self, cmd: Cmd, ctx: &egui::Context) {
        match cmd {
            Cmd::Open => self.start_open_dialog(ctx),
            Cmd::NewTab => {
                let idx = self.new_tab();
                self.switch_tab(idx, ctx);
                self.sync_title(ctx);
            }
            Cmd::Reload => self.reload_active(ctx),
            Cmd::CloseTab => {
                if !self.tabs.is_empty() {
                    self.close_tab(self.active_tab, ctx);
                }
            }
            Cmd::CloseOtherTabs => self.close_other_tabs(self.active_tab, ctx),
            Cmd::CloseAllTabs => self.close_all_tabs(ctx),
            Cmd::NextTab => self.next_tab(ctx),
            Cmd::PrevTab => self.prev_tab(ctx),
            Cmd::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Cmd::Fullscreen => {
                self.fullscreen = !self.fullscreen;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
            }
            Cmd::Fit => {
                if let Some(doc) = self.active_mut() {
                    doc.pending_fit_bbox = None;
                    doc.needs_fit = true;
                }
            }
            Cmd::ZoomIn => {
                if let Some(doc) = self.active_mut() {
                    doc.view.zoom_at(1.25, [0.0, 0.0]);
                    doc.last_interaction = std::time::Instant::now();
                }
            }
            Cmd::ZoomOut => {
                if let Some(doc) = self.active_mut() {
                    doc.view.zoom_at(0.8, [0.0, 0.0]);
                    doc.last_interaction = std::time::Instant::now();
                }
            }
            Cmd::ToggleLayers => {
                self.show_layers = !self.show_layers;
                self.save_cfg();
            }
            Cmd::ToggleInfo => {
                self.show_info = !self.show_info;
                self.save_cfg();
            }
            Cmd::ToggleTheme => self.toggle_theme(),
            Cmd::SkpProjection(p) => {
                if let Some(doc) = self.active_mut() {
                    doc.skp_projection = Some(p);
                    self.reload_active(ctx);
                }
            }
            Cmd::HandTool => {
                if let Some(doc) = self.active_mut() {
                    doc.hand_tool = !doc.hand_tool;
                    doc.box_start = None;
                    doc.pick_menu = None;
                    if doc.hand_tool {
                        doc.measure_kind = 0;
                        doc.measure_pts.clear();
                        doc.note_at = None;
                        doc.note_input.clear();
                        doc.status = String::from("手型平移：左键拖动平移视图");
                    }
                }
            }
            Cmd::MeasureDistance => self.set_measure_tool(1),
            Cmd::MeasureArea => self.set_measure_tool(2),
            Cmd::MeasurePolyline => self.set_measure_tool(5),
            Cmd::MeasureAngle => self.set_measure_tool(3),
            Cmd::MeasureRadius => self.set_measure_tool(4),
            Cmd::TextNote => self.set_measure_tool(6),
            Cmd::ClearAnnotations => {
                if let Some(doc) = self.active_mut() {
                    doc.record_annotations_undo();
                    doc.annotations.clear();
                    doc.measure_text.clear();
                    doc.measure_pts.clear();
                    doc.status = match crate::persist_annotations(doc) {
                        Ok(()) => String::from("已清除全部标注"),
                        Err(e) => format!("已清除全部标注（保存失败：{e}）"),
                    };
                }
            }
            Cmd::Undo => {
                if let Some(doc) = self.active_mut() {
                    if doc.undo_annotations() {
                        doc.measure_text.clear();
                        let n = doc.annotations.len();
                        doc.status = match crate::persist_annotations(doc) {
                            Ok(()) => format!("已撤销标注编辑（现有 {n} 条标注）"),
                            Err(e) => format!("已撤销标注编辑（保存失败：{e}）"),
                        };
                    }
                }
            }
            Cmd::Redo => {
                if let Some(doc) = self.active_mut() {
                    if doc.redo_annotations() {
                        doc.measure_text.clear();
                        let n = doc.annotations.len();
                        doc.status = match crate::persist_annotations(doc) {
                            Ok(()) => format!("已重做标注编辑（现有 {n} 条标注）"),
                            Err(e) => format!("已重做标注编辑（保存失败：{e}）"),
                        };
                    }
                }
            }
            Cmd::HideSelectedLayer => {
                let idx = self.active_tab;
                let layers: Vec<u16> = self
                    .tabs
                    .get(idx)
                    .map(|d| {
                        let mut v: Vec<u16> = d.selected.iter().map(|s| s.layer).collect();
                        v.sort_unstable();
                        v.dedup();
                        v
                    })
                    .unwrap_or_default();
                if !layers.is_empty() {
                    if let Some(doc) = self.tabs.get_mut(idx) {
                        for &li in &layers {
                            if let Some(v) = doc.layers_visible.get_mut(li as usize) {
                                *v = false;
                            }
                        }
                        let names: Vec<String> = layers
                            .iter()
                            .filter_map(|&li| {
                                doc.scene
                                    .as_ref()
                                    .and_then(|s| s.layers.get(li as usize))
                                    .map(|l| l.name.clone())
                            })
                            .collect();
                        doc.status = if names.len() == 1 {
                            format!("已隐藏图层「{}」", names[0])
                        } else {
                            format!("已隐藏 {} 个图层", names.len())
                        };
                        doc.selected = Vec::new();
                        doc.pick_menu = None;
                    }
                    self.invalidate_view_cache(idx);
                }
            }
            Cmd::IsolateSelectedLayer => {
                let idx = self.active_tab;
                let layers: Vec<u16> = self
                    .tabs
                    .get(idx)
                    .map(|d| {
                        let mut v: Vec<u16> = d.selected.iter().map(|s| s.layer).collect();
                        v.sort_unstable();
                        v.dedup();
                        v
                    })
                    .unwrap_or_default();
                if !layers.is_empty() {
                    if let Some(doc) = self.tabs.get_mut(idx) {
                        let n = doc.layers_visible.len();
                        for (j, slot) in doc.layers_visible.iter_mut().enumerate() {
                            *slot = layers.contains(&(j as u16));
                        }
                        // 保证选中图层可见（即使越界也补一个 true，避免全空）。
                        let any = doc.layers_visible.iter().any(|&v| v);
                        if !any && n > 0 {
                            doc.layers_visible[0] = true;
                        }
                        let names: Vec<String> = layers
                            .iter()
                            .filter_map(|&li| {
                                doc.scene
                                    .as_ref()
                                    .and_then(|s| s.layers.get(li as usize))
                                    .map(|l| l.name.clone())
                            })
                            .collect();
                        doc.status = if names.len() == 1 {
                            format!("仅显示图层「{}」", names[0])
                        } else {
                            format!("仅显示 {} 个图层", names.len())
                        };
                    }
                    self.invalidate_view_cache(idx);
                }
            }
            Cmd::HighlightSelectedLayer => {
                let idx = self.active_tab;
                let layers: Vec<u16> = self
                    .tabs
                    .get(idx)
                    .map(|d| {
                        let mut v: Vec<u16> = d.selected.iter().map(|s| s.layer).collect();
                        v.sort_unstable();
                        v.dedup();
                        v
                    })
                    .unwrap_or_default();
                if !layers.is_empty() {
                    if let Some(doc) = self.tabs.get_mut(idx) {
                        let n = doc.scene.as_ref().map_or(0, |s| s.layers.len());
                        if doc.layers_color_override.len() < n {
                            doc.layers_color_override.resize(n, None);
                        }
                        let hc = doc.highlight_color;
                        for &li in &layers {
                            if let Some(v) = doc.layers_color_override.get_mut(li as usize) {
                                *v = Some(hc);
                            }
                            if let Some(v) = doc.layers_visible.get_mut(li as usize) {
                                *v = true;
                            }
                        }
                        let names: Vec<String> = layers
                            .iter()
                            .filter_map(|&li| {
                                doc.scene
                                    .as_ref()
                                    .and_then(|s| s.layers.get(li as usize))
                                    .map(|l| l.name.clone())
                            })
                            .collect();
                        doc.status = if names.len() == 1 {
                            format!("已标亮图层「{}」（可用“灰显”模式灰度其它层）", names[0])
                        } else {
                            format!("已标亮 {} 个图层（可用“灰显”模式灰度其它层）", names.len())
                        };
                    }
                    self.invalidate_view_cache(idx);
                }
            }
            Cmd::ClearSelection => {
                if let Some(doc) = self.active_mut() {
                    doc.selected = Vec::new();
                    doc.pick_menu = None;
                }
            }
            Cmd::ToggleGray => {
                let idx = self.active_tab;
                if let Some(doc) = self.tabs.get_mut(idx) {
                    doc.gray_mode = !doc.gray_mode;
                    doc.status = if doc.gray_mode {
                        String::from("已启用灰显：未标亮的图层按灰色显示")
                    } else {
                        String::from("已关闭灰显，恢复图层原色")
                    };
                }
                self.invalidate_view_cache(idx);
            }
            Cmd::ClearLayerOverrides => {
                let idx = self.active_tab;
                if let Some(doc) = self.tabs.get_mut(idx) {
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
                self.invalidate_view_cache(idx);
            }
            Cmd::CancelTool => {
                let mut had_tool = false;
                if let Some(doc) = self.active_mut() {
                    had_tool = doc.hand_tool
                        || doc.measure_kind != 0
                        || !doc.measure_pts.is_empty()
                        || doc.note_at.is_some()
                        || !doc.selected.is_empty()
                        || doc.pick_menu.is_some();
                    doc.hand_tool = false;
                    doc.measure_kind = 0;
                    doc.measure_pts.clear();
                    doc.note_at = None;
                    doc.note_input.clear();
                    doc.selected = Vec::new();
                    doc.pick_menu = None;
                    doc.box_start = None;
                }
                // 没有工具在用时，Esc 退出全屏。
                if !had_tool && self.fullscreen {
                    self.fullscreen = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                }
            }
            Cmd::FocusSearch => self.focus_search = true,
            Cmd::NextHit => self.jump_search(1),
            Cmd::PrevHit => self.jump_search(-1),
            Cmd::CopyCursor => {
                if let Some(w) = self.cursor_world {
                    let text = format!("{:.3}, {:.3}", w[0], w[1]);
                    ctx.copy_text(text.clone());
                    if let Some(doc) = self.active_mut() {
                        doc.status = format!("已复制坐标：{text}");
                    }
                }
            }
            Cmd::ExportViewPng => self.start_view_png_export(ctx),
            Cmd::ExportViewPdf => self.open_view_pdf_dialog(),
            Cmd::ExportPng => self.start_export("png", false, ctx),
            Cmd::ExportSvg => self.start_export("svg", false, ctx),
            Cmd::ExportPdf => self.start_export("pdf", false, ctx),
            Cmd::ExportSheetsPdf => self.start_export("pdf", true, ctx),
            Cmd::ExportAnnotationsCsv => self.start_annotations_csv_export(ctx),
            Cmd::About => {
                self.about_open = !self.about_open;
                if self.about_open && self.engine_info.is_none() {
                    self.engine_info = Some(match kurisucad_engine::locate_sidecar() {
                        Some(exe) => kurisucad_engine::run_version(&exe).map_err(|e| e.to_string()),
                        None => Err("找不到侧车 kurisuengine.exe".to_string()),
                    });
                }
            }
        }
        ctx.request_repaint();
    }
}

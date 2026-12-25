//! 多标签页与窗口标题同步。

use crate::{flatten, icons, CadviewApp, APP_NAME};
use eframe::egui;

enum TabAction {
    Switch(usize),
    Close(usize),
    CloseOthers(usize),
    CloseAll,
    New,
    Reload(usize),
    CopyPath(usize),
}

impl CadviewApp {
    /// 窗口标题跟随当前标签页的文件名。
    pub(crate) fn sync_title(&mut self, ctx: &egui::Context) {
        // 首帧自绘边框按初始标题 "KURISUcad" 找窗口，窗口创建前不改标题。
        if !self.frame_ready {
            return;
        }
        let title = match self.active() {
            Some(t) if t.file.is_some() || t.loading => {
                format!("{} — {}", APP_NAME, t.title())
            }
            _ => APP_NAME.to_string(),
        };
        if self.window_title != title {
            self.window_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    pub(crate) fn switch_tab(&mut self, idx: usize, ctx: &egui::Context) {
        if idx >= self.tabs.len() {
            return;
        }
        if idx != self.active_tab {
            self.active_tab = idx;
            self.cursor_world = None;
        }
        self.sync_title(ctx);
    }

    pub(crate) fn next_tab(&mut self, ctx: &egui::Context) {
        let n = self.tabs.len();
        if n < 2 {
            return;
        }
        let next = (self.active_tab + 1) % n;
        self.switch_tab(next, ctx);
    }

    pub(crate) fn prev_tab(&mut self, ctx: &egui::Context) {
        let n = self.tabs.len();
        if n < 2 {
            return;
        }
        let prev = (self.active_tab + n - 1) % n;
        self.switch_tab(prev, ctx);
    }

    pub(crate) fn close_tab(&mut self, idx: usize, ctx: &egui::Context) {
        if idx >= self.tabs.len() {
            return;
        }
        let len_before = self.tabs.len();
        let closed = self.tabs.remove(idx);
        if let Some(p) = &closed.file {
            self.rt.log(&format!("关闭标签页 {}", p.display()));
        }
        self.active_tab = active_after_close(self.active_tab, idx, len_before);
        self.cursor_world = None;
        self.sync_title(ctx);
    }

    pub(crate) fn close_other_tabs(&mut self, keep: usize, ctx: &egui::Context) {
        if keep >= self.tabs.len() {
            return;
        }
        let keep_id = self.tabs[keep].id;
        self.tabs.retain(|t| t.id == keep_id);
        self.active_tab = 0;
        self.cursor_world = None;
        self.rt.log("关闭其它标签页");
        self.sync_title(ctx);
    }

    pub(crate) fn close_all_tabs(&mut self, ctx: &egui::Context) {
        self.tabs.clear();
        self.active_tab = 0;
        self.cursor_world = None;
        self.rt.log("关闭全部标签页");
        self.sync_title(ctx);
    }

    /// 切换当前标签页的模型空间 / 图纸空间布局。
    pub(crate) fn switch_layout(&mut self, layout: Option<usize>, ctx: &egui::Context) {
        let idx = self.active_tab;
        let Some(doc) = self.tabs.get(idx) else {
            return;
        };
        if doc.layout == layout {
            return;
        }
        if let Some(i) = layout {
            if self.tabs[idx]
                .scene
                .as_ref()
                .and_then(|s| s.layouts.get(i))
                .is_none()
            {
                return;
            }
        }
        let prev_layout = self.tabs[idx].layout;
        let cached_model = if layout.is_none() {
            self.tabs[idx].model_flat.take()
        } else {
            None
        };
        let Some(scene) = self.tabs[idx].scene.as_ref() else {
            return;
        };
        // 进入布局时保留模型空间展平结果供视口绘制；回到模型空间时复用它。
        let (flat, name) = match layout {
            Some(i) => (flatten::flatten_layout(scene, i), scene.layouts[i].name.clone()),
            None => (
                cached_model.unwrap_or_else(|| flatten::flatten(scene)),
                String::new(),
            ),
        };
        let bounds = flatten::flat_bounds(&flat);
        let polys = flat.polylines.len();
        let texts = flat.texts.len();
        let viewports = flat.viewports.len();
        let doc = &mut self.tabs[idx];
        if layout.is_some() && prev_layout.is_none() {
            doc.model_flat = doc.flat.take();
        }
        doc.layout = layout;
        doc.flat = Some(flat);
        doc.frame_cache = None;
        doc.poly_tile_cache.clear();
        doc.text_tile_cache.clear();
        doc.tile_scale = 0;
        doc.tile_layers = 0;
        doc.error = None;
        doc.hand_tool = false;
        doc.measure_kind = 0;
        doc.measure_pts.clear();
        doc.selected = None;
        doc.pick_menu = None;
        doc.annotations.clear();
        doc.measure_text.clear();
        doc.note_at = None;
        doc.note_input.clear();
        doc.box_start = None;
        doc.search_query.clear();
        doc.search_hits.clear();
        doc.search_hit_set.clear();
        doc.search_current = 0;
        doc.pending_fit_bbox = bounds;
        doc.needs_fit = true;
        doc.last_interaction = std::time::Instant::now();
        doc.status = match layout {
            Some(_) => format!(
                "已切换到布局「{name}」（{polys} 条折线，{texts} 条文字，{viewports} 个视口）"
            ),
            None => format!("已切换到模型空间（{polys} 条折线，{texts} 条文字）"),
        };
        ctx.request_repaint();
    }

    /// 布局栏：内嵌在左侧图层面板底部，宽度与图层面板一致；
    /// 放不下时显示省略的布局页签 + 下拉菜单，保证任何宽度都能切换。
    pub(crate) fn layout_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let idx = self.active_tab;
        let Some(doc) = self.tabs.get(idx) else {
            return;
        };
        let names: Vec<String> = doc
            .scene
            .as_ref()
            .map(|s| s.layouts.iter().map(|l| l.name.clone()).collect())
            .unwrap_or_default();
        if names.is_empty() {
            return;
        }
        let active_layout = doc.layout;
        let mut picked: Option<Option<usize>> = None;
        egui::Panel::bottom("layout_tabs_left")
            .exact_size(28.0)
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().faint_bg_color)
                    .inner_margin(egui::Margin::symmetric(6, 2)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let items: Vec<(Option<usize>, String)> = std::iter::once((
                        None,
                        String::from("模型"),
                    ))
                    .chain(
                        names
                            .iter()
                            .enumerate()
                            .map(|(i, name)| (Some(i), name.clone())),
                    )
                    .collect();
                    let full_w = ui.available_width();
                    if full_w >= 92.0 {
                        ui.label(egui::RichText::new("布局").small().weak());
                    }
                    let avail = ui.available_width();
                    let font = egui::TextStyle::Button.resolve(ui.style());
                    let text_w = |s: &str| {
                        ui.fonts_mut(|f| {
                            f.layout_no_wrap(
                                s.to_string(),
                                font.clone(),
                                ui.visuals().text_color(),
                            )
                            .size()
                            .x
                        })
                    };
                    let pad = ui.spacing().button_padding.x * 2.0 + 2.0;
                    let gap = ui.spacing().item_spacing.x;
                    let widths: Vec<f32> = items
                        .iter()
                        .map(|(_, name)| text_w(name) + pad + gap)
                        .collect();
                    let total: f32 = widths.iter().sum();
                    let need_dropdown = total > avail;
                    let dropdown_w = 22.0 + gap;
                    let limit = if need_dropdown {
                        (avail - dropdown_w).max(0.0)
                    } else {
                        avail
                    };
                    let mut used = 0.0f32;
                    let mut shown_any = false;
                    let mut hidden_any = false;
                    for (i, (dest, name)) in items.iter().enumerate() {
                        let w = widths[i];
                        if used + w <= limit {
                            let tip = if dest.is_none() {
                                "模型空间"
                            } else {
                                "图纸空间布局（视口内显示模型空间内容）"
                            };
                            if ui
                                .selectable_label(active_layout == *dest, name)
                                .on_hover_text(tip)
                                .clicked()
                            {
                                picked = Some(*dest);
                            }
                            used += w;
                            shown_any = true;
                        } else {
                            hidden_any = true;
                        }
                    }
                    if need_dropdown || hidden_any || !shown_any {
                        let current = active_layout
                            .and_then(|i| names.get(i))
                            .map(|s| s.as_str())
                            .unwrap_or("模型");
                        let tip = format!("选择布局（当前：{current}）");
                        if let Some(Some(dest)) =
                            icons::menu_button(ui, "pages", &tip, 20.0, |ui| {
                                let mut chosen = None;
                                ui.label(
                                    egui::RichText::new("模型空间 / 图纸空间布局")
                                        .small()
                                        .weak(),
                                );
                                ui.separator();
                                for (dest, name) in &items {
                                    let icon = if dest.is_none() {
                                        "file"
                                    } else {
                                        "pages"
                                    };
                                    if icons::menu_item(
                                        ui,
                                        icon,
                                        name,
                                        active_layout == *dest,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        chosen = Some(*dest);
                                        ui.close();
                                    }
                                }
                                chosen
                            })
                        {
                            picked = Some(dest);
                        }
                    }
                });
            });
        if let Some(dest) = picked {
            self.switch_layout(dest, ctx);
        }
    }

    fn apply_tab_action(&mut self, action: TabAction, ctx: &egui::Context) {
        match action {
            TabAction::Switch(i) => self.switch_tab(i, ctx),
            TabAction::Close(i) => self.close_tab(i, ctx),
            TabAction::CloseOthers(i) => self.close_other_tabs(i, ctx),
            TabAction::CloseAll => self.close_all_tabs(ctx),
            TabAction::New => self.start_open_dialog(ctx),
            TabAction::Reload(i) => {
                if i < self.tabs.len() {
                    self.active_tab = i;
                    self.reload_active(ctx);
                    self.sync_title(ctx);
                }
            }
            TabAction::CopyPath(i) => {
                if let Some(p) = self.tabs.get(i).and_then(|t| t.file.clone()) {
                    let text = p.display().to_string();
                    ctx.copy_text(text.clone());
                    self.tabs[i].status = format!("已复制路径：{text}");
                }
            }
        }
    }

    /// 标签栏：一个文件一个标签，支持点击切换、中键/按钮关闭、右键菜单和新建标签。
    pub(crate) fn tab_strip(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.tabs.is_empty() {
            return;
        }
        let mut action: Option<TabAction> = None;
        let active_idx = self.active_tab;
        let tab_count = self.tabs.len();
        egui::Panel::top("tabs")
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().faint_bg_color)
                    .inner_margin(egui::Margin::symmetric(6, 3)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    egui::ScrollArea::horizontal()
                        .id_salt("tab_scroll")
                        .auto_shrink([false, true])
                        .scroll_bar_visibility(
                            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        )
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for i in 0..tab_count {
                                    let Some(t) = self.tabs.get(i) else { continue };
                                    let active = i == active_idx;
                                    let loading = t.loading;
                                    let title = t.title();
                                    let path = t
                                        .file
                                        .as_ref()
                                        .map(|p| p.display().to_string())
                                        .unwrap_or_default();
                                    let label = if loading {
                                        format!("{title} …")
                                    } else {
                                        title.clone()
                                    };
                                    let fill = if active {
                                        ui.visuals()
                                            .selection
                                            .bg_fill
                                            .gamma_multiply(0.22)
                                    } else {
                                        ui.visuals().widgets.inactive.bg_fill
                                    };
                                    let resp = ui.add(
                                        egui::Button::new(
                                            egui::RichText::new(label).size(12.0),
                                        )
                                        .min_size(egui::vec2(0.0, 20.0))
                                        .fill(fill)
                                        .corner_radius(4.0),
                                    );
                                    let resp = if path.is_empty() {
                                        resp.on_hover_text("未命名标签页")
                                    } else {
                                        resp.on_hover_text(format!(
                                            "{path}\n中键关闭 · 右键更多操作"
                                        ))
                                    };
                                    if resp.clicked_by(egui::PointerButton::Middle) {
                                        action = Some(TabAction::Close(i));
                                    } else if resp.clicked() {
                                        action = Some(TabAction::Switch(i));
                                    }
                                    resp.context_menu(|ui| {
                                        ui.set_min_width(170.0);
                                        if icons::menu_item(
                                            ui,
                                            "close",
                                            "关闭当前标签页  Ctrl+W",
                                            false,
                                            true,
                                        )
                                        .clicked()
                                        {
                                            action = Some(TabAction::Close(i));
                                            ui.close();
                                        }
                                        if icons::menu_item(
                                            ui,
                                            "clear",
                                            "关闭其它标签页",
                                            false,
                                            tab_count > 1,
                                        )
                                        .clicked()
                                        {
                                            action = Some(TabAction::CloseOthers(i));
                                            ui.close();
                                        }
                                        if icons::menu_item(
                                            ui,
                                            "close",
                                            "关闭全部标签页",
                                            false,
                                            true,
                                        )
                                        .clicked()
                                        {
                                            action = Some(TabAction::CloseAll);
                                            ui.close();
                                        }
                                        ui.separator();
                                        if icons::menu_item(
                                            ui,
                                            "rotate",
                                            "重新加载  F5",
                                            false,
                                            !loading,
                                        )
                                        .clicked()
                                        {
                                            action = Some(TabAction::Reload(i));
                                            ui.close();
                                        }
                                        if icons::menu_item(
                                            ui,
                                            "copy",
                                            "复制文件路径",
                                            false,
                                            !path.is_empty(),
                                        )
                                        .clicked()
                                        {
                                            action = Some(TabAction::CopyPath(i));
                                            ui.close();
                                        }
                                    });
                                    if icons::button(
                                        ui,
                                        "close",
                                        "关闭标签页 (Ctrl+W)",
                                        true,
                                        false,
                                        18.0,
                                    )
                                    .clicked()
                                    {
                                        action = Some(TabAction::Close(i));
                                    }
                                }
                            });
                        });
                    if icons::button(
                        ui,
                        "open",
                        "打开图纸（新标签）  Ctrl+O",
                        true,
                        false,
                        20.0,
                    )
                    .clicked()
                    {
                        action = Some(TabAction::New);
                    }
                });
            });
        if let Some(a) = action {
            self.apply_tab_action(a, ctx);
        }
    }
}

/// 关闭某个标签后应激活的下标：关的是当前或更靠前的标签时落到相邻位置。
fn active_after_close(active: usize, closed: usize, len_before: usize) -> usize {
    let len_after = len_before.saturating_sub(1);
    if len_after == 0 {
        0
    } else if closed < active {
        active - 1
    } else if active >= len_after {
        len_after - 1
    } else {
        active
    }
}

#[cfg(test)]
mod tests {
    use super::active_after_close;

    #[test]
    fn closing_tab_keeps_a_valid_neighbor_active() {
        // 三个标签，激活中间：关掉当前 -> 落到后面的标签
        assert_eq!(active_after_close(1, 1, 3), 1);
        // 关掉前面的标签 -> 当前下标前移
        assert_eq!(active_after_close(2, 0, 3), 1);
        // 关掉最后一个且它是当前 -> 落到前一个
        assert_eq!(active_after_close(2, 2, 3), 1);
        // 关掉唯一的标签 -> 空状态
        assert_eq!(active_after_close(0, 0, 1), 0);
        // 关掉非当前的最后一个标签 -> 当前不变
        assert_eq!(active_after_close(0, 2, 3), 0);
    }
}


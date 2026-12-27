//! kurisucad-app：egui 应用（窗口、工具栏、图层面板、信息面板、快捷键）。
//!
//! 首轮为无 UI 的占位库，接入 eframe/egui 在 v1 实现阶段（T2.1）进行。
//! 此处先提供应用状态骨架，便于后续 crate 装配。

use kurisucad_core::Scene;

/// 应用状态：当前场景 + 视口。
#[derive(Default)]
pub struct AppState {
    pub scene: Option<Scene>,
    pub view: kurisucad_core::View,
}

impl AppState {
    pub fn load_scene(&mut self, scene: Scene) {
        self.scene = Some(scene);
    }
}

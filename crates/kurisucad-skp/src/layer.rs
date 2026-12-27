//! 图层：把 SketchUp 图层映射为 `kurisucad_core::Layer`，并解析实体的图层归属。
//!
//! SketchUp 图层名可能为空字符串（默认图层），统一归到 `"Layer0"`。
//! 图层隐藏（`hidden`）会让该图层上的实体在转换时被丢弃。

use kurisucad_core::Layer;
use openskp::{EntityId, SkpModel};
use std::collections::HashMap;

/// SketchUp 默认图层名（openskp 对默认图层常返回空字符串）。
pub const DEFAULT_LAYER: &str = "Layer0";

/// 图层名 → `scene.layers` 下标。
#[derive(Debug, Clone, Default)]
pub struct LayerMap {
    /// 按下标存储的图层。
    pub layers: Vec<Layer>,
    /// 图层名 → 下标。
    index: HashMap<String, u16>,
    /// 图层名 → 是否隐藏。
    hidden: HashMap<String, bool>,
}

impl LayerMap {
    /// 从 `SkpModel.layers` 构建。保证至少存在一个默认图层 "Layer0"。
    pub fn from_model(model: &SkpModel) -> Self {
        let mut map = LayerMap::default();
        // 先放默认图层，保证空名实体有归属。
        map.push(
            DEFAULT_LAYER.to_string(),
            [200, 200, 200],
            false,
            "".to_string(),
        );
        for l in &model.layers {
            let name = if l.name.is_empty() {
                DEFAULT_LAYER.to_string()
            } else {
                l.name.clone()
            };
            // 避免重复（openskp 可能把默认图层也列出来）。
            if map.index.contains_key(&name) {
                continue;
            }
            let linetype = map_line_style(&l.line_style);
            map.push(name, l.color, l.hidden, linetype);
        }
        map
    }

    fn push(&mut self, name: String, color: [u8; 3], hidden: bool, linetype: String) {
        let idx = self.layers.len() as u16;
        self.index.insert(name.clone(), idx);
        self.hidden.insert(name.clone(), hidden);
        self.layers.push(Layer {
            name,
            color,
            linetype,
            lineweight: -3.0,
            frozen: false,
            off: hidden,
            locked: false,
            plot: !hidden,
            handle: idx.to_string(),
        });
    }

    /// 图层名 → 下标；未知名返回默认图层下标 0。
    pub fn index_of(&self, name: &str) -> u16 {
        if name.is_empty() {
            return 0;
        }
        self.index.get(name).copied().unwrap_or(0)
    }

    /// 图层是否隐藏。
    pub fn is_hidden(&self, name: &str) -> bool {
        let name = if name.is_empty() { DEFAULT_LAYER } else { name };
        self.hidden.get(name).copied().unwrap_or(false)
    }

    /// 按 `layer_id` 解析图层名（openskp `layer_by_id`）。
    pub fn name_by_id(&self, model: &SkpModel, id: Option<EntityId>) -> Option<String> {
        id.and_then(|i| model.layer_by_id(i)).map(|l| {
            if l.name.is_empty() {
                DEFAULT_LAYER.to_string()
            } else {
                l.name.clone()
            }
        })
    }
}

/// SketchUp 线型名 → kurisucad-core 线型名（近似映射）。
fn map_line_style(style: &str) -> String {
    match style {
        "" | "Continuous" => "CONTINUOUS".to_string(),
        "Dash" => "DASHED".to_string(),
        "Dot" => "DOT".to_string(),
        "DashDot" => "DASHDOT".to_string(),
        "DashDotDot" => "DASHDOTDOT".to_string(),
        "LongDash" => "DASHED".to_string(),
        "LongDashDot" => "DASHDOT".to_string(),
        other => other.to_uppercase(),
    }
}

/// 实体图层名解析优先级：
/// 1. 实体显式 `layer` 名（非空）
/// 2. 实体 `layer_id` → 图层名
/// 3. 继承的容器图层（实例链）
/// 4. 默认 "Layer0"
pub fn resolve_layer_name(
    explicit: &str,
    layer_id: Option<EntityId>,
    inherited: &str,
    model: &SkpModel,
) -> String {
    if !explicit.is_empty() {
        return explicit.to_string();
    }
    if let Some(name) = LayerMap::default().name_by_id(model, layer_id) {
        return name;
    }
    if !inherited.is_empty() {
        return inherited.to_string();
    }
    DEFAULT_LAYER.to_string()
}

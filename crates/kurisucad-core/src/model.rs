//! 场景内存模型（DEV-DESIGN §5.5 的 Rust 侧结构）。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 图纸元数据。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Meta {
    /// 图头版本，如 AC1027。
    pub dwg: String,
    /// 图纸单位名称。
    pub units: String,
    /// AutoCAD INSUNITS 码。
    pub insunits: u32,
    /// 世界坐标包围盒。
    pub extmin: [f64; 2],
    pub extmax: [f64; 2],
    /// 来源与投影说明（可选）。三维模型投影成二维线稿时写入，
    /// 如 SketchUp 线稿会写 `format=SketchUp`、`projection=Top`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceInfo>,
}

/// 来源信息：文件格式与投影方式（kurisucad-core 通用，不绑定具体格式）。
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SourceInfo {
    /// 来源格式名，如 "SketchUp"。
    pub format: String,
    /// 投影方向标识，如 "top" / "front" / "side" / "isometric"。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection: Option<String>,
    /// 人类可读说明（UI 直接显示）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// 来源软件/库版本，如 "openskp 1.11.0 / SU 25.0.575"。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// 图层。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Layer {
    pub name: String,
    pub color: [u8; 3],
    pub linetype: String,
    /// 线宽（百毫米），-3 表示默认。
    pub lineweight: f32,
    pub frozen: bool,
    /// 图层关闭（DXF 负色号 / DWG flag0 bit1）
    #[serde(default)]
    pub off: bool,
    pub locked: bool,
    pub plot: bool,
    pub handle: String,
}

impl Default for Layer {
    fn default() -> Self {
        Layer {
            name: "0".into(),
            color: [255, 255, 255],
            linetype: "CONTINUOUS".into(),
            lineweight: -3.0,
            frozen: false,
            off: false,
            locked: false,
            plot: true,
            handle: "0".into(),
        }
    }
}

/// 文本实体。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Text {
    pub handle: u64,
    pub layer: u16,
    pub text: String,
    pub at: [f64; 2],
    pub height: f64,
    pub rotation: f64,
    pub halign: u16,
    pub valign: u16,
    pub style: String,
}

/// 图纸空间布局（Paper Space）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Layout {
    pub name: String,
    #[serde(default)]
    pub tab_order: i32,
    #[serde(default)]
    pub entities: Vec<Entity>,
}

/// 图框 / 拆图页。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sheet {
    pub no: String,
    pub name: String,
    pub bbox: [f64; 4],
}

/// 实体统计。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Stats {
    /// 模型空间实体总数（含被跳过/未支持的类型）。
    pub entities: u64,
    /// 实际输出的实体行数（判空图用，防“全跳过静默空图”）。
    #[serde(default)]
    pub serialized: u64,
    /// 未支持/被跳过的实体数。
    #[serde(default)]
    pub skipped: u64,
    pub texts: u64,
    #[serde(default)]
    pub by_kind: BTreeMap<String, i64>,
    #[serde(default)]
    pub by_layer: BTreeMap<String, i64>,
    /// CLASSES 段里识别到的天正/浩辰等第三方类名清单。
    #[serde(default)]
    pub tch_classes: Vec<String>,
    #[serde(default)]
    pub proxy_entities: i64,
    #[serde(default)]
    pub proxy_rendered: i64,
}

fn default_mtext_attach() -> u16 {
    1
}

/// 图元几何。字段与侧车 `scene.ndjson` 的 entity 行一一对应。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EntityKind {
    Line {
        p1: [f64; 2],
        p2: [f64; 2],
    },
    Polyline {
        closed: bool,
        pts: Vec<[f64; 2]>,
        /// 与 pts 对齐的凸度（仅 DWG LWPOLYLINE 有；缺失为空）。
        #[serde(default)]
        bulges: Vec<f64>,
    },
    Arc {
        center: [f64; 2],
        r: f64,
        a0: f64,
        a1: f64,
    },
    Circle {
        center: [f64; 2],
        r: f64,
    },
    Ellipse {
        center: [f64; 2],
        major: [f64; 2],
        ratio: f64,
        a0: f64,
        a1: f64,
    },
    Point {
        at: [f64; 2],
    },
    Text(Text),
    MText {
        text: String,
        at: [f64; 2],
        h: f64,
        rot: f64,
        /// 附着点（1-9：上/中/下 × 左/中/右，默认 1 左上）。
        #[serde(default = "default_mtext_attach")]
        attach: u16,
    },
    Spline {
        closed: bool,
        pts: Vec<[f64; 2]>,
    },
    Insert {
        block: String,
        at: [f64; 2],
        scale: [f64; 2],
        rot: f64,
        /// 块属性文本（ATTDEF/ATTRIB），随 INSERT 变换一起绘制。
        #[serde(default)]
        attribs: Vec<Entity>,
        /// XCLIP 裁剪多边形（世界坐标；空=不裁剪）。
        #[serde(default)]
        clip: Vec<[f64; 2]>,
    },
    /// 实心填充（SOLID / TRACE），按顶点顺序画闭合折线。
    Solid {
        pts: Vec<[f64; 2]>,
    },
    /// 图纸空间视口：把模型空间按视图中心/视图高度显示在图纸矩形内。
    Viewport {
        center: [f64; 2],
        width: f64,
        height: f64,
        #[serde(default)]
        view_ctr: [f64; 2],
        #[serde(default)]
        view_size: f64,
        #[serde(default)]
        twist: f64,
    },
    /// 图案/实心填充：一组闭合边界环。
    Hatch {
        solid: bool,
        #[serde(default)]
        pattern: String,
        /// 填充图案角度（弧度；仅作兜底与界面信息，deflines 已含最终方向）。
        #[serde(default)]
        angle: f64,
        /// 填充图案比例（仅作兜底与界面信息，deflines 已含最终比例）。
        #[serde(default)]
        scale: f64,
        /// 图案定义线（角度/原点/偏移/划线表，已应用角度与比例）。
        #[serde(default)]
        deflines: Vec<HatchDefLine>,
        loops: Vec<Vec<[f64; 2]>>,
    },
}

/// HATCH 图案定义线：角度为弧度，原点/偏移/划线均为实体坐标单位。
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct HatchDefLine {
    #[serde(default)]
    pub angle: f64,
    #[serde(default)]
    pub pt0: [f64; 2],
    #[serde(default)]
    pub offset: [f64; 2],
    #[serde(default)]
    pub dashes: Vec<f64>,
}

/// 单个实体。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entity {
    pub handle: u64,
    /// 图层下标（scene.layers 的下标；越界视为 0）。
    pub layer: u16,
    /// 实体真彩覆盖色（代理图形等可选携带）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    /// 实体线型名覆盖（缺省/ByLayer/ByBlock 不携带，回落图层线型）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linetype: Option<String>,
    /// 实体线宽覆盖（1/100 mm；缺省或 <=0 回落图层线宽）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineweight: Option<f32>,
    pub kind: EntityKind,
}

/// 完整场景：解析一张图纸后驻留内存的全部内容。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Scene {
    pub meta: Meta,
    pub layers: Vec<Layer>,
    pub entities: Vec<Entity>,
    pub texts: Vec<Text>,
    pub sheets: Vec<Sheet>,
    pub stats: Stats,
    /// 块定义：块句柄 → 局部坐标实体列表（Rust 侧做 INSERT 展开）。
    #[serde(default, skip_serializing)]
    pub blocks: std::collections::BTreeMap<u64, Vec<Entity>>,
    /// 图纸空间布局（不含模型空间；模型空间仍走 entities）。
    #[serde(default, skip_serializing)]
    pub layouts: Vec<Layout>,
}

impl Scene {
    /// 取实体所在图层（越界回退到 0 号图层，再没有则返回默认图层）。
    pub fn layer_of(&self, e: &Entity) -> Layer {
        self.layers
            .get(e.layer as usize)
            .cloned()
            .unwrap_or_default()
    }
}

/// 视口变换：以 f64 锚点规避大坐标 f32 精度损失（DEV-DESIGN §5.6.1）。
/// 屏幕坐标以画布中心为原点，Y 轴向下（CAD 的 Y 轴向上，绘制时翻转）。
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub center: [f64; 2],
    /// 像素 / 图纸单位。
    pub scale: f64,
}

impl Default for View {
    fn default() -> Self {
        View {
            center: [0.0, 0.0],
            scale: 1.0,
        }
    }
}

impl View {
    /// 世界坐标 → 以画布中心为原点的屏幕坐标（先减锚点再转 f32）。
    pub fn world_to_screen(&self, p: [f64; 2]) -> [f32; 2] {
        let dx = (p[0] - self.center[0]) * self.scale;
        let dy = -(p[1] - self.center[1]) * self.scale;
        [dx as f32, dy as f32]
    }

    /// 以画布中心为原点的屏幕坐标 → 世界坐标。
    pub fn screen_to_world(&self, s: [f64; 2]) -> [f64; 2] {
        [
            self.center[0] + s[0] / self.scale,
            self.center[1] - s[1] / self.scale,
        ]
    }

    /// 以给定屏幕点为锚点缩放：锚点下的世界坐标保持不动。
    /// `anchor` 为相对画布中心的屏幕坐标。
    pub fn zoom_at(&mut self, factor: f64, anchor: [f64; 2]) {
        let before = self.screen_to_world(anchor);
        let new_scale = (self.scale * factor).clamp(1e-3, 1e5);
        self.scale = new_scale;
        let after = self.screen_to_world(anchor);
        self.center[0] += before[0] - after[0];
        self.center[1] += before[1] - after[1];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_roundtrip_and_zoom_anchor() {
        let mut v = View {
            center: [100.0, 200.0],
            scale: 2.0,
        };
        let s = v.world_to_screen([110.0, 190.0]);
        // x: +10*2=20；世界 y=190 在中心 200 下方 → 屏幕 y 向下为正 = +20
        assert!((s[0] - 20.0).abs() < 1e-4);
        assert!((s[1] - 20.0).abs() < 1e-4);
        let w = v.screen_to_world([s[0] as f64, s[1] as f64]);
        assert!((w[0] - 110.0).abs() < 1e-9 && (w[1] - 190.0).abs() < 1e-9);

        let anchor = [30.0, -40.0];
        let before = v.screen_to_world([anchor[0] as f64, anchor[1] as f64]);
        v.zoom_at(1.5, anchor);
        let after = v.screen_to_world([anchor[0] as f64, anchor[1] as f64]);
        assert!((before[0] - after[0]).abs() < 1e-9 && (before[1] - after[1]).abs() < 1e-9);
    }
}

//! kurisucad-scene：NDJSON 场景解析与 schema 校验（DEV-DESIGN §5.4）。
//!
//! 侧车输出为 NDJSON，逐行解析为 kurisucad-core 的 Scene。schema 升版即破坏性变更，
//! 本 crate 只认 schema=1，不匹配直接报错，不猜字段。

use kurisucad_core::{Entity, EntityKind, Layout, Meta, Scene, Sheet, SourceInfo, Text};
use serde::de::{self, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::fmt;

/// 侧车 scene.ndjson 的 schema 版本，写死合同。
pub const SCHEMA_VERSION: u32 = 1;

/// 解析错误：带行号便于定位坏行。
#[derive(Debug)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ParseError {}

/// 逐行解析 NDJSON，返回完整 Scene。
pub fn parse_scene(ndjson: &str) -> Result<Scene, ParseError> {
    let mut scene = Scene::default();
    let mut schema_seen: Option<u32> = None;
    for (i, line) in ndjson.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        if parse_line(line, i + 1, &mut scene, &mut schema_seen)? {
            break;
        }
    }
    finish_scene(scene, schema_seen)
}

/// 从流式读取器解析 NDJSON（逐行读取，不先读完整文件、不构造 Value 树）。
pub fn parse_scene_reader<R: std::io::Read>(reader: R) -> Result<Scene, ParseError> {
    use std::io::BufRead;
    let mut scene = Scene::default();
    let mut schema_seen: Option<u32> = None;
    for (i, line) in std::io::BufReader::new(reader).lines().enumerate() {
        let line = line.map_err(|e| ParseError {
            line: i + 1,
            message: format!("读取场景失败：{e}"),
        })?;
        if line.trim().is_empty() {
            continue;
        }
        if parse_line(&line, i + 1, &mut scene, &mut schema_seen)? {
            break;
        }
    }
    finish_scene(scene, schema_seen)
}

fn finish_scene(scene: Scene, schema_seen: Option<u32>) -> Result<Scene, ParseError> {
    match schema_seen {
        None => Err(ParseError {
            line: 0,
            message: "缺少 meta 行".into(),
        }),
        Some(_) => Ok(scene),
    }
}

#[derive(Deserialize)]
struct LineProbe {
    #[serde(rename = "type", default)]
    ty: LooseStr,
    #[serde(default)]
    kind: LooseStr,
}

#[derive(Deserialize)]
struct MetaLine {
    #[serde(default)]
    schema: OptU64,
    #[serde(default)]
    dwg: Option<String>,
    #[serde(default)]
    units: Option<String>,
    #[serde(default)]
    insunits: Option<u32>,
    #[serde(default)]
    extmin: Option<[f64; 2]>,
    #[serde(default)]
    extmax: Option<[f64; 2]>,
    /// 来源与投影说明（可选；DWG 侧车不写，SKP 等投影来源会写）。
    #[serde(default)]
    source: Option<SourceInfo>,
}

impl MetaLine {
    fn into_meta(self) -> Result<Meta, String> {
        Ok(Meta {
            dwg: self.dwg.ok_or("missing field `dwg`")?,
            units: self.units.ok_or("missing field `units`")?,
            insunits: self.insunits.ok_or("missing field `insunits`")?,
            extmin: self.extmin.ok_or("missing field `extmin`")?,
            extmax: self.extmax.ok_or("missing field `extmax`")?,
            source: self.source,
        })
    }
}

#[derive(Deserialize)]
struct BlockdefLine {
    #[serde(default)]
    handle: HandleRaw,
    #[serde(default)]
    entities: Vec<RawEntity>,
}

#[derive(Deserialize)]
struct LayoutLine {
    #[serde(default)]
    name: LooseStr,
    #[serde(default)]
    tab_order: LooseI64,
    #[serde(default)]
    entities: Vec<RawEntity>,
}

fn parse_line(
    line: &str,
    line_no: usize,
    scene: &mut Scene,
    schema_seen: &mut Option<u32>,
) -> Result<bool, ParseError> {
    let perr = |msg: String| ParseError {
        line: line_no,
        message: msg,
    };
    let probe: LineProbe = serde_json::from_str(line).map_err(|e| ParseError {
        line: line_no,
        message: format!("不是合法 JSON：{e}"),
    })?;

    match probe.ty.0.as_str() {
        "meta" => {
            let raw: MetaLine =
                serde_json::from_str(line).map_err(|e| perr(format!("meta 字段解析失败：{e}")))?;
            let schema_u64 = raw
                .schema
                .0
                .ok_or_else(|| perr("meta 缺 schema 字段".into()))?;
            let schema = schema_u64 as u32;
            *schema_seen = Some(schema);
            if schema != SCHEMA_VERSION {
                return Err(perr(format!(
                    "不支持的 schema 版本 {schema}，本程序只认 {SCHEMA_VERSION}"
                )));
            }
            let meta = raw
                .into_meta()
                .map_err(|e| perr(format!("meta 字段解析失败：{e}")))?;
            scene.meta = meta;
        }
        "layer" => {
            let l: kurisucad_core::Layer =
                serde_json::from_str(line).map_err(|e| perr(format!("layer 解析失败：{e}")))?;
            scene.layers.push(l);
        }
        "entity" => {
            if probe.kind.0.starts_with("skipped_") {
                return Err(perr(format!("不应出现在实体行的 kind：{}", probe.kind.0)));
            }
            match parse_entity_line(line) {
                Ok(e) => {
                    if let EntityKind::Text(ref t) = e.kind {
                        scene.texts.push(t.clone());
                    } else if let EntityKind::MText {
                        ref text,
                        at,
                        h,
                        rot,
                        attach,
                    } = e.kind
                    {
                        let (halign, valign) = mtext_align(attach);
                        scene.texts.push(Text {
                            handle: e.handle,
                            layer: e.layer,
                            text: text.clone(),
                            at,
                            height: h,
                            rotation: rot,
                            halign,
                            valign,
                            style: String::new(),
                        });
                    }
                    scene.entities.push(e);
                }
                Err(message) if message.starts_with("不支持的实体 kind") => {
                    // 未知实体 kind：侧车升级新增类型时，旧版主程序跳过该行而不拒绝整张图
                }
                Err(message) => return Err(perr(message)),
            }
        }
        "sheet" => {
            let s: Sheet =
                serde_json::from_str(line).map_err(|e| perr(format!("sheet 解析失败：{e}")))?;
            scene.sheets.push(s);
        }
        "stats" => {
            scene.stats =
                serde_json::from_str(line).map_err(|e| perr(format!("stats 解析失败：{e}")))?;
        }
        "blockdef" => {
            let raw: BlockdefLine =
                serde_json::from_str(line).map_err(|e| perr(format!("blockdef 解析失败：{e}")))?;
            let handle = raw.handle.0;
            let list = raw
                .entities
                .into_iter()
                .filter_map(|row| convert_entity(row).ok())
                .collect();
            scene.blocks.insert(handle, list);
        }
        "layout" => {
            let raw: LayoutLine =
                serde_json::from_str(line).map_err(|e| perr(format!("layout 解析失败：{e}")))?;
            let entities = raw
                .entities
                .into_iter()
                .filter_map(|row| convert_entity(row).ok())
                .collect();
            scene.layouts.push(Layout {
                name: raw.name.0,
                tab_order: raw.tab_order.0 as i32,
                entities,
            });
        }
        "end" => return Ok(true),
        _ => {
            // 未知类型行：向前兼容容忍，跳过。
        }
    }
    Ok(false)
}

fn parse_entity_line(line: &str) -> Result<Entity, String> {
    let raw: RawEntity = serde_json::from_str(line).map_err(|e| format!("entity 解析失败：{e}"))?;
    convert_entity(raw)
}

fn convert_entity(v: RawEntity) -> Result<Entity, String> {
    let handle = v.handle.0;
    let layer = v.layer.0.unwrap_or(0) as u16;
    let kind_name = v.kind.0.clone();
    let color = v.color.0;
    let linetype = v
        .linetype
        .as_ref()
        .map(|s| s.0.trim())
        .filter(|s| {
            !s.is_empty()
                && !s.eq_ignore_ascii_case("BYLAYER")
                && !s.eq_ignore_ascii_case("BYBLOCK")
        })
        .map(String::from);
    let lineweight = v.lineweight.map(|x| x.0 as f32).filter(|x| *x > 0.0);

    let height = pick_height(v.h, v.height);
    let viewport_height = v.height.map(|x| x.0).unwrap_or(0.0);
    let kind = match kind_name.as_str() {
        "line" => EntityKind::Line {
            p1: v.p1.required("p1")?,
            p2: v.p2.required("p2")?,
        },
        "polyline" => EntityKind::Polyline {
            closed: v.closed.0,
            pts: v.pts.0,
            bulges: v.bulges.0,
        },
        "arc" => EntityKind::Arc {
            center: v.center.required("center")?,
            r: v.r.0,
            a0: v.a0.0,
            a1: v.a1.0,
        },
        "circle" => EntityKind::Circle {
            center: v.center.required("center")?,
            r: v.r.0,
        },
        "ellipse" => EntityKind::Ellipse {
            center: v.center.required("center")?,
            major: v.major.optional([1.0, 0.0]),
            ratio: v.ratio.map(|x| x.0).unwrap_or(1.0),
            a0: v.a0.0,
            a1: v.a1.0,
        },
        "point" => EntityKind::Point {
            at: v.at.optional([0.0, 0.0]),
        },
        "text" => EntityKind::Text(Text {
            handle,
            layer,
            text: v.text.0,
            at: v.at.optional([0.0, 0.0]),
            height,
            rotation: v.rot.0,
            halign: v.halign.0.unwrap_or(0) as u16,
            valign: v.valign.0.unwrap_or(0) as u16,
            style: v.style.0,
        }),
        "mtext" => EntityKind::MText {
            text: v.text.0,
            at: v.at.optional([0.0, 0.0]),
            h: height,
            rot: v.rot.0,
            attach: v.attach.0.unwrap_or(1) as u16,
        },
        "spline" => EntityKind::Spline {
            closed: v.closed.0,
            pts: v.pts.0,
        },
        "insert" => {
            let attribs = v
                .attribs
                .into_iter()
                .filter_map(|row| convert_entity(row).ok())
                .collect();
            EntityKind::Insert {
                block: v.block.0,
                at: v.at.optional([0.0, 0.0]),
                scale: match v.scale {
                    ScaleRaw::Pair(field) => field.optional([1.0, 1.0]),
                    _ => [1.0, 1.0],
                },
                rot: v.rot.0,
                attribs,
                clip: v.clip.0,
            }
        }
        "viewport" => EntityKind::Viewport {
            center: v.center.optional([0.0, 0.0]),
            width: v.width.0,
            height: viewport_height,
            view_ctr: v.view_ctr.optional([0.0, 0.0]),
            view_size: v.view_size.0,
            twist: v.twist.0,
        },
        "solid" => EntityKind::Solid { pts: v.pts.0 },
        "hatch" => EntityKind::Hatch {
            solid: v.solid.0,
            pattern: v.pattern.0,
            angle: v.angle.0,
            scale: match v.scale {
                ScaleRaw::Num(x) if x.is_finite() && x != 0.0 => x,
                _ => 1.0,
            },
            deflines: v
                .deflines
                .into_iter()
                .map(|d| kurisucad_core::HatchDefLine {
                    angle: d.angle.0,
                    pt0: d.pt0.optional([0.0, 0.0]),
                    offset: d.offset.optional([0.0, 0.0]),
                    dashes: d.dashes.0,
                })
                .collect(),
            loops: v.loops.into_iter().map(|p| p.0).collect(),
        },
        small if small.starts_with("skipped_") => {
            return Err(format!("不应出现在实体行的 kind：{small}"));
        }
        _ => return Err(format!("不支持的实体 kind：{kind_name}")),
    };
    Ok(Entity {
        handle,
        layer,
        color,
        linetype,
        lineweight,
        kind,
    })
}

fn pick_height(h: Option<LooseF64>, height: Option<LooseF64>) -> f64 {
    match h {
        Some(x) => x.0,
        None => height.map(|x| x.0).unwrap_or(0.0),
    }
}

#[derive(Deserialize, Default)]
struct RawEntity {
    #[serde(default)]
    handle: HandleRaw,
    #[serde(default)]
    layer: OptU64,
    #[serde(default)]
    kind: LooseStr,
    #[serde(default)]
    color: ColorRaw,
    #[serde(default)]
    linetype: Option<LooseStr>,
    #[serde(default)]
    lineweight: Option<LooseF64>,
    #[serde(default)]
    p1: Arr2Field,
    #[serde(default)]
    p2: Arr2Field,
    #[serde(default)]
    closed: LooseBool,
    #[serde(default)]
    pts: PtsRaw,
    #[serde(default)]
    bulges: NumVec,
    #[serde(default)]
    center: Arr2Field,
    #[serde(default)]
    r: LooseF64,
    #[serde(default)]
    a0: LooseF64,
    #[serde(default)]
    a1: LooseF64,
    #[serde(default)]
    major: Arr2Field,
    #[serde(default)]
    ratio: Option<LooseF64>,
    #[serde(default)]
    at: Arr2Field,
    #[serde(default)]
    text: LooseStr,
    #[serde(default)]
    h: Option<LooseF64>,
    #[serde(default)]
    height: Option<LooseF64>,
    #[serde(default)]
    rot: LooseF64,
    #[serde(default)]
    halign: OptU64,
    #[serde(default)]
    valign: OptU64,
    #[serde(default)]
    style: LooseStr,
    #[serde(default)]
    attach: OptU64,
    #[serde(default)]
    block: LooseStr,
    #[serde(default)]
    scale: ScaleRaw,
    #[serde(default)]
    attribs: Vec<RawEntity>,
    #[serde(default)]
    clip: PtsRaw,
    #[serde(default)]
    width: LooseF64,
    #[serde(default)]
    view_ctr: Arr2Field,
    #[serde(default)]
    view_size: LooseF64,
    #[serde(default)]
    twist: LooseF64,
    #[serde(default)]
    solid: LooseBool,
    #[serde(default)]
    pattern: LooseStr,
    #[serde(default)]
    angle: LooseF64,
    #[serde(default)]
    deflines: Vec<RawDefLine>,
    #[serde(default)]
    loops: Vec<PtsRaw>,
}

#[derive(Deserialize, Default)]
struct RawDefLine {
    #[serde(default)]
    angle: LooseF64,
    #[serde(default)]
    pt0: Arr2Field,
    #[serde(default)]
    offset: Arr2Field,
    #[serde(default)]
    dashes: NumVec,
}

// ===== 宽松字段类型：保持旧 Value 取值的容错语义，但不再构造 Value 树 =====

#[derive(Default, Clone, Copy)]
struct LooseF64(f64);

impl<'de> Deserialize<'de> for LooseF64 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = LooseF64;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("任意 JSON 值")
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<LooseF64, E> {
                Ok(LooseF64(v))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<LooseF64, E> {
                Ok(LooseF64(v as f64))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<LooseF64, E> {
                Ok(LooseF64(v as f64))
            }
            fn visit_bool<E: de::Error>(self, _v: bool) -> Result<LooseF64, E> {
                Ok(LooseF64(0.0))
            }
            fn visit_str<E: de::Error>(self, _v: &str) -> Result<LooseF64, E> {
                Ok(LooseF64(0.0))
            }
            fn visit_string<E: de::Error>(self, _v: String) -> Result<LooseF64, E> {
                Ok(LooseF64(0.0))
            }
            fn visit_unit<E: de::Error>(self) -> Result<LooseF64, E> {
                Ok(LooseF64(0.0))
            }
            fn visit_none<E: de::Error>(self) -> Result<LooseF64, E> {
                Ok(LooseF64(0.0))
            }
            fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<LooseF64, D2::Error> {
                LooseF64::deserialize(d)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<LooseF64, A::Error> {
                while s.next_element::<IgnoredAny>()?.is_some() {}
                Ok(LooseF64(0.0))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<LooseF64, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(LooseF64(0.0))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default, Clone, Copy)]
struct LooseBool(bool);

impl<'de> Deserialize<'de> for LooseBool {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = LooseBool;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("任意 JSON 值")
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<LooseBool, E> {
                Ok(LooseBool(v))
            }
            fn visit_f64<E: de::Error>(self, _v: f64) -> Result<LooseBool, E> {
                Ok(LooseBool(false))
            }
            fn visit_i64<E: de::Error>(self, _v: i64) -> Result<LooseBool, E> {
                Ok(LooseBool(false))
            }
            fn visit_u64<E: de::Error>(self, _v: u64) -> Result<LooseBool, E> {
                Ok(LooseBool(false))
            }
            fn visit_str<E: de::Error>(self, _v: &str) -> Result<LooseBool, E> {
                Ok(LooseBool(false))
            }
            fn visit_string<E: de::Error>(self, _v: String) -> Result<LooseBool, E> {
                Ok(LooseBool(false))
            }
            fn visit_unit<E: de::Error>(self) -> Result<LooseBool, E> {
                Ok(LooseBool(false))
            }
            fn visit_none<E: de::Error>(self) -> Result<LooseBool, E> {
                Ok(LooseBool(false))
            }
            fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<LooseBool, D2::Error> {
                LooseBool::deserialize(d)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<LooseBool, A::Error> {
                while s.next_element::<IgnoredAny>()?.is_some() {}
                Ok(LooseBool(false))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<LooseBool, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(LooseBool(false))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default, Clone, Copy)]
struct LooseI64(i64);

impl<'de> Deserialize<'de> for LooseI64 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = LooseI64;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("任意 JSON 值")
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<LooseI64, E> {
                Ok(LooseI64(v))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<LooseI64, E> {
                Ok(LooseI64(v as i64))
            }
            fn visit_f64<E: de::Error>(self, _v: f64) -> Result<LooseI64, E> {
                Ok(LooseI64(0))
            }
            fn visit_bool<E: de::Error>(self, _v: bool) -> Result<LooseI64, E> {
                Ok(LooseI64(0))
            }
            fn visit_str<E: de::Error>(self, _v: &str) -> Result<LooseI64, E> {
                Ok(LooseI64(0))
            }
            fn visit_string<E: de::Error>(self, _v: String) -> Result<LooseI64, E> {
                Ok(LooseI64(0))
            }
            fn visit_unit<E: de::Error>(self) -> Result<LooseI64, E> {
                Ok(LooseI64(0))
            }
            fn visit_none<E: de::Error>(self) -> Result<LooseI64, E> {
                Ok(LooseI64(0))
            }
            fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<LooseI64, D2::Error> {
                LooseI64::deserialize(d)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<LooseI64, A::Error> {
                while s.next_element::<IgnoredAny>()?.is_some() {}
                Ok(LooseI64(0))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<LooseI64, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(LooseI64(0))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default, Clone)]
struct LooseStr(String);

impl<'de> Deserialize<'de> for LooseStr {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = LooseStr;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("任意 JSON 值")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<LooseStr, E> {
                Ok(LooseStr(v.to_string()))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<LooseStr, E> {
                Ok(LooseStr(v))
            }
            fn visit_f64<E: de::Error>(self, _v: f64) -> Result<LooseStr, E> {
                Ok(LooseStr(String::new()))
            }
            fn visit_i64<E: de::Error>(self, _v: i64) -> Result<LooseStr, E> {
                Ok(LooseStr(String::new()))
            }
            fn visit_u64<E: de::Error>(self, _v: u64) -> Result<LooseStr, E> {
                Ok(LooseStr(String::new()))
            }
            fn visit_bool<E: de::Error>(self, _v: bool) -> Result<LooseStr, E> {
                Ok(LooseStr(String::new()))
            }
            fn visit_unit<E: de::Error>(self) -> Result<LooseStr, E> {
                Ok(LooseStr(String::new()))
            }
            fn visit_none<E: de::Error>(self) -> Result<LooseStr, E> {
                Ok(LooseStr(String::new()))
            }
            fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<LooseStr, D2::Error> {
                LooseStr::deserialize(d)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<LooseStr, A::Error> {
                while s.next_element::<IgnoredAny>()?.is_some() {}
                Ok(LooseStr(String::new()))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<LooseStr, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(LooseStr(String::new()))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default, Clone, Copy)]
struct OptU64(Option<u64>);

impl<'de> Deserialize<'de> for OptU64 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptU64;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("任意 JSON 值")
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<OptU64, E> {
                Ok(OptU64(Some(v)))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<OptU64, E> {
                Ok(OptU64(if v >= 0 { Some(v as u64) } else { None }))
            }
            fn visit_f64<E: de::Error>(self, _v: f64) -> Result<OptU64, E> {
                Ok(OptU64(None))
            }
            fn visit_bool<E: de::Error>(self, _v: bool) -> Result<OptU64, E> {
                Ok(OptU64(None))
            }
            fn visit_str<E: de::Error>(self, _v: &str) -> Result<OptU64, E> {
                Ok(OptU64(None))
            }
            fn visit_string<E: de::Error>(self, _v: String) -> Result<OptU64, E> {
                Ok(OptU64(None))
            }
            fn visit_unit<E: de::Error>(self) -> Result<OptU64, E> {
                Ok(OptU64(None))
            }
            fn visit_none<E: de::Error>(self) -> Result<OptU64, E> {
                Ok(OptU64(None))
            }
            fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<OptU64, D2::Error> {
                OptU64::deserialize(d)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<OptU64, A::Error> {
                while s.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptU64(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<OptU64, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(OptU64(None))
            }
        }
        d.deserialize_any(V)
    }
}

/// 严格数字（非数字返回 None，不落成 0），用于 pts / bulges / dashes 的 filter_map 语义。
#[derive(Default, Clone, Copy)]
struct OptNum(Option<f64>);

impl<'de> Deserialize<'de> for OptNum {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptNum;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("任意 JSON 值")
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<OptNum, E> {
                Ok(OptNum(Some(v)))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<OptNum, E> {
                Ok(OptNum(Some(v as f64)))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<OptNum, E> {
                Ok(OptNum(Some(v as f64)))
            }
            fn visit_bool<E: de::Error>(self, _v: bool) -> Result<OptNum, E> {
                Ok(OptNum(None))
            }
            fn visit_str<E: de::Error>(self, _v: &str) -> Result<OptNum, E> {
                Ok(OptNum(None))
            }
            fn visit_string<E: de::Error>(self, _v: String) -> Result<OptNum, E> {
                Ok(OptNum(None))
            }
            fn visit_unit<E: de::Error>(self) -> Result<OptNum, E> {
                Ok(OptNum(None))
            }
            fn visit_none<E: de::Error>(self) -> Result<OptNum, E> {
                Ok(OptNum(None))
            }
            fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<OptNum, D2::Error> {
                OptNum::deserialize(d)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<OptNum, A::Error> {
                while s.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptNum(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<OptNum, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(OptNum(None))
            }
        }
        d.deserialize_any(V)
    }
}

/// [x, y] 数组字段：保留 arr2 的三种结果（缺失/非数组、长度不足、有效）。
#[derive(Default)]
enum Arr2Field {
    #[default]
    None,
    Short,
    Ok([f64; 2]),
}

impl Arr2Field {
    fn required(self, key: &str) -> Result<[f64; 2], String> {
        match self {
            Arr2Field::Ok(v) => Ok(v),
            Arr2Field::Short => Err(format!("{key} 数组长度不足")),
            Arr2Field::None => Err(format!("缺 {key} 数组")),
        }
    }
    fn optional(self, default: [f64; 2]) -> [f64; 2] {
        match self {
            Arr2Field::Ok(v) => v,
            _ => default,
        }
    }
}

impl<'de> Deserialize<'de> for Arr2Field {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Arr2Field;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("任意 JSON 值")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<Arr2Field, A::Error> {
                let a: Option<LooseF64> = s.next_element()?;
                let b: Option<LooseF64> = s.next_element()?;
                while s.next_element::<IgnoredAny>()?.is_some() {}
                Ok(match (a, b) {
                    (Some(x), Some(y)) => Arr2Field::Ok([x.0, y.0]),
                    _ => Arr2Field::Short,
                })
            }
            fn visit_f64<E: de::Error>(self, _v: f64) -> Result<Arr2Field, E> {
                Ok(Arr2Field::None)
            }
            fn visit_i64<E: de::Error>(self, _v: i64) -> Result<Arr2Field, E> {
                Ok(Arr2Field::None)
            }
            fn visit_u64<E: de::Error>(self, _v: u64) -> Result<Arr2Field, E> {
                Ok(Arr2Field::None)
            }
            fn visit_bool<E: de::Error>(self, _v: bool) -> Result<Arr2Field, E> {
                Ok(Arr2Field::None)
            }
            fn visit_str<E: de::Error>(self, _v: &str) -> Result<Arr2Field, E> {
                Ok(Arr2Field::None)
            }
            fn visit_string<E: de::Error>(self, _v: String) -> Result<Arr2Field, E> {
                Ok(Arr2Field::None)
            }
            fn visit_unit<E: de::Error>(self) -> Result<Arr2Field, E> {
                Ok(Arr2Field::None)
            }
            fn visit_none<E: de::Error>(self) -> Result<Arr2Field, E> {
                Ok(Arr2Field::None)
            }
            fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<Arr2Field, D2::Error> {
                Arr2Field::deserialize(d)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Arr2Field, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(Arr2Field::None)
            }
        }
        d.deserialize_any(V)
    }
}

/// insert 的 scale 是 [sx, sy]，hatch 的 scale 是数字：按 JSON 形态分别保留。
#[derive(Default)]
enum ScaleRaw {
    #[default]
    None,
    Pair(Arr2Field),
    Num(f64),
}

impl<'de> Deserialize<'de> for ScaleRaw {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = ScaleRaw;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("任意 JSON 值")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<ScaleRaw, A::Error> {
                let a: Option<LooseF64> = s.next_element()?;
                let b: Option<LooseF64> = s.next_element()?;
                while s.next_element::<IgnoredAny>()?.is_some() {}
                Ok(ScaleRaw::Pair(match (a, b) {
                    (Some(x), Some(y)) => Arr2Field::Ok([x.0, y.0]),
                    _ => Arr2Field::Short,
                }))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<ScaleRaw, E> {
                Ok(ScaleRaw::Num(v))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<ScaleRaw, E> {
                Ok(ScaleRaw::Num(v as f64))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<ScaleRaw, E> {
                Ok(ScaleRaw::Num(v as f64))
            }
            fn visit_bool<E: de::Error>(self, _v: bool) -> Result<ScaleRaw, E> {
                Ok(ScaleRaw::None)
            }
            fn visit_str<E: de::Error>(self, _v: &str) -> Result<ScaleRaw, E> {
                Ok(ScaleRaw::None)
            }
            fn visit_string<E: de::Error>(self, _v: String) -> Result<ScaleRaw, E> {
                Ok(ScaleRaw::None)
            }
            fn visit_unit<E: de::Error>(self) -> Result<ScaleRaw, E> {
                Ok(ScaleRaw::None)
            }
            fn visit_none<E: de::Error>(self) -> Result<ScaleRaw, E> {
                Ok(ScaleRaw::None)
            }
            fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<ScaleRaw, D2::Error> {
                ScaleRaw::deserialize(d)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<ScaleRaw, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(ScaleRaw::None)
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default)]
struct ColorRaw(Option<[u8; 3]>);

impl<'de> Deserialize<'de> for ColorRaw {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = ColorRaw;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("任意 JSON 值")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<ColorRaw, A::Error> {
                let a: Option<OptU64> = s.next_element()?;
                let b: Option<OptU64> = s.next_element()?;
                let c: Option<OptU64> = s.next_element()?;
                while s.next_element::<IgnoredAny>()?.is_some() {}
                let a = a.and_then(|x| x.0);
                let b = b.and_then(|x| x.0);
                let c = c.and_then(|x| x.0);
                Ok(ColorRaw(match (a, b, c) {
                    (Some(a), Some(b), Some(c)) => {
                        Some([a.min(255) as u8, b.min(255) as u8, c.min(255) as u8])
                    }
                    _ => None,
                }))
            }
            fn visit_f64<E: de::Error>(self, _v: f64) -> Result<ColorRaw, E> {
                Ok(ColorRaw(None))
            }
            fn visit_i64<E: de::Error>(self, _v: i64) -> Result<ColorRaw, E> {
                Ok(ColorRaw(None))
            }
            fn visit_u64<E: de::Error>(self, _v: u64) -> Result<ColorRaw, E> {
                Ok(ColorRaw(None))
            }
            fn visit_bool<E: de::Error>(self, _v: bool) -> Result<ColorRaw, E> {
                Ok(ColorRaw(None))
            }
            fn visit_str<E: de::Error>(self, _v: &str) -> Result<ColorRaw, E> {
                Ok(ColorRaw(None))
            }
            fn visit_string<E: de::Error>(self, _v: String) -> Result<ColorRaw, E> {
                Ok(ColorRaw(None))
            }
            fn visit_unit<E: de::Error>(self) -> Result<ColorRaw, E> {
                Ok(ColorRaw(None))
            }
            fn visit_none<E: de::Error>(self) -> Result<ColorRaw, E> {
                Ok(ColorRaw(None))
            }
            fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<ColorRaw, D2::Error> {
                ColorRaw::deserialize(d)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<ColorRaw, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(ColorRaw(None))
            }
        }
        d.deserialize_any(V)
    }
}

struct PointPair(Option<[f64; 2]>);

impl<'de> Deserialize<'de> for PointPair {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = PointPair;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("任意 JSON 值")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<PointPair, A::Error> {
                let a: Option<OptNum> = s.next_element()?;
                let b: Option<OptNum> = s.next_element()?;
                while s.next_element::<IgnoredAny>()?.is_some() {}
                Ok(PointPair(
                    match (a.and_then(|x| x.0), b.and_then(|x| x.0)) {
                        (Some(x), Some(y)) => Some([x, y]),
                        _ => None,
                    },
                ))
            }
            fn visit_f64<E: de::Error>(self, _v: f64) -> Result<PointPair, E> {
                Ok(PointPair(None))
            }
            fn visit_i64<E: de::Error>(self, _v: i64) -> Result<PointPair, E> {
                Ok(PointPair(None))
            }
            fn visit_u64<E: de::Error>(self, _v: u64) -> Result<PointPair, E> {
                Ok(PointPair(None))
            }
            fn visit_bool<E: de::Error>(self, _v: bool) -> Result<PointPair, E> {
                Ok(PointPair(None))
            }
            fn visit_str<E: de::Error>(self, _v: &str) -> Result<PointPair, E> {
                Ok(PointPair(None))
            }
            fn visit_string<E: de::Error>(self, _v: String) -> Result<PointPair, E> {
                Ok(PointPair(None))
            }
            fn visit_unit<E: de::Error>(self) -> Result<PointPair, E> {
                Ok(PointPair(None))
            }
            fn visit_none<E: de::Error>(self) -> Result<PointPair, E> {
                Ok(PointPair(None))
            }
            fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<PointPair, D2::Error> {
                PointPair::deserialize(d)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<PointPair, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(PointPair(None))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default)]
struct PtsRaw(Vec<[f64; 2]>);

impl<'de> Deserialize<'de> for PtsRaw {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = PtsRaw;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("任意 JSON 值")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<PtsRaw, A::Error> {
                let mut out = Vec::new();
                while let Some(p) = s.next_element::<PointPair>()? {
                    if let Some(v) = p.0 {
                        out.push(v);
                    }
                }
                Ok(PtsRaw(out))
            }
            fn visit_f64<E: de::Error>(self, _v: f64) -> Result<PtsRaw, E> {
                Ok(PtsRaw(Vec::new()))
            }
            fn visit_i64<E: de::Error>(self, _v: i64) -> Result<PtsRaw, E> {
                Ok(PtsRaw(Vec::new()))
            }
            fn visit_u64<E: de::Error>(self, _v: u64) -> Result<PtsRaw, E> {
                Ok(PtsRaw(Vec::new()))
            }
            fn visit_bool<E: de::Error>(self, _v: bool) -> Result<PtsRaw, E> {
                Ok(PtsRaw(Vec::new()))
            }
            fn visit_str<E: de::Error>(self, _v: &str) -> Result<PtsRaw, E> {
                Ok(PtsRaw(Vec::new()))
            }
            fn visit_string<E: de::Error>(self, _v: String) -> Result<PtsRaw, E> {
                Ok(PtsRaw(Vec::new()))
            }
            fn visit_unit<E: de::Error>(self) -> Result<PtsRaw, E> {
                Ok(PtsRaw(Vec::new()))
            }
            fn visit_none<E: de::Error>(self) -> Result<PtsRaw, E> {
                Ok(PtsRaw(Vec::new()))
            }
            fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<PtsRaw, D2::Error> {
                PtsRaw::deserialize(d)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<PtsRaw, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(PtsRaw(Vec::new()))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default)]
struct NumVec(Vec<f64>);

impl<'de> Deserialize<'de> for NumVec {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = NumVec;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("任意 JSON 值")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<NumVec, A::Error> {
                let mut out = Vec::new();
                while let Some(n) = s.next_element::<OptNum>()? {
                    if let Some(v) = n.0 {
                        out.push(v);
                    }
                }
                Ok(NumVec(out))
            }
            fn visit_f64<E: de::Error>(self, _v: f64) -> Result<NumVec, E> {
                Ok(NumVec(Vec::new()))
            }
            fn visit_i64<E: de::Error>(self, _v: i64) -> Result<NumVec, E> {
                Ok(NumVec(Vec::new()))
            }
            fn visit_u64<E: de::Error>(self, _v: u64) -> Result<NumVec, E> {
                Ok(NumVec(Vec::new()))
            }
            fn visit_bool<E: de::Error>(self, _v: bool) -> Result<NumVec, E> {
                Ok(NumVec(Vec::new()))
            }
            fn visit_str<E: de::Error>(self, _v: &str) -> Result<NumVec, E> {
                Ok(NumVec(Vec::new()))
            }
            fn visit_string<E: de::Error>(self, _v: String) -> Result<NumVec, E> {
                Ok(NumVec(Vec::new()))
            }
            fn visit_unit<E: de::Error>(self) -> Result<NumVec, E> {
                Ok(NumVec(Vec::new()))
            }
            fn visit_none<E: de::Error>(self) -> Result<NumVec, E> {
                Ok(NumVec(Vec::new()))
            }
            fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<NumVec, D2::Error> {
                NumVec::deserialize(d)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<NumVec, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(NumVec(Vec::new()))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default, Clone, Copy)]
struct HandleRaw(u64);

impl<'de> Deserialize<'de> for HandleRaw {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = HandleRaw;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("任意 JSON 值")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<HandleRaw, E> {
                Ok(HandleRaw(u64::from_str_radix(v.trim(), 16).unwrap_or(0)))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<HandleRaw, E> {
                Ok(HandleRaw(u64::from_str_radix(v.trim(), 16).unwrap_or(0)))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<HandleRaw, E> {
                Ok(HandleRaw(v))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<HandleRaw, E> {
                Ok(HandleRaw(if v >= 0 { v as u64 } else { 0 }))
            }
            fn visit_f64<E: de::Error>(self, _v: f64) -> Result<HandleRaw, E> {
                Ok(HandleRaw(0))
            }
            fn visit_bool<E: de::Error>(self, _v: bool) -> Result<HandleRaw, E> {
                Ok(HandleRaw(0))
            }
            fn visit_unit<E: de::Error>(self) -> Result<HandleRaw, E> {
                Ok(HandleRaw(0))
            }
            fn visit_none<E: de::Error>(self) -> Result<HandleRaw, E> {
                Ok(HandleRaw(0))
            }
            fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<HandleRaw, D2::Error> {
                HandleRaw::deserialize(d)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<HandleRaw, A::Error> {
                while s.next_element::<IgnoredAny>()?.is_some() {}
                Ok(HandleRaw(0))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<HandleRaw, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(HandleRaw(0))
            }
        }
        d.deserialize_any(V)
    }
}

/// MTEXT 附着点（1-9）→ (halign, valign) 编码（TEXT 口径：h 0 左/1 中/2 右，v 1 下/2 中/3 上）。
pub fn mtext_align(attach: u16) -> (u16, u16) {
    let a = if (1..=9).contains(&attach) { attach } else { 1 };
    let col = (a - 1) % 3; // 0 左 1 中 2 右
    let row = (a - 1) / 3; // 0 上 1 中 2 下
    let valign = match row {
        0 => 3,
        1 => 2,
        _ => 1,
    };
    (col, valign)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_minimal_scene() {
        let ndjson = r#"{"type":"meta","schema":1,"dwg":"AC1027","units":"mm","insunits":4,"extmin":[0,0],"extmax":[100,100]}
{"type":"entity","kind":"line","layer":0,"handle":"1A","p1":[0,0],"p2":[10,10]}
{"type":"end"}
"#;
        let s = parse_scene(ndjson).unwrap();
        assert_eq!(s.meta.dwg, "AC1027");
        assert_eq!(s.entities.len(), 1);
        assert_eq!(s.entities[0].handle, 0x1A);
        // 流式入口与字符串入口结果一致。
        let sr = parse_scene_reader(std::io::Cursor::new(ndjson.as_bytes())).unwrap();
        assert_eq!(sr.meta.dwg, s.meta.dwg);
        assert_eq!(sr.entities.len(), s.entities.len());
        assert_eq!(sr.entities[0].handle, s.entities[0].handle);
        let bad = parse_scene_reader(std::io::Cursor::new(
            b"{\"type\":\"meta\",\"schema\":1,\"dwg\":\"AC1027\",\"units\":\"mm\",\"insunits\":4,\"extmin\":[0,0],\"extmax\":[100,100]}\nnot-json\n".as_slice(),
        ));
        let err = bad.err().expect("坏行应报错");
        assert_eq!(err.line, 2);
        assert!(err.message.starts_with("不是合法 JSON："));
    }

    #[test]
    fn parses_entity_color_override() {
        let ndjson = r#"{"type":"meta","schema":1,"dwg":"AC1027","units":"mm","insunits":4,"extmin":[0,0],"extmax":[100,100]}
{"type":"entity","kind":"line","layer":0,"handle":"1A","color":[255,0,0],"p1":[0,0],"p2":[10,10]}
{"type":"stats","entities":1,"texts":0,"proxy_entities":2,"proxy_rendered":1,"tch_classes":["TCH_WALL"]}
{"type":"end"}
"#;
        let s = parse_scene(ndjson).unwrap();
        assert_eq!(s.entities[0].color, Some([255, 0, 0]));
        assert_eq!(s.stats.proxy_entities, 2);
        assert_eq!(s.stats.proxy_rendered, 1);
        assert_eq!(s.stats.tch_classes, vec!["TCH_WALL".to_string()]);
    }

    #[test]
    fn parses_entity_linetype_and_lineweight() {
        let ndjson = r#"{"type":"meta","schema":1,"dwg":"AC1027","units":"mm","insunits":4,"extmin":[0,0],"extmax":[100,100]}
{"type":"entity","kind":"line","layer":0,"handle":"1A","linetype":"DASHED","lineweight":50,"p1":[0,0],"p2":[10,10]}
{"type":"entity","kind":"line","layer":0,"handle":"1B","linetype":"BYLAYER","lineweight":-1,"p1":[0,0],"p2":[10,10]}
{"type":"end"}
"#;
        let s = parse_scene(ndjson).unwrap();
        assert_eq!(s.entities[0].linetype.as_deref(), Some("DASHED"));
        assert_eq!(s.entities[0].lineweight, Some(50.0));
        assert_eq!(s.entities[1].linetype, None);
        assert_eq!(s.entities[1].lineweight, None);
    }

    #[test]
    fn skips_unknown_entity_kind() {
        let ndjson = r#"{"type":"meta","schema":1,"dwg":"AC1027","units":"mm","insunits":4,"extmin":[0,0],"extmax":[100,100]}
{"type":"entity","kind":"line","layer":0,"handle":"1A","p1":[0,0],"p2":[10,10]}
{"type":"entity","kind":"xline","layer":0,"handle":"1B"}
{"type":"stats","entities":2,"serialized":1,"skipped":1,"texts":0}
{"type":"end"}
"#;
        let s = parse_scene(ndjson).unwrap();
        assert_eq!(s.entities.len(), 1);
        assert_eq!(s.stats.serialized, 1);
        assert_eq!(s.stats.skipped, 1);
    }

    #[test]
    fn parses_layout_entities() {
        let ndjson = r#"{"type":"meta","schema":1,"dwg":"AC1027","units":"mm","insunits":4,"extmin":[0,0],"extmax":[100,100]}
{"type":"entity","kind":"line","layer":0,"handle":"1A","p1":[0,0],"p2":[10,10]}
{"type":"layout","name":"Layout1","tab_order":1,"entities":[{"type":"entity","kind":"polyline","layer":0,"handle":"20","closed":true,"pts":[[0,0],[10,0],[10,10]]}]}
{"type":"end"}
"#;
        let s = parse_scene(ndjson).unwrap();
        assert_eq!(s.entities.len(), 1);
        assert_eq!(s.layouts.len(), 1);
        assert_eq!(s.layouts[0].name, "Layout1");
        assert_eq!(s.layouts[0].entities.len(), 1);
    }

    #[test]
    fn rejects_bad_schema() {
        let ndjson = r#"{"type":"meta","schema":2,"dwg":"AC1027"}"#;
        assert!(parse_scene(ndjson).is_err());
    }

    #[test]
    fn rejects_missing_meta() {
        let ndjson = r#"{"type":"entity","kind":"line","p1":[0,0],"p2":[1,1]}"#;
        assert!(parse_scene(ndjson).is_err());
    }

    #[test]
    fn parses_all_entity_kinds_and_texts() {
        let ndjson = r#"{"type":"meta","schema":1,"dwg":"AC1032","units":"mm","insunits":4,"extmin":[0,0],"extmax":[50,50]}
{"type":"layer","name":"0","color":[0,0,0],"linetype":"CONTINUOUS","lineweight":-3,"frozen":false,"locked":false,"plot":true,"handle":"54"}
{"type":"entity","kind":"circle","layer":0,"handle":"83","center":[50,50],"r":50}
{"type":"entity","kind":"arc","layer":0,"handle":"84","center":[0,0],"r":10,"a0":0,"a1":1.57}
{"type":"entity","kind":"polyline","layer":0,"handle":"85","closed":true,"pts":[[0,0],[1,0],[1,1]],"bulges":[0,0,0]}
{"type":"entity","kind":"ellipse","layer":0,"handle":"86","center":[1,2],"major":[5,0],"ratio":0.5,"a0":0,"a1":6.28}
{"type":"entity","kind":"point","layer":0,"handle":"87","at":[3,4]}
{"type":"entity","kind":"text","layer":0,"handle":"88","text":"平面图","at":[1,1],"h":300,"rot":0,"halign":0,"valign":0,"style":""}
{"type":"entity","kind":"mtext","layer":0,"handle":"89","text":"说明","at":[2,2],"h":100,"rot":0,"style":""}
{"type":"entity","kind":"spline","layer":0,"handle":"8A","closed":false,"degree":3,"pts":[[0,0],[1,1],[2,0]]}
{"type":"entity","kind":"insert","layer":0,"handle":"8B","block":"74","at":[5,5],"scale":[1,1],"rot":0}
{"type":"stats","entities":10,"texts":2,"by_kind":{},"by_layer":{}}
{"type":"end"}
"#;
        let s = parse_scene(ndjson).unwrap();
        assert_eq!(s.entities.len(), 9);
        assert_eq!(s.texts.len(), 2);
        assert_eq!(s.texts[0].text, "平面图");
    }

    #[test]
    fn parses_typed_shared_scale_and_tolerance() {
        let ndjson = r#"{"type":"meta","schema":1,"dwg":"AC1032","units":"mm","insunits":4,"extmin":[0,0],"extmax":[50,50]}
{"type":"entity","kind":"insert","layer":0,"handle":"A1","block":"B","at":[1,2],"scale":[2,3],"clip":[[0,0],[1,1],[2]]}
{"type":"entity","kind":"hatch","layer":0,"handle":"A2","scale":0.5,"pattern":"ANSI31","deflines":[{"angle":0.5,"pt0":[0,0],"offset":[0,1],"dashes":[1,-0.5]}],"loops":[[[0,0],[1,0],[1,1]]]}
{"type":"entity","kind":"line","layer":0,"handle":123,"color":[300,-1,20],"p1":[0,0],"p2":[1,1]}
{"type":"entity","kind":"future_kind","layer":0,"handle":"A4","whatever":{"x":[1,2,3]}}
{"type":"blockdef","handle":"B","entities":[{"kind":"line","handle":"B1","p1":[0,0],"p2":[1,0]},{"kind":"unknown","handle":"B2"}]}
{"type":"end"}
"#;
        let s = parse_scene(ndjson).unwrap();
        assert_eq!(s.entities.len(), 3);
        match &s.entities[0].kind {
            EntityKind::Insert { scale, clip, .. } => {
                assert_eq!(*scale, [2.0, 3.0]);
                assert_eq!(clip.len(), 2);
                assert_eq!(clip[0], [0.0, 0.0]);
                assert_eq!(clip[1], [1.0, 1.0]);
            }
            other => panic!("expected insert, got {other:?}"),
        }
        match &s.entities[1].kind {
            EntityKind::Hatch {
                scale,
                deflines,
                loops,
                ..
            } => {
                assert_eq!(*scale, 0.5);
                assert_eq!(deflines.len(), 1);
                assert_eq!(deflines[0].offset, [0.0, 1.0]);
                assert_eq!(deflines[0].dashes, vec![1.0, -0.5]);
                assert_eq!(loops.len(), 1);
                assert_eq!(loops[0].len(), 3);
            }
            other => panic!("expected hatch, got {other:?}"),
        }
        assert_eq!(s.entities[2].handle, 123);
        assert_eq!(s.entities[2].color, None);
        assert_eq!(s.blocks.get(&0xB).map(|b| b.len()), Some(1));
        let missing = parse_scene(r#"{"type":"meta","dwg":"x"}"#).unwrap_err();
        assert_eq!(missing.message, "meta 缺 schema 字段");
        let skipped = parse_scene(
            "{\"type\":\"meta\",\"schema\":1,\"dwg\":\"x\",\"units\":\"mm\",\"insunits\":4,\"extmin\":[0,0],\"extmax\":[1,1]}\n{\"type\":\"entity\",\"kind\":\"skipped_x\"}\n",
        )
        .unwrap_err();
        assert!(skipped.message.starts_with("不应出现在实体行的 kind"));
    }
}

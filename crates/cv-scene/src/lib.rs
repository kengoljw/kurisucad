//! cv-scene：NDJSON 场景解析与 schema 校验（DEV-DESIGN §5.4）。
//!
//! 侧车输出为 NDJSON，逐行解析为 cv-core 的 Scene。schema 升版即破坏性变更，
//! 本 crate 只认 schema=1，不匹配直接报错，不猜字段。

use cv_core::{Entity, EntityKind, Layout, Scene, Text};
use serde_json::Value;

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
    // 流式 NDJSON 解析：用 Deserializer 逐行迭代，避免每行 from_str 的额外分配
    let deserializer = serde_json::Deserializer::from_str(ndjson);
    parse_scene_values(deserializer.into_iter::<Value>())
}

/// 从流式读取器解析 NDJSON（不先把整个文件读成 String，降低峰值内存）。
pub fn parse_scene_reader<R: std::io::Read>(reader: R) -> Result<Scene, ParseError> {
    let deserializer = serde_json::Deserializer::from_reader(reader);
    parse_scene_values(deserializer.into_iter::<Value>())
}

fn parse_scene_values<I>(iter: I) -> Result<Scene, ParseError>
where
    I: Iterator<Item = Result<Value, serde_json::Error>>,
{
    let mut scene = Scene::default();
    let mut schema_seen: Option<u32> = None;

    for (i, v) in iter.enumerate() {
        let v = v.map_err(|e| ParseError {
            line: i + 1,
            message: format!("不是合法 JSON：{e}"),
        })?;

        let ty = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
        match ty {
            "meta" => {
                let schema = v
                    .get("schema")
                    .and_then(|s| s.as_u64())
                    .ok_or(ParseError {
                        line: i + 1,
                        message: "meta 缺 schema 字段".into(),
                    })? as u32;
                schema_seen = Some(schema);
                if schema != SCHEMA_VERSION {
                    return Err(ParseError {
                        line: i + 1,
                        message: format!(
                            "不支持的 schema 版本 {schema}，本程序只认 {SCHEMA_VERSION}"
                        ),
                    });
                }
                scene.meta = serde_json::from_value(v).map_err(|e| ParseError {
                    line: i + 1,
                    message: format!("meta 字段解析失败：{e}"),
                })?;
            }
            "layer" => {
                let l = serde_json::from_value(v).map_err(|e| ParseError {
                    line: i + 1,
                    message: format!("layer 解析失败：{e}"),
                })?;
                scene.layers.push(l);
            }
            "entity" => {
                let e = match parse_entity(&v) {
                    Ok(e) => e,
                    // 未知实体 kind：侧车升级新增类型时，旧版主程序跳过该行而不拒绝整张图
                    Err(message) if message.starts_with("不支持的实体 kind") => continue,
                    Err(message) => {
                        return Err(ParseError {
                            line: i + 1,
                            message,
                        })
                    }
                };
                if let EntityKind::Text(ref t) = e.kind {
                    scene.texts.push(t.clone());
                } else if let EntityKind::MText {
                    ref text, at, h, rot, attach,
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
            "sheet" => {
                let s = serde_json::from_value(v).map_err(|e| ParseError {
                    line: i + 1,
                    message: format!("sheet 解析失败：{e}"),
                })?;
                scene.sheets.push(s);
            }
            "stats" => {
                scene.stats = serde_json::from_value(v).map_err(|e| ParseError {
                    line: i + 1,
                    message: format!("stats 解析失败：{e}"),
                })?;
            }
            "blockdef" => {
                let handle = parse_handle(&v);
                let mut list = Vec::new();
                if let Some(arr) = v.get("entities").and_then(|x| x.as_array()) {
                    for row in arr {
                        if let Ok(e) = parse_entity(row) {
                            list.push(e);
                        }
                    }
                }
                scene.blocks.insert(handle, list);
            }
            "layout" => {
                let name = v
                    .get("name")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                let tab_order = v.get("tab_order").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                let mut entities = Vec::new();
                if let Some(arr) = v.get("entities").and_then(|x| x.as_array()) {
                    for row in arr {
                        if let Ok(e) = parse_entity(row) {
                            entities.push(e);
                        }
                    }
                }
                scene.layouts.push(Layout {
                    name,
                    tab_order,
                    entities,
                });
            }
            "end" => break,
            _ => {
                // 未知类型行：向前兼容容忍，跳过。
            }
        }
    }

    match schema_seen {
        None => Err(ParseError {
            line: 0,
            message: "缺少 meta 行".into(),
        }),
        Some(_) => Ok(scene),
    }
}

fn parse_handle(v: &Value) -> u64 {
    match v.get("handle") {
        Some(Value::String(s)) => u64::from_str_radix(s.trim(), 16).unwrap_or(0),
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        _ => 0,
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

fn parse_entity(v: &Value) -> Result<Entity, String> {
    let handle = parse_handle(v);
    let layer = v.get("layer").and_then(|l| l.as_u64()).unwrap_or(0) as u16;
    let kind = v.get("kind").and_then(|k| k.as_str()).unwrap_or("");

    let kind = match kind {
        "line" => EntityKind::Line {
            p1: arr2(v, "p1")?,
            p2: arr2(v, "p2")?,
        },
        "polyline" => EntityKind::Polyline {
            closed: v.get("closed").and_then(|c| c.as_bool()).unwrap_or(false),
            pts: v.get("pts").map(pts).unwrap_or_default(),
            bulges: v.get("bulges").map(nums).unwrap_or_default(),
        },
        "arc" => EntityKind::Arc {
            center: arr2(v, "center")?,
            r: v.get("r").and_then(|x| x.as_f64()).unwrap_or(0.0),
            a0: v.get("a0").and_then(|x| x.as_f64()).unwrap_or(0.0),
            a1: v.get("a1").and_then(|x| x.as_f64()).unwrap_or(0.0),
        },
        "circle" => EntityKind::Circle {
            center: arr2(v, "center")?,
            r: v.get("r").and_then(|x| x.as_f64()).unwrap_or(0.0),
        },
        "ellipse" => EntityKind::Ellipse {
            center: arr2(v, "center")?,
            major: arr2(v, "major").unwrap_or([1.0, 0.0]),
            ratio: v.get("ratio").and_then(|x| x.as_f64()).unwrap_or(1.0),
            a0: v.get("a0").and_then(|x| x.as_f64()).unwrap_or(0.0),
            a1: v.get("a1").and_then(|x| x.as_f64()).unwrap_or(0.0),
        },
        "point" => EntityKind::Point {
            at: arr2(v, "at").unwrap_or([0.0, 0.0]),
        },
        "text" => EntityKind::Text(parse_text(v, layer, handle)),
        "mtext" => EntityKind::MText {
            text: v
                .get("text")
                .and_then(|t| t.as_str())
                .unwrap_or("")
                .to_string(),
            at: arr2(v, "at").unwrap_or([0.0, 0.0]),
            h: v
                .get("h")
                .or(v.get("height"))
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0),
            rot: v.get("rot").and_then(|x| x.as_f64()).unwrap_or(0.0),
            attach: v.get("attach").and_then(|x| x.as_u64()).unwrap_or(1) as u16,
        },
        "spline" => EntityKind::Spline {
            closed: v.get("closed").and_then(|c| c.as_bool()).unwrap_or(false),
            pts: v.get("pts").map(pts).unwrap_or_default(),
        },
        "insert" => {
            let mut attribs = Vec::new();
            if let Some(arr) = v.get("attribs").and_then(|x| x.as_array()) {
                for row in arr {
                    if let Ok(ae) = parse_entity(row) {
                        attribs.push(ae);
                    }
                }
            }
            EntityKind::Insert {
                block: v
                    .get("block")
                    .and_then(|b| b.as_str())
                    .unwrap_or("")
                    .to_string(),
                at: arr2(v, "at").unwrap_or([0.0, 0.0]),
                scale: arr2(v, "scale").unwrap_or([1.0, 1.0]),
                rot: v.get("rot").and_then(|x| x.as_f64()).unwrap_or(0.0),
                attribs,
                clip: v
                    .get("clip")
                    .and_then(|c| c.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|p| {
                                let a = p.as_array()?;
                                if a.len() >= 2 {
                                    Some([
                                        a[0].as_f64()?,
                                        a[1].as_f64()?,
                                    ])
                                } else {
                                    None
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            }
        }
        "viewport" => EntityKind::Viewport {
            center: arr2(v, "center").unwrap_or([0.0, 0.0]),
            width: v.get("width").and_then(|x| x.as_f64()).unwrap_or(0.0),
            height: v.get("height").and_then(|x| x.as_f64()).unwrap_or(0.0),
            view_ctr: arr2(v, "view_ctr").unwrap_or([0.0, 0.0]),
            view_size: v.get("view_size").and_then(|x| x.as_f64()).unwrap_or(0.0),
            twist: v.get("twist").and_then(|x| x.as_f64()).unwrap_or(0.0),
        },
        "solid" => EntityKind::Solid {
            pts: v.get("pts").map(pts).unwrap_or_default(),
        },
        "hatch" => EntityKind::Hatch {
            solid: v.get("solid").and_then(|x| x.as_bool()).unwrap_or(false),
            pattern: v
                .get("pattern")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            angle: v.get("angle").and_then(|x| x.as_f64()).unwrap_or(0.0),
            scale: v
                .get("scale")
                .and_then(|x| x.as_f64())
                .filter(|s| s.is_finite() && *s != 0.0)
                .unwrap_or(1.0),
            deflines: v
                .get("deflines")
                .and_then(|x| x.as_array())
                .map(|arr| {
                    arr.iter()
                        .map(|d| cv_core::HatchDefLine {
                            angle: d.get("angle").and_then(|x| x.as_f64()).unwrap_or(0.0),
                            pt0: arr2(d, "pt0").unwrap_or([0.0, 0.0]),
                            offset: arr2(d, "offset").unwrap_or([0.0, 0.0]),
                            dashes: d
                                .get("dashes")
                                .and_then(|x| x.as_array())
                                .map(|a| a.iter().filter_map(|v| v.as_f64()).collect())
                                .unwrap_or_default(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            loops: v
                .get("loops")
                .and_then(|x| x.as_array())
                .map(|arr| arr.iter().map(pts).collect())
                .unwrap_or_default(),
        },
        small if small.starts_with("skipped_") => {
            return Err(format!("不应出现在实体行的 kind：{small}"));
        }
        _ => return Err(format!("不支持的实体 kind：{kind}")),
    };

    let color = v
        .get("color")
        .and_then(|c| c.as_array())
        .and_then(|a| {
            if a.len() >= 3 {
                Some([
                    a[0].as_u64()?.min(255) as u8,
                    a[1].as_u64()?.min(255) as u8,
                    a[2].as_u64()?.min(255) as u8,
                ])
            } else {
                None
            }
        });
    let linetype = v
        .get("linetype")
        .and_then(|x| x.as_str())
        .map(|s| s.trim())
        .filter(|s| {
            !s.is_empty()
                && !s.eq_ignore_ascii_case("BYLAYER")
                && !s.eq_ignore_ascii_case("BYBLOCK")
        })
        .map(String::from);
    let lineweight = v
        .get("lineweight")
        .and_then(|x| x.as_f64())
        .map(|x| x as f32)
        .filter(|x| *x > 0.0);
    Ok(Entity {
        handle,
        layer,
        color,
        linetype,
        lineweight,
        kind,
    })
}

fn parse_text(v: &Value, layer: u16, handle: u64) -> Text {
    Text {
        handle,
        layer,
        text: v
            .get("text")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string(),
        at: arr2(v, "at").unwrap_or([0.0, 0.0]),
        height: v
            .get("h")
            .or(v.get("height"))
            .and_then(|x| x.as_f64())
            .unwrap_or(0.0),
        rotation: v.get("rot").and_then(|x| x.as_f64()).unwrap_or(0.0),
        halign: v.get("halign").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
        valign: v.get("valign").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
        style: v
            .get("style")
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string(),
    }
}

fn arr2(v: &Value, key: &str) -> Result<[f64; 2], String> {
    let a = v
        .get(key)
        .and_then(|x| x.as_array())
        .ok_or(format!("缺 {key} 数组"))?;
    if a.len() < 2 {
        return Err(format!("{key} 数组长度不足"));
    }
    let x = a[0].as_f64().unwrap_or(0.0);
    let y = a[1].as_f64().unwrap_or(0.0);
    Ok([x, y])
}

fn pts(v: &Value) -> Vec<[f64; 2]> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| p.as_array())
                .filter_map(|p| Some([p.first()?.as_f64()?, p.get(1)?.as_f64()?]))
                .collect()
        })
        .unwrap_or_default()
}

fn nums(v: &Value) -> Vec<f64> {
    v.as_array()
        .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
        .unwrap_or_default()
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
}

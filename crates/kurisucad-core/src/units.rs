//! 图纸单位与 INSUNITS 换算（预留）。

/// AutoCAD INSUNITS 常见值 → 每单位毫米数。
pub fn insunits_to_mm(insunits: u32) -> Option<f64> {
    match insunits {
        0 => Some(1.0),           // 单位无
        1 => Some(25.4),          // 英寸
        2 => Some(304.8),         // 英尺
        4 => Some(1.0),           // 毫米
        5 => Some(10.0),          // 厘米
        6 => Some(1000.0),        // 米
        7 => Some(1000.0),        // 千米
        8 => Some(25.4 / 1000.0), // 密耳
        _ => None,
    }
}

//! cv-search：文本索引与命中高亮（DEV-DESIGN §5.7 查找）。

use cv_core::Text;

/// 一次查找的命中结果。
#[derive(Debug, Clone)]
pub struct Hit {
    /// 命中的 Text 在场景 texts 里的下标。
    pub text_index: usize,
    /// 匹配到的子串在文本内的字节区间。
    pub byte_range: (usize, usize),
}

/// 在全部文本中查找（大小写不敏感），返回命中列表。
pub fn search(texts: &[Text], query: &str) -> Vec<Hit> {
    if query.is_empty() {
        return Vec::new();
    }
    let lower = query.to_lowercase();
    let mut hits = Vec::new();
    for (i, t) in texts.iter().enumerate() {
        let hay = t.text.to_lowercase();
        let mut from = 0;
        while let Some(rel) = hay[from..].find(&lower) {
            let start = from + rel;
            hits.push(Hit { text_index: i, byte_range: (start, start + lower.len()) });
            from = start + lower.len().max(1);
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn txt(s: &str) -> Text {
        Text {
            handle: 0,
            layer: 0,
            text: s.to_string(),
            at: [0.0, 0.0],
            height: 1.0,
            rotation: 0.0,
            halign: 0,
            valign: 0,
            style: String::new(),
        }
    }

    #[test]
    fn finds_case_insensitive() {
        let texts = vec![txt("一层平面图"), txt("平面"), txt("剖面")];
        let hits = search(&texts, "平面");
        assert_eq!(hits.len(), 2);
    }
}

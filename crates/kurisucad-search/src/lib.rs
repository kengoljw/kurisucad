//! kurisucad-search：文本索引与命中高亮（DEV-DESIGN §5.7 查找）。

use kurisucad_core::Text;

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
    search_iter(texts.iter(), query)
}

/// 与 `search` 相同，但接收文本引用迭代器，避免调用方为了搜索克隆整份文字。
pub fn search_iter<'a>(texts: impl Iterator<Item = &'a Text>, query: &str) -> Vec<Hit> {
    if query.is_empty() {
        return Vec::new();
    }
    let lower = query.to_lowercase();
    let mut hits = Vec::new();
    for (i, t) in texts.enumerate() {
        // 逐字符小写并记录「原文字节起点 → 小写字节起点」映射，
        // 使命中区间落在原文字符边界上（如 "İ" 小写后会变两个字符）。
        let mut hay = String::new();
        let mut map: Vec<(usize, usize)> = Vec::new();
        for (orig, ch) in t.text.char_indices() {
            map.push((orig, hay.len()));
            hay.extend(ch.to_lowercase());
        }
        map.push((t.text.len(), hay.len()));
        let mut from = 0;
        while let Some(rel) = hay[from..].find(&lower) {
            let ls = from + rel;
            let le = ls + lower.len();
            let orig_start = map
                .iter()
                .rev()
                .find(|(_, lo)| *lo <= ls)
                .map(|(o, _)| *o)
                .unwrap_or(0);
            let orig_end = map
                .iter()
                .find(|(_, lo)| *lo >= le)
                .map(|(o, _)| *o)
                .unwrap_or(t.text.len());
            hits.push(Hit {
                text_index: i,
                byte_range: (orig_start, orig_end),
            });
            from = le.max(ls + 1);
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

    #[test]
    fn byte_range_is_on_original_char_boundary() {
        // "İ" 小写后变成两个字符，但偏移应落回原文
        let texts = vec![txt("İstanbul PLAN")];
        let hits = search(&texts, "plan");
        assert_eq!(hits.len(), 1);
        let (a, b) = hits[0].byte_range;
        assert!(texts[0].text.is_char_boundary(a) && texts[0].text.is_char_boundary(b));
        assert_eq!(&texts[0].text[a..b], "PLAN");
    }
}

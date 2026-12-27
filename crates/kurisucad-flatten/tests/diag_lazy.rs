//! 临时诊断：检查真实样本的展平模式与拾取覆盖（K1 / t3）。
//! 跑法：K1_NDJSON=/tmp/k1.ndjson cargo test -p kurisucad-flatten --test diag_lazy -- --nocapture
//!
//! 样本缺失时跳过（不报错）：CI 上没有本机 %TEMP% 里的诊断样本，这里不能当作回归门限。

use kurisucad_core::Scene;

fn load(path: &str) -> Option<Scene> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("未查：{path}（{e}）→ 跳过诊断");
            return None;
        }
    };
    Some(kurisucad_scene::parse_scene(&text).unwrap())
}

#[test]
fn diag_t3() {
    let p = std::env::var("T3_NDJSON").unwrap_or_else(|_| {
        let tmp = std::env::var("TEMP").unwrap_or_else(|_| "C:/Windows/Temp".into());
        format!("{}/t3.ndjson", tmp.replace('\\', "/"))
    });
    let scene = match load(&p) {
        Some(s) => s,
        None => return,
    };
    let flat = kurisucad_flatten::flatten(&scene);
    eprintln!(
        "polylines={} texts={} points={} fills={} lazy={:?} deduped={}",
        flat.polylines.len(),
        flat.texts.len(),
        flat.points.len(),
        flat.fills.len(),
        flat.lazy
            .as_ref()
            .map(|l| (l.estimated_prims, l.local_cache.borrow().len())),
        flat.deduped_inserts,
    );
}

#[test]
fn diag_k1() {
    let p = std::env::var("K1_NDJSON").unwrap_or_else(|_| {
        // git-bash /tmp 在 Windows 上是 %TEMP%，测试里兜底找真实路径
        let tmp = std::env::var("TEMP").unwrap_or_else(|_| "C:/Windows/Temp".into());
        format!("{}/k1.ndjson", tmp.replace('\\', "/"))
    });
    let scene = match load(&p) {
        Some(s) => s,
        None => return,
    };
    let flat = kurisucad_flatten::flatten(&scene);
    eprintln!(
        "polylines={} texts={} points={} fills={} lazy={:?} deduped={}",
        flat.polylines.len(),
        flat.texts.len(),
        flat.points.len(),
        flat.fills.len(),
        flat.lazy
            .as_ref()
            .map(|l| (l.estimated_prims, l.local_cache.borrow().len())),
        flat.deduped_inserts,
    );
    // 统计每个 polyline 的 bbox 面积分布，找出"选不中"的可疑项：
    // bbox 为 NaN / 退化 / 极大。
    let mut nan = 0;
    let mut degenerate = 0;
    let mut huge = 0;
    for pl in &flat.polylines {
        let b = pl.bbox;
        if !b.iter().all(|v| v.is_finite()) {
            nan += 1;
        } else if (b[2] - b[0]).abs() < 1e-12 && (b[3] - b[1]).abs() < 1e-12 {
            degenerate += 1;
        } else if (b[2] - b[0]).abs() > 1e12 || (b[3] - b[1]).abs() > 1e12 {
            huge += 1;
        }
    }
    eprintln!("bbox: nan={nan} degenerate={degenerate} huge={huge}");
    // 抽样：前 5 条 polyline 的 pts 数与 bbox
    for (i, pl) in flat.polylines.iter().take(5).enumerate() {
        eprintln!("pl[{i}] pts={} bbox={:?}", pl.pts.len(), pl.bbox);
    }
}

//! 生成 K1K1 类大图夹具（场景 NDJSON），用于 C-R1 大图不冻结自动验收。
//!
//! 用法：`cargo run --release -p kurisucad-scene --example gen_large_scene -- <out.ndjson>`
//! 默认：600×400 网格上的 240,000 条线 + 80,000 条文字（共 32 万实体，800m×600m）。

use std::io::{BufWriter, Write};

fn main() {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "large_scene.ndjson".into());
    let cols: usize = std::env::var("KURISU_FIXTURE_COLS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(600);
    let rows: usize = std::env::var("KURISU_FIXTURE_ROWS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(400);

    let w = 800_000.0_f64;
    let h = 600_000.0_f64;
    let cw = w / cols as f64;
    let ch = h / rows as f64;

    let file = std::fs::File::create(&out).expect("创建夹具文件失败");
    let mut wtr = BufWriter::with_capacity(1 << 20, file);
    writeln!(
        wtr,
        "{{\"type\":\"meta\",\"schema\":1,\"dwg\":\"AC1027\",\"units\":\"mm\",\"insunits\":4,\"extmin\":[0,0],\"extmax\":[{w},{h}]}}"
    )
    .unwrap();
    writeln!(
        wtr,
        "{{\"type\":\"layer\",\"name\":\"0\",\"color\":[220,220,220],\"linetype\":\"CONTINUOUS\",\"lineweight\":-3.0,\"frozen\":false,\"off\":false,\"locked\":false,\"plot\":true,\"handle\":\"1\"}}"
    )
    .unwrap();
    writeln!(wtr, "{{\"type\":\"layer\",\"name\":\"标注\",\"color\":[80,140,220],\"linetype\":\"CONTINUOUS\",\"lineweight\":-3.0,\"frozen\":false,\"off\":false,\"locked\":false,\"plot\":true,\"handle\":\"2\"}}").unwrap();

    let mut n: u64 = 0x100;
    for r in 0..rows {
        for c in 0..cols {
            let x0 = c as f64 * cw + cw * 0.1;
            let y0 = r as f64 * ch + ch * 0.1;
            let x1 = x0 + cw * 0.8;
            let y1 = y0 + ch * 0.8;
            n += 1;
            writeln!(
                wtr,
                "{{\"type\":\"entity\",\"kind\":\"line\",\"layer\":0,\"handle\":\"{n:X}\",\"p1\":[{x0:.2},{y0:.2}],\"p2\":[{x1:.2},{y1:.2}]}}"
            )
            .unwrap();
            if (c + r * 3) % 3 == 0 {
                let tx = c as f64 * cw + cw * 0.3;
                let ty = r as f64 * ch + ch * 0.5;
                n += 1;
                writeln!(
                    wtr,
                    "{{\"type\":\"entity\",\"kind\":\"text\",\"layer\":1,\"handle\":\"{n:X}\",\"text\":\"P{}-{}\",\"at\":[{tx:.2},{ty:.2}],\"h\":300,\"rot\":0,\"halign\":0,\"valign\":0,\"style\":\"\"}}",
                    r, c
                )
                .unwrap();
            }
        }
    }
    writeln!(
        wtr,
        "{{\"type\":\"stats\",\"entities\":{},\"texts\":{},\"serialized\":{}}}",
        cols * rows + (cols * rows / 3),
        cols * rows / 3,
        cols * rows + (cols * rows / 3)
    )
    .unwrap();
    writeln!(wtr, "{{\"type\":\"end\"}}").unwrap();
    wtr.flush().unwrap();
    let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    println!(
        "已生成 {out}: {}x{} 格，{} 实体，{:.1} MB",
        cols,
        rows,
        cols * rows + cols * rows / 3,
        size as f64 / 1048576.0
    );
}

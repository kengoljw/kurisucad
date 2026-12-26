//! 当前视图 / 窗口选择 PDF 导出：标准图幅、标准比例尺预设与适配辅助计算。
//!
//! 图纸单位按毫米假设（与 go-cad PDF 输出口径一致）；比例尺 1:N 表示
//! 图纸 1 mm 对应世界 N 单位。窗口导出时页面中心对齐窗口中心，固定比例
//! 下窗口超出图幅会在对话框里明确提示并禁用导出；自动比例则等比适配图幅。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ViewPdfScope {
    CurrentView,
    Window,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PaperPreset {
    pub name: &'static str,
    /// 长边 mm
    pub long_mm: f32,
    /// 短边 mm
    pub short_mm: f32,
}

/// ISO 216 A 系标准图幅（长边 × 短边，mm）。
pub(crate) const PAPERS: &[PaperPreset] = &[
    PaperPreset {
        name: "A0",
        long_mm: 1189.0,
        short_mm: 841.0,
    },
    PaperPreset {
        name: "A1",
        long_mm: 841.0,
        short_mm: 594.0,
    },
    PaperPreset {
        name: "A2",
        long_mm: 594.0,
        short_mm: 420.0,
    },
    PaperPreset {
        name: "A3",
        long_mm: 420.0,
        short_mm: 297.0,
    },
    PaperPreset {
        name: "A4",
        long_mm: 297.0,
        short_mm: 210.0,
    },
];

/// 工程制图常用标准比例尺分母（1:N）。
pub(crate) const STANDARD_SCALES: &[f64] = &[
    1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 30.0, 50.0, 75.0, 100.0, 150.0, 200.0, 250.0, 300.0, 500.0,
    1000.0, 2000.0, 5000.0,
];

pub(crate) fn paper_dims_mm(idx: usize, landscape: bool) -> (f32, f32) {
    let p = PAPERS.get(idx).copied().unwrap_or(PAPERS[3]);
    if landscape {
        (p.long_mm, p.short_mm)
    } else {
        (p.short_mm, p.long_mm)
    }
}

pub(crate) fn paper_label(idx: usize, landscape: bool) -> String {
    let p = PAPERS.get(idx).copied().unwrap_or(PAPERS[3]);
    let (w, h) = paper_dims_mm(idx, landscape);
    format!(
        "{} {}（{:.0} × {:.0} mm）",
        p.name,
        if landscape { "横向" } else { "纵向" },
        w,
        h
    )
}

pub(crate) fn scale_label(denom: f64) -> String {
    let r = denom.round();
    if (denom - r).abs() < 1e-6 {
        format!("1:{r:.0}")
    } else {
        let s = format!("{denom:.3}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        format!("1:{s}")
    }
}

pub(crate) fn fmt_units(v: f64) -> String {
    if (v - v.round()).abs() < 0.0005 {
        format!("{v:.0}")
    } else if v.abs() >= 1000.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FitInfo {
    pub paper_w_mm: f32,
    pub paper_h_mm: f32,
    /// 生效比例尺分母（自动时为折算值，含 2% 边距）
    pub effective_denom: f64,
    /// 窗口按该比例尺在图纸上的输出尺寸（mm）
    pub need_w_mm: f64,
    pub need_h_mm: f64,
    pub fits: bool,
}

/// 计算窗口在指定图幅/比例尺下的出图信息。
pub(crate) fn fit_info(
    win_w: f64,
    win_h: f64,
    paper_w_mm: f32,
    paper_h_mm: f32,
    scale_auto: bool,
    denom: f64,
) -> FitInfo {
    let pw = paper_w_mm as f64;
    let ph = paper_h_mm as f64;
    let (eff, fits, need_w, need_h) = if scale_auto {
        let ratio = (win_w.max(0.0) / pw.max(1e-6))
            .max(win_h.max(0.0) / ph.max(1e-6))
            .max(1e-6);
        // 与侧车自动适配口径一致：限制边占图幅 98%
        let eff = ratio / 0.98;
        (eff, true, win_w / eff, win_h / eff)
    } else {
        let d = denom.max(1e-6);
        let nw = win_w / d;
        let nh = win_h / d;
        let fits = nw <= pw + 1e-6 && nh <= ph + 1e-6;
        (d, fits, nw, nh)
    };
    FitInfo {
        paper_w_mm,
        paper_h_mm,
        effective_denom: eff,
        need_w_mm: need_w,
        need_h_mm: need_h,
        fits,
    }
}

/// 自动推荐组合：在所有标准图幅（横/纵）与标准比例尺中，选出能放下窗口
/// 且纸张面积最小的组合（同面积下优先更大比例尺，再优先与窗口同向）。
/// 若标准比例尺都放不下，回退 A0 自动适配。
pub(crate) fn recommend_fit(win_w: f64, win_h: f64) -> (usize, bool, Option<f64>) {
    let win_w = win_w.max(1e-6);
    let win_h = win_h.max(1e-6);
    let prefer_landscape = win_w >= win_h;
    // (纸张面积, 比例尺分母, 方向惩罚, 纸张下标, 是否横向)
    let mut best: Option<(f64, f64, f64, usize, bool)> = None;
    for (pi, _) in PAPERS.iter().enumerate() {
        for landscape in [true, false] {
            let (pw, ph) = paper_dims_mm(pi, landscape);
            let area = pw as f64 * ph as f64;
            for &d in STANDARD_SCALES {
                if win_w / d <= pw as f64 + 1e-6 && win_h / d <= ph as f64 + 1e-6 {
                    let penalty = if landscape == prefer_landscape {
                        0.0
                    } else {
                        0.5
                    };
                    let better = match best {
                        None => true,
                        Some((ba, bd, bp, _, _)) => {
                            area < ba - 1e-6
                                || ((area - ba).abs() <= 1e-6
                                    && (d < bd - 1e-6 || ((d - bd).abs() <= 1e-6 && penalty < bp)))
                        }
                    };
                    if better {
                        best = Some((area, d, penalty, pi, landscape));
                    }
                }
            }
        }
    }
    if let Some((_, d, _, pi, landscape)) = best {
        (pi, landscape, Some(d))
    } else {
        (0, true, None)
    }
}

/// 当前视图屏幕世界窗口换算（用于辅助显示与"使用当前视图范围"）。
pub(crate) fn view_world_box(
    center: [f64; 2],
    scale: f64,
    w_px: f32,
    h_px: f32,
) -> Option<[f64; 4]> {
    if !(scale > 0.0) || !scale.is_finite() || w_px <= 1.0 || h_px <= 1.0 {
        return None;
    }
    let hw = w_px as f64 / scale / 2.0;
    let hh = h_px as f64 / scale / 2.0;
    Some([
        center[0] - hw,
        center[1] - hh,
        center[0] + hw,
        center[1] + hh,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_and_scale_labels() {
        assert_eq!(paper_dims_mm(3, true), (420.0, 297.0));
        assert_eq!(paper_dims_mm(3, false), (297.0, 420.0));
        assert_eq!(scale_label(100.0), "1:100");
        assert_eq!(scale_label(2.5), "1:2.5");
    }

    #[test]
    fn fit_checks_overflow_at_fixed_scale() {
        // 42000 × 29700 单位在 1:100 下正好 420×297 mm（A3 横向）
        let ok = fit_info(42000.0, 29700.0, 420.0, 297.0, false, 100.0);
        assert!(ok.fits);
        assert!((ok.need_w_mm - 420.0).abs() < 1e-6);
        let no = fit_info(50000.0, 30000.0, 420.0, 297.0, false, 100.0);
        assert!(!no.fits);
        // 自动适配永不溢出
        let auto = fit_info(50000.0, 30000.0, 420.0, 297.0, true, 100.0);
        assert!(auto.fits);
        assert!(auto.need_w_mm <= 420.0 + 1e-6);
    }

    #[test]
    fn recommend_prefers_compact_sheet_and_exact_scale() {
        // 42000 × 29700 单位可放入 A4 横向 1:150（280×198mm），
        // 比 A3 1:100 更省纸，应优先推荐小图幅
        let (pi, landscape, denom) = recommend_fit(42000.0, 29700.0);
        assert_eq!(PAPERS[pi].name, "A4");
        assert!(landscape);
        assert_eq!(denom, Some(150.0));
        // 420×297mm 的窗口可缩小到 A4 1:2（210×148.5mm）装上，优先小图幅
        let (pi, landscape, denom) = recommend_fit(420.0, 297.0);
        assert_eq!(PAPERS[pi].name, "A4");
        assert!(landscape);
        assert_eq!(denom, Some(2.0));
        // 极端大窗口回退 A0 自动适配
        let (pi, _, denom) = recommend_fit(1.0e9, 1.0e9);
        assert_eq!(PAPERS[pi].name, "A0");
        assert_eq!(denom, None);
    }
}

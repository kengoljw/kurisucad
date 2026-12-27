//! `kurisucad-skp` 单测：变换矩阵、单位换算、投影，以及用 openskp 构造器
//! 造的真实 `.skp` 端到端转换。

use crate::transform::{fold_scale, multiply, to13, transform_point, IDENTITY};
use crate::unit::{Projection, INCH_TO_MM};
use std::f64::consts::PI;

#[test]
fn transform_identity() {
    let p = transform_point(&IDENTITY, [1.0, 2.0, 3.0]);
    assert_eq!(p, [1.0, 2.0, 3.0]);
}

#[test]
fn transform_translation_and_scale_fold() {
    let mut m = IDENTITY;
    m[9] = 5.0;
    m[12] = 2.0;
    let p = transform_point(&m, [1.0, 0.0, 0.0]);
    assert!((p[0] - 12.0).abs() < 1e-9);
}

#[test]
fn multiply_nests_translations() {
    let mut a = IDENTITY;
    a[9] = 10.0;
    let mut b = IDENTITY;
    b[9] = 1.0;
    let c = multiply(&a, &b);
    let p = transform_point(&c, [0.0, 0.0, 0.0]);
    assert_eq!(p, [11.0, 0.0, 0.0]);
}

#[test]
fn to13_empty_is_identity() {
    assert_eq!(to13(&[]), IDENTITY);
}

#[test]
fn fold_scale_identity_unchanged() {
    assert_eq!(fold_scale(&IDENTITY), IDENTITY);
}

#[test]
fn projection_top_front_side() {
    assert_eq!(Projection::Top.project([1.0, 2.0, 3.0]), [1.0, 2.0]);
    assert_eq!(Projection::Front.project([1.0, 2.0, 3.0]), [1.0, 3.0]);
    assert_eq!(Projection::Side.project([1.0, 2.0, 3.0]), [2.0, 3.0]);
}

#[test]
fn inch_to_mm_constant() {
    assert!((INCH_TO_MM - 25.4).abs() < 1e-9);
}

#[test]
fn rotation_90_about_z() {
    let c = PI / 2.0;
    let (s, co) = (c.sin(), c.cos());
    let m = [
        co, -s, 0.0, //
        s, co, 0.0, //
        0.0, 0.0, 1.0, //
        0.0, 0.0, 0.0, 1.0,
    ];
    let p = transform_point(&m, [1.0, 0.0, 0.0]);
    assert!(p[0].abs() < 1e-9);
    assert!((p[1] - 1.0).abs() < 1e-9);
}

// ── 端到端：用 openskp 构造器造 .skp 再转换 ──────────────────────

/// 唯一临时文件名（测试并行跑，避免写同一个文件互相覆盖）。
fn unique_path(tag: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join("kurisucad-skp-test");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(format!("{tag}-{}-{n}.skp", std::process::id()))
}

/// 写临时 .skp 并转换，返回 Scene。
fn build_and_convert(build: impl FnOnce(&mut openskp::SkpBuilder)) -> kurisucad_core::Scene {
    let mut b = openskp::create();
    build(&mut b);
    let bytes = b.to_bytes().expect("to_bytes");
    let path = unique_path("basic");
    std::fs::write(&path, &bytes).unwrap();
    crate::skp_to_scene(&path, &Default::default()).expect("convert")
}

#[test]
fn end_to_end_polyline_circle_arc() {
    use openskp::create::{ArcOptions, CircleOptions, PolylineOptions};

    let scene = build_and_convert(|b| {
        b.add_layer("Walls", &Default::default()).unwrap();
        b.add_polyline(
            &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]],
            &PolylineOptions::default(),
        )
        .unwrap();
        b.add_circle(
            [5.0, 5.0, 0.0],
            [0.0, 0.0, 1.0],
            2.0,
            &CircleOptions::default(),
        )
        .unwrap();
        b.add_arc(
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            1.0,
            0.0,
            PI / 2.0,
            &ArcOptions::default(),
        )
        .unwrap();
    });

    assert!(scene.stats.entities > 0, "应有实体");
    assert!(!scene.layers.is_empty());
    // 10 英寸 = 254 mm，包围盒宽度应 > 0
    assert!(scene.meta.extmax[0] > scene.meta.extmin[0]);
}

#[test]
fn empty_model_is_empty_silent() {
    // openskp 构造器不允许保存空模型，直接用默认 SkpModel 测 EmptySilent。
    let model = openskp::SkpModel::default();
    let err = crate::model_to_scene(&model, &Default::default()).unwrap_err();
    assert!(matches!(err, crate::SkpError::EmptySilent));
}

// ── 投影策略 ────────────────────────────────────────────────────

/// 造一个含高低起伏几何的模型（一个立方体六面 + 一条对角线）。
fn cube_model_bytes() -> Vec<u8> {
    use openskp::create::{FaceOptions, PolylineOptions};
    let mut b = openskp::create();
    let c = 10.0;
    // 底面 z=0，顶面 z=c，四个侧面。
    b.add_polyline(
        &[[0.0, 0.0, 0.0], [c, 0.0, 0.0], [c, c, 0.0], [0.0, c, 0.0]],
        &PolylineOptions::default(),
    )
    .unwrap();
    b.add_polyline(
        &[[0.0, 0.0, c], [c, 0.0, c], [c, c, c], [0.0, c, c]],
        &PolylineOptions::default(),
    )
    .unwrap();
    for (p1, p2) in [
        ([0.0, 0.0, 0.0], [0.0, 0.0, c]),
        ([c, 0.0, 0.0], [c, 0.0, c]),
        ([c, c, 0.0], [c, c, c]),
        ([0.0, c, 0.0], [0.0, c, c]),
    ] {
        b.add_polyline(&[p1, p2], &PolylineOptions::default())
            .unwrap();
    }
    let _ = &mut b;
    let _ = FaceOptions::default();
    b.to_bytes().expect("to_bytes")
}

fn convert_with(bytes: &[u8], projection: crate::Projection) -> kurisucad_core::Scene {
    let path = unique_path(&format!("proj-{}", projection.id()));
    std::fs::write(&path, bytes).unwrap();
    let opts = crate::SkpOptions {
        projection,
        ..Default::default()
    };
    crate::skp_to_scene(&path, &opts).expect("convert")
}

#[test]
fn all_projections_produce_same_entity_count() {
    let bytes = cube_model_bytes();
    let mut counts = Vec::new();
    for p in [
        crate::Projection::Top,
        crate::Projection::Front,
        crate::Projection::Side,
        crate::Projection::Isometric,
    ] {
        let scene = convert_with(&bytes, p);
        assert!(scene.stats.entities > 0, "{} 应有实体", p.id());
        counts.push(scene.stats.entities);
    }
    assert!(
        counts.windows(2).all(|w| w[0] == w[1]),
        "各投影实体数应一致: {counts:?}"
    );
}

#[test]
fn projection_changes_bbox_shape() {
    let bytes = cube_model_bytes();
    let top = convert_with(&bytes, crate::Projection::Top);
    let front = convert_with(&bytes, crate::Projection::Front);
    let iso = convert_with(&bytes, crate::Projection::Isometric);
    let w = |s: &kurisucad_core::Scene| s.meta.extmax[0] - s.meta.extmin[0];
    let h = |s: &kurisucad_core::Scene| s.meta.extmax[1] - s.meta.extmin[1];
    let side = 254.0_f64; // 10 英寸
                          // 俯视/前视都是 10×10 英寸的正方形。
    assert!((w(&top) - side).abs() < 1.0, "俯视宽 {:?}", w(&top));
    assert!((h(&top) - side).abs() < 1.0, "俯视高 {:?}", h(&top));
    assert!((w(&front) - side).abs() < 1.0, "前视宽 {:?}", w(&front));
    assert!((h(&front) - side).abs() < 1.0, "前视高 {:?}", h(&front));
    // 轴测：立方体轮廓是六边形，包围盒 = 水平对角线 √2·s，高度 2·s·√(2/3)。
    let iso_w = side * 2.0_f64.sqrt();
    let iso_h = side * 2.0 * (2.0_f64 / 3.0).sqrt();
    assert!(
        (w(&iso) - iso_w).abs() < 1.0,
        "轴测宽 {:?} 期望 {iso_w}",
        w(&iso)
    );
    assert!(
        (h(&iso) - iso_h).abs() < 1.0,
        "轴测高 {:?} 期望 {iso_h}",
        h(&iso)
    );
}

#[test]
fn meta_records_projection() {
    let bytes = cube_model_bytes();
    for p in [
        crate::Projection::Top,
        crate::Projection::Front,
        crate::Projection::Side,
        crate::Projection::Isometric,
    ] {
        let scene = convert_with(&bytes, p);
        let src = scene.meta.source.expect("应有 source");
        assert_eq!(src.format, "SketchUp");
        assert_eq!(src.projection.as_deref(), Some(p.id()));
        assert!(src.label.as_deref().unwrap_or("").contains("线稿"));
    }
}

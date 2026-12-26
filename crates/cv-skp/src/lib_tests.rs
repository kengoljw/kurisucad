//! `cv-skp` 单测：变换矩阵、单位换算、投影，以及用 openskp 构造器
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

/// 写临时 .skp 并转换，返回 Scene。
fn build_and_convert(build: impl FnOnce(&mut openskp::SkpBuilder)) -> cv_core::Scene {
    let mut b = openskp::create();
    build(&mut b);
    let bytes = b.to_bytes().expect("to_bytes");
    let dir = std::env::temp_dir().join("cv-skp-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("t-{}.skp", std::process::id()));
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

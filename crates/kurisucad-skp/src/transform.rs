//! 13 值仿射矩阵（与 openskp 内部约定一致）：
//! `[0..8]` 行主序 3×3 线性部分，`[9..11]` 平移，`[12]` 缩放项 `1/w`。
//!
//! openskp 的 `transform_point` / `multiply_matrices` 是 `pub(crate)` 不公开，
//! 这里按其语义重写（见 `internal/transforms.rs`），保证实例嵌套变换一致。

/// 单位阵。
pub const IDENTITY: [f64; 13] = [
    1.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, //
    0.0, 0.0, 1.0, //
    0.0, 0.0, 0.0, 1.0,
];

/// 把 `Vec<f64>` 规整成 `[f64; 13]`：空 → 单位阵；不足 13 → 右侧补 0，
/// 缩放项补 1.0（与 openskp `multiply_matrices` 的兜底一致）。
pub fn to13(m: &[f64]) -> [f64; 13] {
    if m.is_empty() {
        return IDENTITY;
    }
    let mut o = [0.0; 13];
    let n = m.len().min(13);
    o[..n].copy_from_slice(&m[..n]);
    if m.len() < 12 {
        // 线性部分/平移缺失视为 0 不妥，改用单位阵的线性部分兜底：
        // 实际 instance.matrix 只会是空或 13 值，此分支仅防御。
        for i in 0..9 {
            if i >= m.len() {
                o[i] = IDENTITY[i];
            }
        }
    }
    if m.len() < 13 {
        o[12] = 1.0;
    }
    o
}

/// 把缩放项 `m[12]` 折叠进线性部分与平移，使 `m[12] == 1.0`。
///
/// SketchUp 可把均匀缩放留在齐次项 `w`：3×3 不变、平移在缩放单位下、
/// 16 位齐次值 `w` 为除数。13 值矩阵在 `[12]` 存 `1/w`，点变换为
/// `s * (R p + t)`，`s = m[12]`。折叠后等价于 `(s R) p + s t`。
pub fn fold_scale(m: &[f64; 13]) -> [f64; 13] {
    if m[12] == 1.0 {
        return *m;
    }
    let mut o = [0.0; 13];
    for i in 0..12 {
        o[i] = m[i] * m[12];
    }
    o[12] = 1.0;
    o
}

/// 变换一个点（含平移）。等价于 openskp `transform_point`。
pub fn transform_point(m: &[f64; 13], p: [f64; 3]) -> [f64; 3] {
    let f = fold_scale(m);
    [
        f[0] * p[0] + f[1] * p[1] + f[2] * p[2] + f[9],
        f[3] * p[0] + f[4] * p[1] + f[5] * p[2] + f[10],
        f[6] * p[0] + f[7] * p[1] + f[8] * p[2] + f[11],
    ]
}

/// 只变换方向/法向（不含平移），用于圆弧平面法向、投影轴判断。
/// 不做逆转置（法向在均匀缩放下方向不变；非均匀缩放下仅作近似，P0 线稿可接受）。
pub fn transform_vector(m: &[f64; 13], v: [f64; 3]) -> [f64; 3] {
    let f = fold_scale(m);
    [
        f[0] * v[0] + f[1] * v[1] + f[2] * v[2],
        f[3] * v[0] + f[4] * v[1] + f[5] * v[2],
        f[6] * v[0] + f[7] * v[1] + f[8] * v[2],
    ]
}

/// `a × b`（先施加 `b`，再施加 `a`）。等价于 openskp `multiply_matrices`，
/// 两操作数先各自折叠缩放，积的缩放项恒为 1。
pub fn multiply(a: &[f64; 13], b: &[f64; 13]) -> [f64; 13] {
    let p = fold_scale(a);
    let c = fold_scale(b);
    let mut o = [0.0; 13];
    for r in 0..3 {
        for q in 0..3 {
            o[r * 3 + q] = p[r * 3] * c[q] + p[r * 3 + 1] * c[3 + q] + p[r * 3 + 2] * c[6 + q];
        }
    }
    for r in 0..3 {
        o[9 + r] = p[r * 3] * c[9] + p[r * 3 + 1] * c[10] + p[r * 3 + 2] * c[11] + p[9 + r];
    }
    o[12] = 1.0;
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn identity_is_noop() {
        let p = transform_point(&IDENTITY, [1.0, 2.0, 3.0]);
        assert_eq!(p, [1.0, 2.0, 3.0]);
    }

    #[test]
    fn translation_only() {
        let mut m = IDENTITY;
        m[9] = 10.0;
        m[10] = 20.0;
        m[11] = 30.0;
        let p = transform_point(&m, [1.0, 1.0, 1.0]);
        assert_eq!(p, [11.0, 21.0, 31.0]);
    }

    #[test]
    fn uniform_scale_in_homogeneous_term() {
        // SketchUp 可能把缩放放在 [12]：点变换为 s*(R p + t)。
        let mut m = IDENTITY;
        m[9] = 5.0; // t
        m[12] = 2.0; // s = 1/w = 2 → 实际缩放 0.5？按 fold_scale 语义：
                     // fold_scale 把 0..11 乘 m[12]，故线性/平移都乘 2。
        let f = fold_scale(&m);
        assert_eq!(f[12], 1.0);
        assert_eq!(f[9], 10.0); // 平移被缩放
        let p = transform_point(&m, [1.0, 0.0, 0.0]);
        assert!((p[0] - 12.0).abs() < 1e-9);
    }

    #[test]
    fn rotation_90_about_z() {
        // 绕 Z 转 90°：x→y
        let c = PI / 2.0;
        let (s, co) = (c.sin(), c.cos());
        let m = [
            co, -s, 0.0, //
            s, co, 0.0, //
            0.0, 0.0, 1.0, //
            0.0, 0.0, 0.0, 1.0,
        ];
        let p = transform_point(&m, [1.0, 0.0, 0.0]);
        assert!((p[0]).abs() < 1e-9);
        assert!((p[1] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn multiply_parent_then_child() {
        // parent 平移 (10,0,0)，child 平移 (1,0,0) → 合成平移 (11,0,0)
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
    fn to13_pads_short() {
        let m = vec![1.0, 0.0, 0.0];
        let o = to13(&m);
        assert_eq!(o[0], 1.0);
        assert_eq!(o[12], 1.0);
    }
}

//! 网格解析器：glTF / OBJ / STL / PLY → `MeshScene`。
//!
//! 默认 feature 不包含任何解析器，按需启用：
//! `cargo add kurisucad-mesh --features gltf,obj,stl,ply` 或 `all`。
//!
//! 坐标单位统一为米（m）：glTF 本身就是米；OBJ/STL/PLY 无固定单位，
//! 暂按“源单位 = 米”处理，如需按毫米/英寸换算可在上层对 `MeshScene`
//! 做统一缩放。

use crate::scene::{
    Material, Mesh, MeshError, MeshMeta, MeshScene, Node, Primitive, PrimitiveMode, IDENTITY_MAT4,
};
use std::path::Path;

/// 统一入口：按扩展名分发到对应解析器。
pub fn import(path: &Path, _features_hint: FeaturesHint) -> Result<MeshScene, MeshError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "gltf" | "glb" => {
            #[cfg(feature = "gltf")]
            {
                return import_gltf(path);
            }
            #[cfg(not(feature = "gltf"))]
            {
                return Err(MeshError::Unsupported(
                    "glTF 解析器未启用（需 feature gltf）".into(),
                ));
            }
        }
        "obj" => {
            #[cfg(feature = "obj")]
            {
                return import_obj(path);
            }
            #[cfg(not(feature = "obj"))]
            {
                return Err(MeshError::Unsupported(
                    "OBJ 解析器未启用（需 feature obj）".into(),
                ));
            }
        }
        "stl" => {
            #[cfg(feature = "stl")]
            {
                return import_stl(path);
            }
            #[cfg(not(feature = "stl"))]
            {
                return Err(MeshError::Unsupported(
                    "STL 解析器未启用（需 feature stl）".into(),
                ));
            }
        }
        "ply" => {
            #[cfg(feature = "ply")]
            {
                return import_ply(path);
            }
            #[cfg(not(feature = "ply"))]
            {
                return Err(MeshError::Unsupported(
                    "PLY 解析器未启用（需 feature ply）".into(),
                ));
            }
        }
        other => {
            return Err(MeshError::Unsupported(format!(
                "暂不支持的网格格式: {other}"
            )))
        }
    }
}

/// 解析器可用性标记（由上层根据编译的 feature 传入，避免在未启用
/// 对应 feature 时调用导致链接错误；这里在 cfg 门控内实际实现）。
#[derive(Debug, Clone, Copy, Default)]
pub struct FeaturesHint {
    pub gltf: bool,
    pub obj: bool,
    pub stl: bool,
    pub ply: bool,
}

// ──────────────────────── glTF ────────────────────────

#[cfg(feature = "gltf")]
fn import_gltf(path: &Path) -> Result<MeshScene, MeshError> {
    use crate::scene::layer_index;
    use std::io::BufReader;

    let file = std::fs::File::open(path).map_err(|e| MeshError::Io(e.to_string()))?;
    let reader = BufReader::new(file);
    let (doc, buffers, _images) =
        gltf::import(path).map_err(|e| MeshError::Parse(format!("glTF: {e}")))?;

    let mut scene = MeshScene {
        meta: MeshMeta {
            format: "glTF".to_string(),
            version: Some("glTF 2.0".to_string()),
            source_path: path.to_str().map(|s| s.to_string()),
            units: "Meter".to_string(),
        },
        ..Default::default()
    };

    // 材质：先全部创建默认材质，再覆盖 pbrMetallicRoughness。
    for mat in doc.materials() {
        let pbr = mat.pbr_metallic_roughness();
        let base = pbr.base_color_factor();
        scene.materials.push(Material {
            name: mat.name().unwrap_or_default().to_string(),
            base_color_factor: [
                base[0] as f32,
                base[1] as f32,
                base[2] as f32,
                base[3] as f32,
            ],
            metallic_factor: pbr.metallic_factor() as f32,
            roughness_factor: pbr.roughness_factor() as f32,
            emissive_factor: Some(mat.emissive_factor()),
            double_sided: mat.double_sided(),
            wireframe: false,
            ..Default::default()
        });
    }
    if scene.materials.is_empty() {
        scene.materials.push(Material::default());
    }

    // 图层：glTF 没有原生图层，按 mesh 名或节点名建一层；全部放在 "default"。
    let default_layer = crate::scene::layer_index(&mut scene.layers, "default");

    // 节点树：先收所有节点，再按 parent 关系链接。
    let nodes: Vec<gltf::Node> = doc.nodes().collect();
    let mut node_indices: Vec<Option<usize>> = vec![None; nodes.len()];

    // 第一遍：创建 kurisucad-mesh 节点（不设 children，先留空）。
    for (i, gnode) in nodes.iter().enumerate() {
        let transform = gnode.transform().matrix();
        let mut t = IDENTITY_MAT4;
        for (di, row) in transform.iter().enumerate() {
            for (dj, &v) in row.iter().enumerate() {
                t[di * 4 + dj] = v as f64;
            }
        }
        let mesh_idx = gnode.mesh().map(|m| m.index());
        let layer_name = gnode.name().unwrap_or("default").to_string();
        let layer_idx = crate::scene::layer_index(&mut scene.layers, &layer_name);
        scene.nodes.push(Node {
            name: layer_name.clone(),
            transform: t,
            mesh: mesh_idx,
            children: Vec::new(),
            layer: scene.layers[layer_idx].name.clone(),
            visible: true,
        });
        node_indices[i] = Some(scene.nodes.len() - 1);
    }

    // 第二遍：建立父子关系（glTF 节点的 children 是索引）。
    for (i, gnode) in nodes.iter().enumerate() {
        let ni = node_indices[i].unwrap();
        for child in gnode.children() {
            if let Some(ci) = node_indices.get(child.index()).and_then(|o| *o) {
                scene.nodes[ni].children.push(ci);
            }
        }
    }

    // 网格：遍历每个 mesh 的 primitives。
    for gmesh in doc.meshes() {
        let mut mesh = Mesh {
            name: gmesh.name().unwrap_or_default().to_string(),
            primitives: Vec::new(),
        };
        for gprim in gmesh.primitives() {
            let reader = gprim.reader(|buffer| Some(&buffers[buffer.index()]));
            let mut prim = Primitive::default();
            if let Some(positions) = reader.read_positions() {
                prim.positions = positions
                    .map(|p| [p[0] as f64, p[1] as f64, p[2] as f64])
                    .collect();
            }
            if let Some(normals) = reader.read_normals() {
                prim.normals = Some(
                    normals
                        .map(|n| [n[0] as f64, n[1] as f64, n[2] as f64])
                        .collect(),
                );
            }
            if let Some(tex_coords) = reader.read_tex_coords(0) {
                prim.uvs = Some(
                    tex_coords
                        .into_f32()
                        .map(|uv| [uv[0] as f64, uv[1] as f64])
                        .collect(),
                );
            }
            if let Some(indices) = reader.read_indices() {
                prim.indices = indices.into_u32().collect();
            }
            prim.material = gprim.material().index();
            prim.mode = match gprim.mode() {
                gltf::mesh::Mode::Triangles => PrimitiveMode::Triangles,
                gltf::mesh::Mode::Lines => PrimitiveMode::Lines,
                gltf::mesh::Mode::Points => PrimitiveMode::Points,
                _ => PrimitiveMode::Triangles,
            };
            mesh.primitives.push(prim);
        }
        scene.meshes.push(mesh);
    }

    // 如果没有节点但有 mesh，创建一个根节点挂第一个 mesh。
    if scene.nodes.is_empty() && !scene.meshes.is_empty() {
        scene.nodes.push(Node {
            name: "root".to_string(),
            transform: IDENTITY_MAT4,
            mesh: Some(0),
            children: Vec::new(),
            layer: scene
                .layers
                .get(default_layer)
                .map(|l| l.name.clone())
                .unwrap_or_default(),
            visible: true,
        });
    }

    scene.bounds = crate::scene::compute_world_bounds(&scene);
    Ok(scene)
}

// ──────────────────────── OBJ ────────────────────────

#[cfg(feature = "obj")]
fn import_obj(path: &Path) -> Result<MeshScene, MeshError> {
    let (models, materials) = tobj::load_obj(path, &tobj::LoadOptions::default())
        .map_err(|e| MeshError::Parse(format!("OBJ: {e}")))?;
    let materials: Vec<tobj::Material> = materials.unwrap_or_default();

    let mut scene = MeshScene {
        meta: MeshMeta {
            format: "OBJ".to_string(),
            version: None,
            source_path: path.to_str().map(|s| s.to_string()),
            units: "Meter".to_string(),
        },
        ..Default::default()
    };

    // OBJ 材质（mtl）简化映射。
    for mtl in &materials {
        scene.materials.push(Material {
            name: mtl.name.clone(),
            base_color_factor: match mtl.diffuse {
                Some(d) => [d[0] as f32, d[1] as f32, d[2] as f32, 1.0],
                None => [0.8, 0.8, 0.8, 1.0],
            },
            metallic_factor: 0.0,
            roughness_factor: 1.0,
            ..Default::default()
        });
    }
    if scene.materials.is_empty() {
        scene.materials.push(Material::default());
    }
    let default_layer = crate::scene::layer_index(&mut scene.layers, "default");

    for model in &models {
        let mesh = &model.mesh;
        if mesh.positions.is_empty() {
            continue;
        }
        let mut kurisucad_mesh = Mesh {
            name: model.name.clone(),
            primitives: Vec::new(),
        };
        let mut prim = Primitive::default();
        // positions: 每 3 个一个点。
        for i in (0..mesh.positions.len()).step_by(3) {
            prim.positions.push([
                mesh.positions[i] as f64,
                mesh.positions[i + 1] as f64,
                mesh.positions[i + 2] as f64,
            ]);
        }
        // normals（可选）。
        if !mesh.normals.is_empty() {
            prim.normals = Some(
                (0..mesh.normals.len())
                    .step_by(3)
                    .map(|i| {
                        [
                            mesh.normals[i] as f64,
                            mesh.normals[i + 1] as f64,
                            mesh.normals[i + 2] as f64,
                        ]
                    })
                    .collect(),
            );
        }
        // texcoord（可选）。
        if !mesh.texcoords.is_empty() {
            prim.uvs = Some(
                (0..mesh.texcoords.len())
                    .step_by(2)
                    .map(|i| [mesh.texcoords[i] as f64, mesh.texcoords[i + 1] as f64])
                    .collect(),
            );
        }
        // indices：OBJ 三角面，每 3 个索引一个三角形（索引已是 0-based）。
        if !mesh.indices.is_empty() {
            prim.indices = mesh.indices.iter().map(|&i| i as u32).collect();
        }
        prim.material = Some(0);
        prim.mode = PrimitiveMode::Triangles;
        kurisucad_mesh.primitives.push(prim);

        // 节点：每个 model 一个节点。
        let layer_name = if model.name.is_empty() {
            "default"
        } else {
            &model.name
        };
        let layer_idx = crate::scene::layer_index(&mut scene.layers, layer_name);
        scene.nodes.push(Node {
            name: model.name.clone(),
            transform: IDENTITY_MAT4,
            mesh: Some(scene.meshes.len()),
            children: Vec::new(),
            layer: scene.layers[layer_idx].name.clone(),
            visible: true,
        });
        scene.meshes.push(kurisucad_mesh);
    }

    if scene.nodes.is_empty() && !scene.meshes.is_empty() {
        scene.nodes.push(Node {
            name: "root".to_string(),
            transform: IDENTITY_MAT4,
            mesh: Some(0),
            children: Vec::new(),
            layer: scene
                .layers
                .get(default_layer)
                .map(|l| l.name.clone())
                .unwrap_or_default(),
            visible: true,
        });
    }

    scene.bounds = crate::scene::compute_world_bounds(&scene);
    Ok(scene)
}

// ──────────────────────── STL ────────────────────────

#[cfg(feature = "stl")]
fn import_stl(path: &Path) -> Result<MeshScene, MeshError> {
    use std::io::BufReader;

    let file = std::fs::File::open(path).map_err(|e| MeshError::Io(e.to_string()))?;
    let mut reader = BufReader::new(file);
    let stl = stl_io::read_stl(&mut reader).map_err(|e| MeshError::Parse(format!("STL: {e}")))?;

    let mut scene = MeshScene {
        meta: MeshMeta {
            format: "STL".to_string(),
            version: None,
            source_path: path.to_str().map(|s| s.to_string()),
            units: "Meter".to_string(),
        },
        ..Default::default()
    };
    scene.materials.push(Material::default());
    let default_layer = crate::scene::layer_index(&mut scene.layers, "default");

    let mut mesh = Mesh {
        name: path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("stl")
            .to_string(),
        primitives: Vec::new(),
    };
    let mut prim = Primitive::default();
    prim.mode = PrimitiveMode::Triangles;

    for tri in stl.faces {
        let base = prim.positions.len() as u32;
        for &vi in &tri.vertices {
            let v = stl.vertices[vi];
            prim.positions.push([v[0] as f64, v[1] as f64, v[2] as f64]);
        }
        prim.indices.push(base);
        prim.indices.push(base + 1);
        prim.indices.push(base + 2);
        let n = [
            tri.normal[0] as f64,
            tri.normal[1] as f64,
            tri.normal[2] as f64,
        ];
        prim.normals
            .get_or_insert_with(Vec::new)
            .extend(std::iter::repeat(n).take(3));
    }

    if !prim.positions.is_empty() {
        mesh.primitives.push(prim);
        scene.meshes.push(mesh);

        scene.nodes.push(Node {
            name: "root".to_string(),
            transform: IDENTITY_MAT4,
            mesh: Some(scene.meshes.len() - 1),
            children: Vec::new(),
            layer: scene
                .layers
                .get(default_layer)
                .map(|l| l.name.clone())
                .unwrap_or_default(),
            visible: true,
        });
    }

    scene.bounds = crate::scene::compute_world_bounds(&scene);
    Ok(scene)
}

// ──────────────────────── PLY ────────────────────────

#[cfg(feature = "ply")]
fn import_ply(path: &Path) -> Result<MeshScene, MeshError> {
    use std::io::BufReader;

    let file = std::fs::File::open(path).map_err(|e| MeshError::Io(e.to_string()))?;
    let mut reader = BufReader::new(file);
    use ply_rs::ply::PropertyAccess;
    let ply = ply_rs::parser::Parser::<ply_rs::ply::DefaultElement>::new()
        .read_ply(&mut reader)
        .map_err(|e| MeshError::Parse(format!("PLY: {e}")))?;

    let mut scene = MeshScene {
        meta: MeshMeta {
            format: "PLY".to_string(),
            version: None,
            source_path: path.to_str().map(|s| s.to_string()),
            units: "Meter".to_string(),
        },
        ..Default::default()
    };
    scene.materials.push(Material::default());
    let default_layer = crate::scene::layer_index(&mut scene.layers, "default");

    // ply-rs 0.1 需自定义 Slicer 才能按元素名访问 payload，P1 骨架先按
    // 顶点/面默认结构读取；兼容常见 PLY（ascii/binary）。
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();

    // 从 payload 取 vertex (x,y,z) 与 face (vertex_indices / vertex_index)。
    if let Some(verts) = ply.payload.get("vertex") {
        for v in verts {
            let x = v.get_float(&"x".to_string()).unwrap_or(0.0) as f64;
            let y = v.get_float(&"y".to_string()).unwrap_or(0.0) as f64;
            let z = v.get_float(&"z".to_string()).unwrap_or(0.0) as f64;
            positions.push([x, y, z]);
        }
    }
    if let Some(faces) = ply.payload.get("face") {
        for f in faces {
            let list: Option<Vec<i32>> = match f
                .get_list_int(&"vertex_indices".to_string())
                .or_else(|| f.get_list_int(&"vertex_index".to_string()))
            {
                Some(l) => Some(l.to_vec()),
                None => match f
                    .get_list_uint(&"vertex_indices".to_string())
                    .or_else(|| f.get_list_uint(&"vertex_index".to_string()))
                {
                    Some(v) => Some(v.iter().map(|x| *x as i32).collect::<Vec<i32>>()),
                    None => None,
                },
            };
            let list: Option<Vec<i32>> = list;
            if let Some(list) = list {
                // n-gon -> 扇三角
                if list.len() >= 3 {
                    let v0 = list[0] as u32;
                    for i in 1..(list.len() - 1) {
                        indices.push(v0);
                        indices.push(list[i] as u32);
                        indices.push(list[i + 1] as u32);
                    }
                }
            }
        }
    }

    if !positions.is_empty() {
        let mut mesh = Mesh {
            name: path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("ply")
                .to_string(),
            primitives: Vec::new(),
        };
        let mut prim = Primitive::default();
        prim.positions = positions;
        prim.indices = indices;
        prim.material = Some(0);
        prim.mode = PrimitiveMode::Triangles;
        mesh.primitives.push(prim);
        scene.meshes.push(mesh);
        scene.nodes.push(Node {
            name: "root".to_string(),
            transform: IDENTITY_MAT4,
            mesh: Some(0),
            children: Vec::new(),
            layer: scene
                .layers
                .get(default_layer)
                .map(|l| l.name.clone())
                .unwrap_or_default(),
            visible: true,
        });
    } else {
        return Err(MeshError::Parse(
            "PLY: 未找到 vertex/face 元素（ply-rs 0.1 需自定义 Slicer，P1 骨架先占位）".to_string(),
        ));
    }

    scene.bounds = crate::scene::compute_world_bounds(&scene);
    Ok(scene)
}

#[cfg(not(any(feature = "gltf", feature = "obj", feature = "stl", feature = "ply")))]
mod _no_features {
    // 无解析器 feature 时，import 会返回 Unsupported。
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_unsupported_ext() {
        let err = import(std::path::Path::new("x.txt"), FeaturesHint::default()).unwrap_err();
        assert!(matches!(err, MeshError::Unsupported(_)));
    }
}

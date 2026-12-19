//! Solo las normales de caras realmente planas se pueden deducir de la
//! superficie. Las UV y el resto de datos siguen perteneciendo a cada esquina.
use super::{Part, format::Data, simplify::Plan};
use anyhow::{Result, ensure};
use glam::DVec3;

fn normal(positions: &[[f32; 3]], face: &[u32]) -> Option<DVec3> {
    let [a, b, c] = [face[0], face[1], face[2]]
        .map(|i| glam::Vec3::from_array(positions[i as usize]).as_dvec3());
    (b - a).cross(c - a).try_normalize()
}

pub(super) fn eligible(part: &Part) -> Result<bool> {
    if part.skin.is_some()
        || !part.targets.is_empty()
        || part.attrs.contains_key("TANGENT")
        || part.positions.len() < part.indices.len() / 2
    {
        return Ok(false);
    }
    matches_faces(part)
}

fn matches_faces(part: &Part) -> Result<bool> {
    let Some((_, data)) = part.attrs.get("NORMAL") else {
        return Ok(false);
    };
    if data.kind != 5126 || data.dim != 3 || data.step != 12 {
        return Ok(false);
    }
    let ns = data.floats::<3>()?;
    for f in part.indices.chunks_exact(3) {
        let n = ns[f[0] as usize];
        if ns[f[1] as usize] != n || ns[f[2] as usize] != n {
            return Ok(false);
        }
        let Some(face) = normal(&part.positions, f) else {
            return Ok(false);
        };
        let supplied = glam::Vec3::from_array(n).as_dvec3();
        if (supplied.length() - 1.).abs() > 1e-5 || face.dot(supplied) < 0.99998 {
            return Ok(false);
        }
    }
    Ok(true)
}

// Las posiciones de cada esquina proceden de su lado de la costura.
// Se vuelve a separar la normal que compartirían dos caras no coplanarias.
// Dos esquinas solo pueden compartir índice si TODOS los atributos de salida
// son idénticos. No se sueldan UV, colores ni datos personalizados distintos.
pub(super) fn compact(part: &Part, plan: &mut Plan) -> Result<bool> {
    let mut keys = std::collections::HashMap::new();
    let mut kept = Vec::new();
    let mut ids = Vec::with_capacity(plan.indices.len());
    let fields = part
        .attrs
        .iter()
        .filter(|(k, _)| k.as_str() != "NORMAL")
        .map(|(_, (_, d))| d)
        .collect::<Vec<_>>();
    let mut key = Vec::with_capacity(fields.iter().map(|d| d.step).sum::<usize>() + 12);
    for f in plan.indices.chunks_exact(3) {
        let src = [f[0], f[1], f[2]].map(|i| plan.kept[i as usize]);
        let Some(n) = normal(&part.positions, &src) else {
            anyhow::bail!("Cara sin normal al reconstruir el sombreado plano")
        };
        let row = n.as_vec3().to_array();
        for v in src {
            key.clear();
            for d in &fields {
                key.extend_from_slice(d.row(v as usize));
            }
            for a in row {
                key.extend_from_slice(&a.to_le_bytes());
            }
            let i = if let Some(&j) = keys.get(&key) {
                j
            } else {
                if kept.len() >= plan.record.vertices_in {
                    return Ok(false);
                }
                let j = kept.len() as u32;
                kept.push(v);
                keys.insert(key.clone(), j);
                j
            };
            ids.push(i);
        }
    }
    plan.kept = kept;
    plan.indices = ids;
    plan.record.vertices_out = plan.kept.len();
    plan.record.flat_normals = true;
    Ok(true)
}

pub(super) fn normals(part: &Part, plan: &Plan, original: &Data) -> Result<Data> {
    let mut data = original.subset(&plan.kept)?;
    for f in plan.indices.chunks_exact(3) {
        let src = [f[0], f[1], f[2]].map(|i| plan.kept[i as usize]);
        let Some(n) = normal(&part.positions, &src) else {
            anyhow::bail!("Cara sin normal al escribir el sombreado plano")
        };
        let row = n.as_vec3().to_array();
        for &idx in f {
            let start = idx as usize * 12;
            for (dst, value) in data.bytes[start..start + 12].chunks_exact_mut(4).zip(row) {
                dst.copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    Ok(data)
}

pub(super) fn verify(part: &Part) -> Result<()> {
    ensure!(
        matches_faces(part)?,
        "Las normales no corresponden a las caras reconstruidas"
    );
    Ok(())
}

pub(super) fn independent(part: &Part) -> bool {
    // El sistema de coordenadas local puede cambiar de un nodo a otro.
    // Una pieza abierta podría compartir su borde con el siguiente nodo.
    let m = super::quality::surface(&part.positions, &part.indices);
    let topology = super::quality::Topology::from(&m);
    topology.boundary == 0
        && topology.nonmanifold == 0
        && topology.inconsistent == 0
        && topology.degenerate == 0
        && topology.duplicate == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{
        Strategy,
        format::split,
        optimize,
        tests::{config, fixture},
    };
    use serde_json::json;

    fn flat_grid() -> Vec<u8> {
        let input = fixture();
        let (mut doc, buf) = split(&input).unwrap();
        let p = Part::read(&doc, buf, 0, 0).unwrap();
        let mut bin = Vec::<u8>::new();
        let mut attr = vec![];
        let mut views = vec![];
        for name in ["POSITION", "NORMAL"] {
            let d = p.attrs[name].1.subset(&p.indices).unwrap();
            views.push(json!({"buffer":0,"byteOffset":bin.len(),"byteLength":d.bytes.len()}));
            attr.push(json!({"componentType":5126,"type":"VEC3","count":p.indices.len(),"bufferView":attr.len()}));
            bin.extend(d.bytes);
        }
        attr[0]["min"] = json!([0, 0, 0]);
        attr[0]["max"] = json!([1, 1, 0]);
        doc["nodes"] = json!([{"mesh":0}]);
        doc["scenes"] = json!([{"nodes":[0]}]);
        for key in ["skins", "animations"] {
            doc.as_object_mut().unwrap().remove(key);
        }
        doc["meshes"] = json!([{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1}}]}]);
        doc["bufferViews"] = json!(views);
        doc["accessors"] = json!(attr);
        crate::scene::tests::blob(doc, bin)
    }

    #[test]
    fn duplicated_corners_return_to_flat_shading() {
        let src = flat_grid();
        let mut cfg = config(Strategy::Adaptive);
        cfg.rebuild_flat = true;
        let (result, report) = optimize(&src, cfg).unwrap();
        assert!(report.triangles_out < report.triangles_in);
        assert!(report.parts[0].flat_normals);
        let (doc, bin) = split(&result).unwrap();
        let mut part = Part::read(&doc, bin, 0, 0).unwrap();
        verify(&part).unwrap();
        assert!(part.indices.len() > part.positions.len());
        assert!(!independent(&part));
        part.attrs.get_mut("NORMAL").unwrap().1.bytes[8..12]
            .copy_from_slice(&(-1f32).to_le_bytes());
        assert!(!eligible(&part).unwrap());
    }
}

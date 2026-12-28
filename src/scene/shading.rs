//! Normales opcionales para esculturas que solo traen posiciones y UV.
//! La selección de caras y el cálculo de errores siguen usando el GLB original.
use super::{Part, format::Data, quality::key, simplify::Plan};
use glam::{DVec3, Vec3};
use std::collections::HashMap;

/// Solo se almacenan acumuladores de las posiciones que han sobrevivido.
/// Los lados de una costura UV reciben la misma normal sin unir sus índices.
fn from_source(positions: &[[f32; 3]], indices: &[u32], kept: &[u32]) -> Option<Data> {
    let mut sums = HashMap::with_capacity(kept.len());
    for &id in kept {
        sums.insert(key(positions[id as usize]), DVec3::ZERO);
    }
    for tri in indices.chunks_exact(3) {
        let p = [tri[0], tri[1], tri[2]].map(|i| positions[i as usize]);
        let points = p.map(|v| Vec3::from_array(v).as_dvec3());
        let cross = (points[1] - points[0]).cross(points[2] - points[0]);
        let length = cross.length();
        if length == 0. {
            continue;
        }
        let normal = cross / length;
        for i in 0..3 {
            if let Some(sum) = sums.get_mut(&key(p[i])) {
                let u = points[(i + 1) % 3] - points[i];
                let v = points[(i + 2) % 3] - points[i];
                *sum += normal * length.atan2(u.dot(v));
            }
        }
    }
    let mut bytes = Vec::with_capacity(kept.len() * 12);
    for &id in kept {
        let sum = sums[&key(positions[id as usize])];
        if sum.length_squared() < 1e-20 {
            // Una sola esquina sin orientación fiable invalida el atributo.
            return None;
        }
        let normal = sum.try_normalize()?.as_vec3();
        bytes.extend(normal.to_array().into_iter().flat_map(f32::to_le_bytes));
    }
    Some(Data {
        kind: 5126,
        dim: 3,
        norm: false,
        step: 12,
        bytes,
    })
}

pub(super) fn transfer(part: &Part, plan: &Plan) -> Option<Data> {
    let rec = &plan.record;
    if rec.triangles_out >= rec.triangles_in
        || rec.repair.is_some()
        || part.attrs.contains_key("NORMAL")
        || part.attrs.contains_key("TANGENT")
        || part.skin.is_some()
        || !part.targets.is_empty()
        || rec.before.inconsistent > 0
        || rec.before.nonmanifold > 0
        || rec.before.duplicate > 0
    {
        return None;
    }
    from_source(&part.positions, &part.indices, &plan.kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{
        Strategy,
        format::split,
        optimize,
        tests::{blob, config, fixture},
    };
    use serde_json::json;

    #[test]
    fn uv_seam_keeps_two_rows_with_matching_angle_weighted_normals() {
        // Mismo ángulo, áreas muy distintas. Las normales de cara son +Z y +Y.
        let p = [
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [-0., 0., 0.],
            [0., 0., 9.],
        ];
        let n = from_source(&p, &[0, 1, 2, 3, 4, 1], &[3, 0, 2])
            .unwrap()
            .floats::<3>()
            .unwrap();
        assert_eq!(n[0], n[1]);
        assert!((Vec3::from_array(n[0]) - (Vec3::Y + Vec3::Z).normalize()).length() < 1e-6);
        assert_eq!(n[2], [0., 0., 1.]);
        assert!(from_source(&p, &[0, 1, 2, 0, 2, 1], &[0]).is_none());
    }

    #[test]
    fn missing_normals_are_opt_in_and_only_change_shading() {
        let original = fixture();
        let (mut doc, bin) = split(&original).unwrap();
        let indices = doc["meshes"][0]["primitives"][0]["indices"].clone();
        doc["nodes"] = json!([{"mesh":0}]);
        doc["scenes"] = json!([{"nodes":[0]}]);
        doc["meshes"] = json!([{"primitives":[{"attributes":{"POSITION":0},"indices":indices}]}]);
        for key in ["skins", "animations"] {
            doc.as_object_mut().unwrap().remove(key);
        }
        let input = blob(doc, bin.to_vec());
        let mut cfg = config(Strategy::Adaptive);
        let (plain, plain_log) = optimize(&input, cfg).unwrap();
        assert!(plain_log.triangles_in > plain_log.triangles_out);
        assert!(!plain_log.parts[0].generated_normals);
        cfg.smooth_missing = true;
        let (smooth, log) = optimize(&input, cfg).unwrap();
        assert!(log.parts[0].generated_normals);
        let (a, first) = split(&plain).unwrap();
        let (b, second) = split(&smooth).unwrap();
        let a = Part::read(&a, first, 0, 0).unwrap();
        let b = Part::read(&b, second, 0, 0).unwrap();
        assert_eq!(a.positions, b.positions);
        assert_eq!(a.indices, b.indices);
        assert!(!a.attrs.contains_key("NORMAL"));
        assert!(
            b.attrs["NORMAL"]
                .1
                .floats::<3>()
                .unwrap()
                .iter()
                .all(|n| n == &[0., 0., 1.])
        );
        assert!(!optimize(&smooth, cfg).unwrap().1.parts[0].generated_normals);
        assert!(!optimize(&original, cfg).unwrap().1.parts[0].generated_normals);
        cfg.ratio = 1.;
        assert_eq!(optimize(&input, cfg).unwrap().0, input);
    }
}

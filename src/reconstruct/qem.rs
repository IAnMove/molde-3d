use super::{Params, transfer};
use crate::{analysis::Analysis, mesh::*};
use anyhow::{Result, ensure};
use glam::{Vec2, Vec3};
use meshopt::{SimplifyOptions, SimplifyVertex};
use std::collections::HashMap;

#[derive(Clone, Copy)]
struct Wedge {
    pos: u32,
    mat: u32,
    uv: Option<Vec2>,
    normal: Option<Vec3>,
}

/// Segunda referencia convencional. Resuelve nuevas posiciones sobre la malla
/// geométrica soldada, independientemente de las UV. Los atributos se reproyectan.
pub(super) fn relocate(m: &Mesh, a: &Analysis, budget: usize) -> Result<Mesh> {
    if budget >= m.f.len() {
        return Ok(m.clone());
    }
    let mut out = relocate_geometry(m, budget)?;
    transfer::transfer(m, a, &mut out, false);
    Ok(out)
}

pub(super) fn relocate_geometry(m: &Mesh, budget: usize) -> Result<Mesh> {
    let bounds = m.bounds();
    let mut positions: Vec<_> =
        m.p.iter()
            .map(|&v| ((v - bounds.center()) / bounds.diag()).as_vec3().to_array())
            .collect();
    let mut indices: Vec<_> = m.f.iter().flatten().copied().collect();
    let length = meshopt::simplify_with_update(
        &mut indices,
        &mut positions,
        &mut [],
        &[],
        0,
        None,
        budget * 3,
        1.,
        SimplifyOptions::None,
        None,
    );
    ensure!(
        length >= 3,
        "QEM libre no dejó suficientes caras. Aumenta el presupuesto."
    );
    let mut out = m.template();
    out.p = positions
        .iter()
        .map(|&v| Vec3::from_array(v).as_dvec3() * bounds.diag() + bounds.center())
        .collect();
    for tri in indices[..length].chunks_exact(3) {
        out.face([tri[0], tri[1], tri[2]], Surface::default());
    }
    out.finish()
}

/// Referencia sin reubicar vértices. Cuando hay imágenes, ambas variantes usan
/// los mismos cortes UV y los mismos pesos para que compitan en igualdad de condiciones.
pub(super) fn reduce(
    m: &Mesh,
    a: &Analysis,
    budget: usize,
    features: Option<Params>,
) -> Result<Mesh> {
    if budget >= m.f.len() {
        return Ok(m.clone());
    }
    let textured = m.textured();
    let mut corners = Vec::new();
    let mut map = HashMap::new();
    let mut indices = Vec::with_capacity(m.f.len() * 3);
    if textured {
        for (f, s) in m.f.iter().zip(&m.surface) {
            for (k, &pos) in f.iter().enumerate() {
                let uv = s.uv.map(|u| u[k]);
                let key = (pos, s.mat, uv.map(|u| u.to_array().map(f32::to_bits)));
                let id = *map.entry(key).or_insert_with(|| {
                    corners.push(Wedge {
                        pos,
                        mat: s.mat,
                        uv,
                        normal: s.normals.map(|n| n[k]),
                    });
                    (corners.len() - 1) as u32
                });
                indices.push(id);
            }
        }
    } else {
        corners.extend((0..m.p.len()).map(|i| Wedge {
            pos: i as u32,
            mat: 0,
            uv: None,
            normal: None,
        }));
        indices.extend(m.f.iter().flatten().copied());
    }
    let bounds = m.bounds();
    let positions: Vec<_> = corners
        .iter()
        .map(|w| {
            ((m.p[w.pos as usize] - bounds.center()) / bounds.diag())
                .as_vec3()
                .to_array()
        })
        .collect();
    let mut weight = vec![SimplifyVertex::None; m.p.len()];
    let mut options = SimplifyOptions::None;
    if let Some(p) = features {
        if p.detail >= 0.65 {
            options |= SimplifyOptions::RegularizeLight;
        }
        if p.edges > 0.85 {
            options |= SimplifyOptions::PreserveFolds;
        }
        for (i, &tri) in m.f.iter().enumerate() {
            for (k, [u, v]) in edges(tri).into_iter().enumerate() {
                let severity = a.graph.angles[i][k] as f64;
                if severity >= 100. - p.edges * 85. && p.edges > 0.05 {
                    for id in [u, v] {
                        weight[id as usize] = SimplifyVertex::Priority;
                    }
                }
            }
        }
    }
    let locks: Vec<_> = corners.iter().map(|w| weight[w.pos as usize]).collect();
    let ids = if textured {
        let uv: Vec<f32> = corners
            .iter()
            .flat_map(|w| w.uv.unwrap_or_default().to_array())
            .collect();
        meshopt::simplify_with_attributes_and_locks_decoder(
            &indices,
            &positions,
            &uv,
            &[0.15, 0.15],
            8,
            &locks,
            budget * 3,
            1.,
            options,
            None,
        )
    } else if features.is_some() {
        meshopt::simplify_with_locks_decoder(
            &indices,
            &positions,
            &locks,
            budget * 3,
            1.,
            options,
            None,
        )
    } else {
        meshopt::simplify_decoder(&indices, &positions, budget * 3, 1., options, None)
    };
    ensure!(
        !ids.is_empty(),
        "QEM no dejó ninguna cara. Aumenta el presupuesto."
    );
    let mut dst = m.template();
    dst.p = m.p.clone();
    for tri in ids.chunks_exact(3) {
        let w = [tri[0], tri[1], tri[2]].map(|i| corners[i as usize]);
        let face = w.map(|c| c.pos);
        let s = Surface {
            mat: w[0].mat,
            uv: w
                .iter()
                .all(|c| c.uv.is_some())
                .then(|| w.map(|c| c.uv.unwrap())),
            normals: w
                .iter()
                .all(|c| c.normal.is_some())
                .then(|| w.map(|c| c.normal.unwrap())),
        };
        dst.face(face, s);
    }
    let mut dst = dst.finish()?;
    if !textured {
        transfer::transfer(m, a, &mut dst, false);
    }
    Ok(dst)
}

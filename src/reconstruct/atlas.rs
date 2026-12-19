//! Desarrollo de islas y rasterización en espacio UV. El mapa de caras se
//! construye en orden fijo y se dilata sin cruzar centros de otros triángulos.
use crate::{analysis::Graph, mesh::*};
use anyhow::{Result, ensure};
use glam::{DVec3, Vec2};
use uvunwrap::{Density, MeshInput, Options, Packing};

pub(super) fn unwrap(m: &mut Mesh, size: u32) -> Result<u32> {
    let graph = Graph::build(m);
    let bounds = m.bounds();
    let positions: Vec<_> =
        m.p.iter()
            .map(|&v| ((v - bounds.center()) / bounds.diag()).as_vec3().to_array())
            .collect();
    let indices: Vec<_> = m.f.iter().flatten().copied().collect();
    let materials: Vec<_> = m.surface.iter().map(|s| s.mat).collect();
    let seams: Vec<_> = graph.angles.iter().map(|a| a.map(|x| x >= 58.)).collect();
    let input = MeshInput {
        face_materials: Some(&materials),
        seams: Some(&seams),
        ..MeshInput::new(&positions, &indices)
    };
    let pad = (size / 384).clamp(2, 6);
    let options = Options {
        density: Density::Auto { page_size: size },
        padding: pad,
        packing: if m.f.len() > 5000 {
            Packing::Fast
        } else {
            Packing::Shape
        },
        ..Default::default()
    };
    let pack = uvunwrap::generate(&[input], &options)?;
    ensure!(
        pack.page_count == 1,
        "El atlas requiere más de una página. Aumenta la resolución o reduce la malla."
    );
    let scale = Vec2::new(pack.width as f32, pack.height as f32) / size as f32;
    let layout = &pack.meshes[0];
    ensure!(
        layout.indices.len() == indices.len(),
        "El atlas no cubre toda la malla"
    );
    // Normales ponderadas por ángulo, respetando los cortes de las islas.
    let mut normals = vec![DVec3::ZERO; layout.vertices.len()];
    for (i, t) in layout.indices.chunks_exact(3).enumerate() {
        let points = m.tri(i);
        for k in 0..3 {
            let u = points[(k + 1) % 3] - points[k];
            let v = points[(k + 2) % 3] - points[k];
            normals[t[k] as usize] += graph.normals[i] * u.angle_between(v);
        }
    }
    for (i, t) in layout.indices.chunks_exact(3).enumerate() {
        let ids = [t[0], t[1], t[2]].map(|x| x as usize);
        ensure!(
            ids.map(|j| layout.vertices[j].xref) == m.f[i],
            "El atlas cambió el orden de las caras"
        );
        let uv = ids.map(|j| Vec2::from_array(layout.vertices[j].uv) * scale);
        ensure!(
            (uv[1] - uv[0]).perp_dot(uv[2] - uv[0]).abs() > 1e-16,
            "Hay caras con área UV nula. Revisa la geometría o aumenta la resolución."
        );
        let ns = ids.map(|j| {
            let n = normals[j].normalize_or_zero();
            if n.dot(graph.normals[i]) < 0.17 {
                graph.normals[i].as_vec3()
            } else {
                n.as_vec3()
            }
        });
        m.surface[i] = Surface {
            uv: Some(uv),
            normals: Some(ns),
            mat: 0,
        };
    }
    m.warn(format!(
        "Atlas {size}² · {} islas, margen de {pad} píxeles",
        pack.chart_count
    ));
    Ok(pad)
}

pub(super) const EMPTY: u32 = u32::MAX;

pub(super) fn raster(m: &Mesh, size: u32, pad: u32) -> Vec<u32> {
    let n = size as usize;
    let mut owner = vec![EMPTY; n * n];
    for (id, s) in m.surface.iter().enumerate() {
        let [a, b, c] = s.uv.unwrap().map(|v| v * size as f32 - Vec2::splat(0.5));
        let min = a.min(b).min(c).ceil().max(Vec2::ZERO);
        let max = a.max(b).max(c).floor().min(Vec2::splat(size as f32 - 1.));
        if min.x > max.x || min.y > max.y {
            continue;
        }
        let det = (b - a).perp_dot(c - a);
        for y in min.y as usize..=max.y as usize {
            for x in min.x as usize..=max.x as usize {
                let p = Vec2::new(x as f32, y as f32) - a;
                let u = p.perp_dot(c - a) / det;
                let v = (b - a).perp_dot(p) / det;
                if u >= 0. && v >= 0. && u + v <= 1. {
                    owner[y * n + x] = id as u32;
                }
            }
        }
    }
    // También marca triángulos subpíxel siempre que su centro siga disponible.
    for (id, s) in m.surface.iter().enumerate() {
        let [a, b, c] = s.uv.unwrap();
        let uv = ((a + b + c) * (size as f32 / 3.)).as_uvec2();
        let index = (uv.y as usize).min(n - 1) * n + (uv.x as usize).min(n - 1);
        if owner[index] == EMPTY {
            owner[index] = id as u32;
        }
    }
    let mut next = Vec::<(usize, u32)>::new();
    for _ in 0..pad {
        for y in 0..n {
            for x in 0..n {
                let i = y * n + x;
                if owner[i] != EMPTY {
                    continue;
                }
                if x > 0 && owner[i - 1] != EMPTY {
                    next.push((i, owner[i - 1]));
                } else if x + 1 < n && owner[i + 1] != EMPTY {
                    next.push((i, owner[i + 1]));
                } else if y > 0 && owner[i - n] != EMPTY {
                    next.push((i, owner[i - n]));
                } else if y + 1 < n && owner[i + n] != EMPTY {
                    next.push((i, owner[i + n]));
                }
            }
        }
        for (i, face) in next.drain(..) {
            owner[i] = face;
        }
    }
    owner
}

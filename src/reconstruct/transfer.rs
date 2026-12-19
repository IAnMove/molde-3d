use crate::{analysis::Analysis, mesh::*};
use glam::{DVec3, Vec3};

/// Si el triángulo se reconstruye fuera de una carta UV, se elige un lado de
/// la costura desde el centro y se busca la esquina más cercana en esa isla.
pub fn transfer(m: &Mesh, a: &Analysis, out: &mut Mesh, keep_normals: bool) {
    let with_uv = m.surface.iter().any(|s| s.uv.is_some());
    let with_normal = m.surface.iter().any(|s| s.normals.is_some());
    let mut islands = vec![usize::MAX; m.f.len()];
    let mut stack = Vec::new();
    if with_uv {
        for i in 0..m.f.len() {
            if islands[i] != usize::MAX {
                continue;
            }
            islands[i] = i;
            stack.push(i);
            while let Some(k) = stack.pop() {
                for (e, &j) in a.graph.adj[k].iter().enumerate() {
                    if j != usize::MAX && islands[j] == usize::MAX && !a.graph.seams[k][e] {
                        islands[j] = i;
                        stack.push(j);
                    }
                }
            }
        }
    }
    for i in 0..out.f.len() {
        let tri = out.tri(i);
        let n = out.normal(i);
        let center = centroid(tri);
        let face = a.bvh.nearest(m, center).face;
        let s = m.surface[face];
        let mut t = Surface {
            mat: s.mat,
            normals: if keep_normals {
                out.surface[i].normals
            } else {
                None
            },
            uv: None,
        };
        if s.uv.is_some() || !keep_normals && with_normal {
            let hits = tri.map(|p| {
                // La posición es exactamente la misma en las caras de una misma
                // isla. Desplazarla hacia cada centro introduciría un corte UV
                // artificial incluso en el interior de una superficie lisa.
                let good = |j: usize| {
                    islands[j] == islands[face]
                        && m.surface[j].mat == s.mat
                        && a.graph.normals[j].dot(n) > 0.05
                };
                let near = a.bvh.nearest(m, p);
                if good(near.face) {
                    near
                } else {
                    a.bvh
                        .filtered(m, p, |j| j == face || good(j))
                        .unwrap_or(near)
                }
            });
            if s.uv.is_some() {
                t.uv = Some(hits.map(|h| {
                    let u = m.surface[h.face].uv.unwrap_or_default();
                    u[0] * h.bary.x as f32 + u[1] * h.bary.y as f32 + u[2] * h.bary.z as f32
                }));
            }
            if !keep_normals && with_normal {
                t.normals = Some(hits.map(|h| smooth(m, h.face, h.bary, n)));
            }
        }
        out.surface[i] = t;
    }
    if m.textured() {
        out.warn("UV reproyectadas por esquina. Revisa las costuras o vuelve a hornear el color.");
    }
}
pub fn smooth(m: &Mesh, face: usize, bary: DVec3, fallback: DVec3) -> Vec3 {
    if let Some([a, b, c]) = m.surface[face].normals {
        let n = (a * bary.x as f32 + b * bary.y as f32 + c * bary.z as f32).normalize_or_zero();
        if n.dot(fallback.as_vec3()) > 0.1 {
            return n;
        }
    }
    fallback.as_vec3()
}

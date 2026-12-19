//! Vía explícitamente híbrida. La semilla es QEM. Refinamiento conforme
//! por error de cuerda y proyección controlada al original.
use super::{Params, Steps, qem};
use crate::{
    analysis::{Analysis, Graph, NONE},
    mesh::*,
    spatial::Bvh,
};
use anyhow::Result;
use glam::DVec3;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct Choice {
    key: [u32; 2],
    faces: [usize; 2],
    q: DVec3,
    score: f64,
}

fn choices(src: &Mesh, a: &Analysis, low: &Mesh, g: &Graph, p: Params) -> Vec<Choice> {
    let mut list = vec![];
    let tol = p.limit(src);
    let scale = src.bounds().diag();
    for (i, &tri) in low.f.iter().enumerate() {
        for (k, [u, v]) in edges(tri).into_iter().enumerate() {
            let j = g.adj[i][k];
            if j < i {
                continue;
            }
            if j == NONE && g.topology.nonmanifold_edges > 0 {
                continue;
            }
            let x = low.p[u as usize];
            let y = low.p[v as usize];
            let mid = (x + y) * 0.5;
            let len = x.distance(y);
            let hit = a.bvh.nearest(src, mid);
            let d = hit.d2.sqrt();
            if d < scale * 1e-10 || d > len * 0.42 {
                continue;
            }
            let n = a.graph.normals[hit.face];
            if g.normals[i].dot(n) < 0.3 && (j == NONE || g.normals[j].dot(n) < 0.3) {
                continue;
            }
            let weight = 1.
                + p.edges * f64::from(g.angles[i][k].min(90.) / 90.)
                + p.detail * (1. - len / scale).max(0.);
            let score = weight * d;
            if score < tol * 0.40 {
                continue;
            }
            let mut ok = true;
            for face in [i, j] {
                if face == NONE {
                    continue;
                }
                let opposite = low.f[face]
                    .iter()
                    .copied()
                    .find(|&q| q != u && q != v)
                    .unwrap();
                let z = low.p[opposite as usize];
                let prior = (y - x).cross(z - x);
                for sub in [
                    (hit.point - x).cross(z - x),
                    (y - hit.point).cross(z - hit.point),
                ] {
                    if sub.dot(prior) < 0.08 * prior.length_squared()
                        || sub.normalize_or_zero().dot(prior.normalize()) < 0.48
                    {
                        ok = false;
                    }
                }
            }
            if ok {
                list.push(Choice {
                    key: edge(u, v),
                    faces: [i, j],
                    q: hit.point,
                    score,
                });
            }
        }
    }
    list.sort_unstable_by(|a, b| b.score.total_cmp(&a.score).then(a.key.cmp(&b.key)));
    list
}

fn step(src: &Mesh, a: &Analysis, low: &Mesh, p: Params) -> Result<Option<(Mesh, usize)>> {
    let graph = Graph::build(low);
    let mut remaining = p.budget.saturating_sub(low.f.len());
    let mut occupied = vec![false; low.f.len()];
    let mut selected = BTreeMap::new();
    let mut out = low.template();
    out.p = low.p.clone();
    for choice in choices(src, a, low, &graph, p) {
        let [i, j] = choice.faces;
        let cost = if j == NONE { 1 } else { 2 };
        if remaining < cost || occupied[i] || j != NONE && occupied[j] {
            continue;
        }
        remaining -= cost;
        occupied[i] = true;
        if j != NONE {
            occupied[j] = true;
        }
        selected.insert(choice.key, out.vertex(choice.q));
        if remaining == 0 {
            break;
        }
    }
    if selected.is_empty() {
        return Ok(None);
    }
    for (i, &f) in low.f.iter().enumerate() {
        let s = low.surface[i];
        if !occupied[i] {
            out.face(f, s);
            continue;
        }
        for (k, [u, v]) in edges(f).into_iter().enumerate() {
            if let Some(&id) = selected.get(&edge(u, v)) {
                let w = f[(k + 2) % 3];
                let coords = [DVec3::X, DVec3::Y, DVec3::Z];
                let x = coords[k];
                let y = coords[(k + 1) % 3];
                let z = coords[(k + 2) % 3];
                let mid = (x + y) * 0.5;
                out.face([u, id, w], s.sub([x, mid, z]));
                out.face([id, v, w], s.sub([mid, y, z]));
                break;
            }
        }
    }
    let out = out.finish()?;
    if out.removed > 0 || out.p.len() != low.p.len() + selected.len() {
        return Ok(None);
    }
    // La proyección en una pared próxima puede invertir la topología sin invertir normales.
    let old = graph.inspect(low, &Bvh::new(low));
    let new = Graph::build(&out).inspect(&out, &Bvh::new(&out));
    if !old.compatible(&new) {
        return Ok(None);
    }
    Ok(Some((out, selected.len())))
}

pub(super) fn hybrid(m: &Mesh, a: &Analysis, p: Params, log: &mut Steps) -> Result<Mesh> {
    log.route = "QEM + bisección proyectada".into();
    let seed = ((p.budget as f64 * (0.92 - 0.18 * p.detail)) as usize)
        .max(4)
        .min(p.budget);
    let mut out = qem::reduce(m, a, seed, Some(p))?;
    log.seed_triangles = out.f.len();
    while out.f.len() < p.budget.min(m.f.len()) {
        let Some((next, n)) = step(m, a, &out, p)? else {
            break;
        };
        log.inserted += n;
        log.projected += n;
        out = next;
    }
    if log.projected == 0 && out.f.len() < p.budget {
        log.notes
            .push("Sin bisecciones admisibles. Se usó QEM ponderado al presupuesto pedido.".into());
        out = qem::reduce(m, a, p.budget, Some(p))?;
        log.seed_triangles = out.f.len();
    }
    Ok(out)
}

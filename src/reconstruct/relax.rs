//! Ajuste bidireccional de la semilla QEM con conectividad fija. Se alternan
//! correspondencias y pasos de mínimos cuadrados con masa diagonal, tope
//! de movimiento y rechazo de inversiones o de nuevos defectos topológicos.
use super::{Params, Steps, qem};
use crate::{
    analysis::{Analysis, Graph, Topology},
    mesh::*,
    metrics,
    spatial::Bvh,
};
use anyhow::Result;
use glam::DVec3;
use rayon::prelude::*;

#[derive(Clone, Copy, Default)]
struct Term {
    delta: DVec3,
    mass: f64,
}
struct Iteration {
    terms: Vec<Term>,
    peak: f64,
    sum: f64,
    count: usize,
}
impl Iteration {
    fn add(&mut self, idx: Tri, w: DVec3, r: DVec3, weight: f64, limit: f64) {
        let distance = r.length();
        self.peak = self.peak.max(distance);
        self.sum += distance * distance;
        self.count += 1;
        let emphasis = 1. + (distance / limit).min(4.).powi(2);
        for (i, &id) in idx.iter().enumerate() {
            let coeff = weight * emphasis * w[i];
            let t = &mut self.terms[id as usize];
            t.delta += coeff * r;
            t.mass += coeff;
        }
    }
    fn score(&self, p: Params) -> f64 {
        let rms = (self.sum / self.count.max(1) as f64).sqrt();
        rms + self.peak * (0.05 + 0.12 * p.detail)
    }
}

fn collect(src: &Mesh, a: &Analysis, low: &Mesh, probe: &[DVec3], p: Params) -> Iteration {
    let bvh = Bvh::new(low);
    let mut eq = Iteration {
        terms: vec![Term::default(); low.p.len()],
        peak: 0.,
        sum: 0.,
        count: 0,
    };
    let limit = p.limit(src).max(src.bounds().diag() * 0.00001);
    let mass = low.f.len() as f64 * 3. / probe.len() as f64;
    // Las búsquedas son independientes. No se hace reducción paralela de los
    // términos en coma flotante, que alteraría las decisiones entre máquinas.
    let queries: Vec<_> = probe.par_iter().map(|&q| bvh.nearest(low, q)).collect();
    for (&q, h) in probe.iter().zip(queries) {
        eq.add(low.f[h.face], h.bary, q - h.point, mass, limit);
    }
    let weights = [
        DVec3::splat(1. / 3.),
        DVec3::new(0.5, 0.5, 0.),
        DVec3::new(0., 0.5, 0.5),
        DVec3::new(0.5, 0., 0.5),
    ];
    // Se acota la memoria temporal también en wasm32.
    for first in (0..low.f.len()).step_by(16384) {
        let last = (first + 16384).min(low.f.len());
        let deltas: Vec<_> = (first..last)
            .into_par_iter()
            .map(|i| {
                let [x, y, z] = low.tri(i);
                weights.map(|bary| {
                    let point = x * bary.x + y * bary.y + z * bary.z;
                    a.bvh.nearest(src, point).point - point
                })
            })
            .collect();
        for (&tri, diff) in low.f[first..last].iter().zip(deltas) {
            for (bary, r) in weights.into_iter().zip(diff) {
                eq.add(tri, bary, r, 0.55, limit);
            }
        }
    }
    let residual: Vec<_> = low
        .p
        .par_iter()
        .map(|&q| a.bvh.nearest(src, q).point - q)
        .collect();
    for (id, r) in residual.into_iter().enumerate() {
        eq.add([id as u32; 3], DVec3::X, r, 1.3, limit);
    }
    eq
}

fn valid(old: &Mesh, new: &Mesh, topo: &Topology) -> bool {
    for i in 0..old.f.len() {
        let n = cross(old.tri(i));
        let h = cross(new.tri(i));
        if h.dot(n) < 0.25 * n.length_squared() || h.normalize_or_zero().dot(n.normalize()) < 0.7 {
            return false;
        }
    }
    topo.compatible(&Graph::build(new).inspect(new, &Bvh::new(new)))
}

pub(super) fn optimize(m: &Mesh, a: &Analysis, p: Params, log: &mut Steps) -> Result<Mesh> {
    if p.budget >= m.f.len() {
        log.seed_triangles = m.f.len();
        log.route = "Original dentro del presupuesto".into();
        return Ok(m.clone());
    }
    let out = qem::relocate_geometry(m, p.budget)?;
    polish(m, a, p, log, out, "QEM libre")
}

pub(super) fn polish(
    m: &Mesh,
    a: &Analysis,
    p: Params,
    log: &mut Steps,
    out: Mesh,
    base: &str,
) -> Result<Mesh> {
    let mut result = polish_geometry(m, a, p, log, out, base)?;
    super::transfer::transfer(m, a, &mut result, false);
    Ok(result)
}

pub(super) fn polish_geometry(
    m: &Mesh,
    a: &Analysis,
    p: Params,
    log: &mut Steps,
    mut out: Mesh,
    base: &str,
) -> Result<Mesh> {
    log.seed_triangles = out.f.len();
    let mut probe: Vec<_> =
        m.p.iter()
            .step_by(m.p.len().div_ceil(125000).max(1))
            .copied()
            .collect();
    probe.extend(
        metrics::samples(m, (out.f.len() * 4).clamp(4096, 65000), 140921)
            .into_iter()
            .map(|(_, x)| x),
    );
    let graph = Graph::build(&out);
    let topo = graph.inspect(&out, &Bvh::new(&out));
    let mut local = vec![f64::INFINITY; out.p.len()];
    let mut feature = vec![0.0f64; out.p.len()];
    for (i, &tri) in out.f.iter().enumerate() {
        for (j, [u, v]) in edges(tri).into_iter().enumerate() {
            let d = out.p[u as usize].distance(out.p[v as usize]);
            for idx in [u as usize, v as usize] {
                local[idx] = local[idx].min(d);
                feature[idx] = feature[idx].max((graph.angles[i][j] as f64 / 70.).min(1.));
            }
        }
    }
    let mut eq = collect(m, a, &out, &probe, p);
    let mut iterations = 0;
    for _ in 0..5 {
        let motion: Vec<_> = eq
            .terms
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let damping = 1. - 0.66 * feature[i] * p.edges;
                (t.delta / t.mass.max(1e-12)).clamp_length_max(0.14 * local[i]) * damping
            })
            .collect();
        if motion.iter().all(|v| v.length() < 1e-12) {
            break;
        }
        let mut accepted = false;
        for factor in [0.94, 0.47, 0.19] {
            let mut next = out.clone();
            for (v, &step) in next.p.iter_mut().zip(&motion) {
                *v += step * factor;
            }
            if !valid(&out, &next, &topo) {
                continue;
            }
            let candidate = collect(m, a, &next, &probe, p);
            if candidate.score(p) < eq.score(p) * 0.99999 && candidate.peak <= eq.peak * 1.005 {
                eq = candidate;
                out = next;
                iterations += 1;
                accepted = true;
                break;
            }
        }
        if !accepted {
            break;
        }
    }
    let unit = if iterations == 1 { "paso" } else { "pasos" };
    log.route = format!("{base} + ajuste bidireccional · {iterations} {unit}");
    if iterations == 0 {
        log.notes.push(
              "Se conservó la malla de partida del ajuste. Ningún paso mejoró el objetivo sin añadir defectos."
                .into(),
        );
    }
    Ok(out)
}

//! Prueba conservadora de inclusión en una envolvente de radio dado.
//! Para un único triángulo destino T, dist(., T) es convexa. Basta comprobar
//! las tres esquinas contra *ese mismo* T. Si no basta, bisecamos el lado mayor.
use crate::{
    mesh::*,
    spatial::{Bvh, Hit, closest},
};
use glam::DVec3;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Within,
    Exceeded,
    Unresolved,
    Sampled,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Witness {
    /// Si es true, el testigo pertenece al resultado y se proyecta al original.
    pub reverse: bool,
    pub face: usize,
    pub point: [f64; 3],
    pub normal: [f64; 3],
    pub opposite_face: usize,
    pub nearest: [f64; 3],
}

impl Witness {
    pub(super) fn new(reverse: bool, face: usize, point: DVec3, hit: Hit, m: &Mesh) -> Self {
        Self {
            reverse,
            face,
            point: point.to_array(),
            normal: m.normal(face).to_array(),
            opposite_face: hit.face,
            nearest: hit.point.to_array(),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Bound {
    pub verdict: Verdict,
    pub cells: usize,
    pub witness: f64,
    pub location: Option<Witness>,
}

impl Bound {
    fn record(&mut self, reverse: bool, face: usize, point: DVec3, hit: Hit, m: &Mesh) {
        let d = hit.d2.sqrt();
        if d > self.witness {
            self.witness = d;
            self.location = Some(Witness::new(reverse, face, point, hit, m));
        }
    }
}

pub fn verify(
    a: &Mesh,
    ba: &Bvh,
    b: &Mesh,
    bb: &Bvh,
    limit: f64,
    budget: usize,
    sampled: f64,
) -> Bound {
    verify_cached((a, ba, &[]), (b, bb, &[]), limit, budget, sampled)
}

/// Los índices opcionales corresponden al centro de cada cara de partida.
/// Son válidos solo durante una medición de ese par de mallas inmutables.
pub(super) fn verify_cached(
    (a, ba, ab): (&Mesh, &Bvh, &[usize]),
    (b, bb, ba_indices): (&Mesh, &Bvh, &[usize]),
    limit: f64,
    budget: usize,
    sampled: f64,
) -> Bound {
    let mut result = Bound {
        verdict: Verdict::Sampled,
        cells: 0,
        witness: sampled,
        location: None,
    };
    if sampled > limit {
        result.verdict = Verdict::Exceeded;
        return result;
    }
    if budget == 0 {
        return result;
    }
    let eps = a.bounds().diag() * 1e-12;
    let threshold = (limit - eps).max(0.).powi(2);
    let mut stack = Vec::new();
    for (m, t, index, reverse, roots) in [(a, b, bb, false, ab), (b, a, ba, true, ba_indices)] {
        for i in 0..m.f.len() {
            stack.push((m.tri(i), 0u8));
            while let Some((tri, depth)) = stack.pop() {
                if result.cells >= budget || depth > 42 {
                    result.verdict = Verdict::Unresolved;
                    return result;
                }
                result.cells += 1;
                let center = centroid(tri);
                let hit = if depth == 0
                    && let Some(&face) = roots.get(i)
                {
                    let (point, bary) = closest(center, t.tri(face));
                    Hit {
                        face,
                        point,
                        bary,
                        d2: point.distance_squared(center),
                    }
                } else {
                    index.nearest(t, center)
                };
                result.record(reverse, i, center, hit, m);
                if result.witness > limit {
                    result.verdict = Verdict::Exceeded;
                    return result;
                }
                let target = t.tri(hit.face);
                if tri
                    .iter()
                    .all(|&p| p.distance_squared(closest(p, target).0) <= threshold)
                {
                    continue;
                }
                let lengths = [0, 1, 2].map(|k| tri[k].distance_squared(tri[(k + 1) % 3]));
                let k = (0..3)
                    .max_by(|&i, &j| lengths[i].total_cmp(&lengths[j]))
                    .unwrap();
                let (x, y, z) = (tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]);
                let mid = (x + y) * 0.5;
                result.record(reverse, i, mid, index.nearest(t, mid), m);
                if result.witness > limit {
                    result.verdict = Verdict::Exceeded;
                    return result;
                }
                stack.push(([x, mid, z], depth + 1));
                stack.push(([mid, y, z], depth + 1));
            }
        }
    }
    result.verdict = Verdict::Within;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{SEED, Sample, generate};
    #[test]
    fn cached_and_direct_checks_visit_the_same_cells_and_keep_identical_witnesses() {
        let a = generate(Sample::Rounded, 12, SEED).unwrap();
        let b = generate(Sample::Rounded, 7, SEED).unwrap();
        let ba = Bvh::new(&a);
        let bb = Bvh::new(&b);
        let centers = |a: &Mesh, b: &Mesh, index: &Bvh| -> Vec<_> {
            (0..a.f.len())
                .map(|i| index.nearest(b, centroid(a.tri(i))).face)
                .collect()
        };
        let ab = centers(&a, &b, &bb);
        let rev = centers(&b, &a, &ba);
        for (limit, budget) in [
            (0., 300_000),
            (1., 1),
            (0.1, 100),
            (0.07, 500_000),
            (1., 500_000),
        ] {
            let first = verify(&a, &ba, &b, &bb, limit, budget, 0.);
            let second = verify_cached((&a, &ba, &ab), (&b, &bb, &rev), limit, budget, 0.);
            assert_eq!(
                serde_json::to_value(first).unwrap(),
                serde_json::to_value(second).unwrap()
            );
        }
    }
}

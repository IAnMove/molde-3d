//! Corrige unos pocos puntos fuera de cota antes de intentar la poda.
//! Trabaja sobre una copia. Las caras extra son temporales y deben recuperarse.
use super::*;

fn move_face(
    low: &mut Mesh,
    index: &Bvh,
    face: usize,
    from: DVec3,
    to: DVec3,
    radius: f64,
) -> bool {
    let ids = low.f[face].map(|v| v as usize);
    let g = Graph::build(low);
    let mut ring = Vec::new();
    for &v in &ids {
        ring.extend_from_slice(&g.vertex_faces[v]);
    }
    ring.sort_unstable();
    ring.dedup();
    if ring.len() > 64 {
        return false;
    }
    let faces: Vec<_> = ring.iter().map(|&i| low.f[i]).collect();
    let old = ids.map(|id| low.p[id]);
    let bary = closest(from, low.tri(face)).1;
    let weights = bary / bary.length_squared();
    let residual = to - from;
    let step = (1. - radius * 0.954 / residual.length()).clamp(0.035, 0.24);
    let bound = ids.map(|id| {
        g.vertex_faces[id]
            .iter()
            .flat_map(|&f| low.f[f])
            .map(|v| v as usize)
            .filter(|&v| v != id)
            .map(|v| low.p[v].distance(low.p[id]))
            .fold(f64::INFINITY, f64::min)
            * 0.15
    });
    let changes = PatchSet::new(index, low.f.len());
    for power in [1.0, 0.45] {
        for j in 0..3 {
            low.p[ids[j]] =
                old[j] + (residual * (weights[j] * step * power)).clamp_length_max(bound[j]);
        }
        let valid = ring.iter().all(|&fi| {
            let n = cross(low.tri(fi));
            n.dot(g.normals[fi]) > n.length() * 0.974 && n.length() > g.areas[fi] * 1.2
        });
        if valid && changes.clear(low, &ring, &faces) {
            return true;
        }
    }
    for j in 0..3 {
        low.p[ids[j]] = old[j];
    }
    false
}

pub(in crate::reconstruct) fn recover(
    original: &Mesh,
    analysis: &Analysis,
    low: &Mesh,
    radius: f64,
) -> Option<(Mesh, usize)> {
    // Solo se buscan defectos aislados. Un error grande necesita otra semilla.
    let mut attempt = low.clone();
    let mut moved = 0;
    let mut last = None;
    let mut visits = 0;
    let mut budget = 5_000_000_usize;
    let s = Surface {
        mesh: original,
        analysis,
        samples: original
            .p
            .iter()
            .step_by(original.p.len().div_ceil(48000).max(1))
            .copied()
            .collect(),
    };
    for _ in 0..=9 {
        let index = Bvh::new(&attempt);
        let audit = metrics::verify(
            &attempt,
            &index,
            original,
            &analysis.bvh,
            radius * 0.999,
            budget.min(2_500_000),
            0.,
        );
        budget = budget.saturating_sub(audit.cells);
        if audit.verdict == metrics::Verdict::Within {
            return Some((attempt, moved));
        }
        if audit.verdict != metrics::Verdict::Exceeded
            || audit.witness > radius * 1.35
            || budget == 0
        {
            return None;
        }
        let w = audit.location?;
        let (from, to, face) = if w.reverse {
            (w.nearest, w.point, w.opposite_face)
        } else {
            (w.point, w.nearest, w.face)
        };
        let from = DVec3::from_array(from);
        let to = DVec3::from_array(to);
        visits = if last == Some(face) { visits + 1 } else { 1 };
        last = Some(face);
        // Primero corregir un exceso pequeño. En caso de persistir, intentar
        // una división conforme sin quitar antes una arista en otra zona.
        if visits <= 2 && move_face(&mut attempt, &index, face, from, to, radius) {
            moved += 1;
            continue;
        }
        let cap = attempt.f.len() + 2;
        if cap > low.f.len() + 8 || insert(&s, &mut attempt, cap, Some((from, to))) == 0 {
            return None;
        }
        last = None;
    }
    None
}

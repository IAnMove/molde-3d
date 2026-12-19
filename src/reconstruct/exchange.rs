//! Redistribución local tras una semilla de QEM controlado.
//! Primero se deja una reserva. La desviación se mide sobre el original en las
//! dos direcciones. Una división edita simultáneamente las dos caras de una
//! arista. Los cambios de diagonal mantienen el número de triángulos.
//! Son decisiones discretas locales. El verificador independiente de métricas
//! sigue siendo el que determina si se satisface el objetivo.
mod peak;
mod repair;
use super::{Params, Steps, guard, relax};
use crate::{
    analysis::{Analysis, Graph, NONE},
    mesh::*,
    metrics,
    spatial::{Bvh, MovingBvh, closest, face_contact},
};
use anyhow::Result;
use glam::DVec3;
use rayon::prelude::*;
pub(super) use repair::recover;

struct Surface<'a> {
    mesh: &'a Mesh,
    analysis: &'a Analysis,
    samples: Vec<DVec3>,
}

#[derive(Default, Clone)]
struct Cell {
    targets: Vec<DVec3>,
    peak: f64,
    from: DVec3,
    to: DVec3,
}

impl Cell {
    fn observe(&mut self, from: DVec3, to: DVec3) {
        let e = from.distance_squared(to);
        if e > self.peak {
            self.peak = e;
            self.from = from;
            self.to = to;
        }
    }
}

fn probes([a, b, c]: Points) -> [DVec3; 7] {
    let center = (a + b + c) / 3.;
    [
        center,
        (a + b) * 0.5,
        (a + c) * 0.5,
        (b + c) * 0.5,
        a.lerp(center, 0.5),
        b.lerp(center, 0.5),
        c.lerp(center, 0.5),
    ]
}

impl Surface<'_> {
    fn project(&self, x: DVec3) -> DVec3 {
        self.analysis.bvh.nearest(self.mesh, x).point
    }

    fn assign(&self, low: &Mesh, index: &Bvh) -> Vec<Cell> {
        let mut cells = vec![Cell::default(); low.f.len()];
        // Reunión secuencial en orden de entrada para que el resultado no
        // dependa del número de hilos de Rayon.
        let hits: Vec<_> = self
            .samples
            .par_iter()
            .map(|&x| index.nearest(low, x))
            .collect();
        for (h, &x) in hits.into_iter().zip(&self.samples) {
            let cell = &mut cells[h.face];
            cell.targets.push(x);
            cell.observe(h.point, x);
        }
        cells.par_iter_mut().enumerate().for_each(|(i, cell)| {
            for p in probes(low.tri(i)) {
                cell.observe(p, self.project(p));
            }
        });
        cells
    }

    /// En cada parche comparamos los mismos testigos de entrada y volvemos a
    /// muestrear su superficie. Se penalizan el máximo y el error medio.
    fn cost(&self, patch: &[Points], targets: &[DVec3], stop: f64) -> f64 {
        let mut worst = 0_f64;
        let mut total = 0.;
        let mut n = 0;
        for &q in targets {
            let d = patch
                .iter()
                .map(|&tri| q.distance_squared(closest(q, tri).0))
                .fold(f64::INFINITY, f64::min);
            if d >= stop {
                return f64::INFINITY;
            }
            worst = worst.max(d);
            total += d;
            n += 1;
        }
        for &tri in patch {
            for p in probes(tri) {
                let d = self.analysis.bvh.nearest(self.mesh, p).d2;
                if d >= stop {
                    return f64::INFINITY;
                }
                worst = worst.max(d);
                total += d;
                n += 1;
            }
        }
        worst + 1.6 * total / n as f64
    }
}

fn order(cells: &[Cell]) -> Vec<usize> {
    let mut ids: Vec<_> = (0..cells.len()).collect();
    ids.sort_unstable_by(|&i, &j| cells[j].peak.total_cmp(&cells[i].peak).then(i.cmp(&j)));
    ids
}

fn valid_triangle(p: Points, n: DVec3) -> bool {
    let v = cross(p);
    let [a, b, c] = p;
    let longest = a
        .distance_squared(b)
        .max(a.distance_squared(c))
        .max(b.distance_squared(c));
    v.length() > longest * 0.015 && v.dot(n) > 0.42 * v.length()
}

/// Una pasada edita cada cara original como mucho una vez. La BVH contiene las
/// caras iniciales. Se descartan sus registros ya sustituidos y se comprueba
/// contra las caras nuevas de la misma pasada de forma explícita.
struct PatchSet {
    tree: MovingBvh,
    touched: Vec<bool>,
    created: Vec<(Tri, Points, Bounds)>,
}
impl PatchSet {
    fn new(index: &Bvh, n: usize) -> Self {
        Self {
            tree: MovingBvh::new(index),
            touched: vec![false; n],
            created: vec![],
        }
    }
    fn clear(&self, m: &Mesh, old: &[usize], faces: &[Tri]) -> bool {
        for (i, &tri) in faces.iter().enumerate() {
            let points = tri.map(|x| m.p[x as usize]);
            let region = Bounds::of(points);
            if faces[..i]
                .iter()
                .any(|&f| face_contact(tri, points, f, f.map(|v| m.p[v as usize])))
            {
                return false;
            }
            let mut ok = true;
            self.tree.query(region, |j| {
                if !ok || self.touched[j] || old.contains(&j) {
                    return;
                }
                let p = m.tri(j);
                if region.overlap(Bounds::of(p)) && face_contact(tri, points, m.f[j], p) {
                    ok = false;
                }
            });
            if !ok
                || self
                    .created
                    .iter()
                    .any(|&(f, p, b)| region.overlap(b) && face_contact(tri, points, f, p))
            {
                return false;
            }
        }
        true
    }
    fn apply(&mut self, m: &mut Mesh, old: &[usize], faces: &[Tri]) {
        for (i, &f) in faces.iter().enumerate() {
            if i < old.len() {
                self.touched[old[i]] = true;
                m.f[old[i]] = f;
            } else {
                m.face(f, crate::mesh::Surface::default());
            }
            let p = f.map(|v| m.p[v as usize]);
            self.created.push((f, p, Bounds::of(p)));
        }
    }
}

fn opposite(f: Tri, u: u32, v: u32) -> Option<u32> {
    (0..3)
        .find(|&k| f[k] == v && f[(k + 1) % 3] == u)
        .map(|k| f[(k + 2) % 3])
}

fn insert(s: &Surface<'_>, m: &mut Mesh, budget: usize, focus: Option<(DVec3, DVec3)>) -> usize {
    let n = m.f.len();
    let graph = Graph::build(m);
    let index = Bvh::new(m);
    let mut edit = PatchSet::new(&index, n);
    let mut cells = s.assign(m, &index);
    let ids = if let Some((from, to)) = focus {
        let loc = index.nearest(m, from);
        let c = &mut cells[loc.face];
        c.from = loc.point;
        c.to = to;
        c.peak = loc.point.distance_squared(to);
        c.targets.push(to);
        vec![loc.face]
    } else {
        order(&cells)
    };
    for i in ids {
        if m.f.len() + 2 > budget {
            break;
        }
        if edit.touched[i] || cells[i].peak <= 0. {
            continue;
        }
        let f = m.f[i];
        let tri = m.tri(i);
        let point = cells[i].from;
        let (_, w) = closest(point, tri);
        let k = (0..3).min_by(|&u, &v| w[u].total_cmp(&w[v])).unwrap();
        let [a, b, c] = [f[(k + 1) % 3], f[(k + 2) % 3], f[k]];
        let id = m.p.len() as u32;
        let mut old = vec![i];
        let mut targets = cells[i].targets.clone();
        let mut parents = vec![tri];
        let mut normals = vec![graph.normals[i]; 3];
        let (faces, start) = if w[k] > 0.12 {
            (vec![[a, b, id], [b, c, id], [c, a, id]], point)
        } else {
            let j = graph.adj[i][(k + 1) % 3];
            if j == NONE || edit.touched[j] {
                continue;
            }
            let Some(d) = opposite(m.f[j], a, b) else {
                continue;
            };
            parents.push(m.tri(j));
            old.push(j);
            targets.extend_from_slice(&cells[j].targets);
            normals[2] = graph.normals[j];
            normals.push(graph.normals[j]);
            let u = m.p[a as usize];
            let v = m.p[b as usize];
            let alpha = ((point - u).dot(v - u) / (v - u).length_squared()).clamp(0.23, 0.77);
            (
                vec![[a, id, c], [id, b, c], [b, id, d], [id, a, d]],
                u.lerp(v, alpha),
            )
        };
        let mut base = s.cost(&parents, &targets, f64::INFINITY);
        if focus.is_some() {
            base = base.max(cells[i].peak);
        }
        if base <= 0. {
            continue;
        }
        let max_step = parents
            .iter()
            .map(|t| cross(*t).length().sqrt())
            .fold(f64::INFINITY, f64::min)
            * 0.6;
        let mut best = base * 0.995;
        let mut winner = None;
        let tangent = s.project(start) - start;
        let peak = cells[i].to - point;
        let v = m.vertex(start);
        let moves = [
            tangent,
            peak * 0.85,
            tangent * 0.55,
            (tangent + peak) * 0.55,
            peak * 0.55,
            peak * 0.32,
            tangent * 0.32,
            peak,
        ];
        let choices = if focus.is_some() { moves.len() } else { 4 };
        for motion in moves.into_iter().take(choices) {
            let candidate = start + motion.clamp_length_max(max_step);
            m.p[v as usize] = candidate;
            let patch: Vec<_> = faces.iter().map(|t| t.map(|x| m.p[x as usize])).collect();
            if !patch
                .iter()
                .zip(&normals)
                .all(|(&p, &n)| valid_triangle(p, n))
            {
                continue;
            }
            let mut score =
                s.cost(&patch, &targets, best) + candidate.distance_squared(s.project(candidate));
            if focus.is_some() && score < best {
                score = score.max(peak::worst(s, &patch, best));
            }
            if score < best && edit.clear(m, &old, &faces) {
                best = score;
                winner = Some(candidate);
            }
        }
        if let Some(q) = winner {
            m.p[v as usize] = q;
            edit.apply(m, &old, &faces);
        } else {
            m.p.pop();
        }
    }
    (m.f.len() - n) / 2
}

fn swap_diagonals(s: &Surface<'_>, m: &mut Mesh, p: Params) -> usize {
    let graph = Graph::build(m);
    let bvh = Bvh::new(m);
    let mut edit = PatchSet::new(&bvh, m.f.len());
    let cells = s.assign(m, &bvh);
    let mut count = 0;
    let mut changed = vec![false; m.p.len()];
    let stop = m.f.len().div_ceil(14).min(1000);
    for i in order(&cells)
        .into_iter()
        .take((m.f.len() / 2).clamp(64, 16000))
    {
        if count >= stop {
            break;
        }
        if edit.touched[i] || cells[i].peak <= 0. {
            continue;
        }
        let f = m.f[i];
        if f.iter().any(|&x| changed[x as usize]) {
            continue;
        }
        let mut best = None;
        let mut gain = 0.;
        for k in 0..3 {
            let j = graph.adj[i][k];
            if j == NONE || edit.touched[j] || graph.angles[i][k] as f64 > 75. - 42. * p.edges {
                continue;
            }
            let [u, v, w] = [f[k], f[(k + 1) % 3], f[(k + 2) % 3]];
            let Some(x) = opposite(m.f[j], u, v) else {
                continue;
            };
            if changed[x as usize]
                || graph.vertex_faces[w as usize]
                    .iter()
                    .any(|&id| m.f[id].contains(&x))
            {
                continue;
            }
            let faces = [[w, u, x], [w, x, v]];
            let patch = faces.map(|t| t.map(|x| m.p[x as usize]));
            let n = (graph.normals[i] + graph.normals[j]).normalize_or_zero();
            if !patch.iter().all(|&tri| valid_triangle(tri, n)) {
                continue;
            }
            let mut q = cells[i].targets.clone();
            q.extend_from_slice(&cells[j].targets);
            let before = s.cost(&[m.tri(i), m.tri(j)], &q, f64::INFINITY);
            let after = s.cost(&patch, &q, before);
            if after < before * 0.88 && before - after > gain && edit.clear(m, &[i, j], &faces) {
                best = Some((j, faces));
                gain = before - after;
            }
        }
        if let Some((j, faces)) = best {
            for &id in faces.iter().flatten() {
                changed[id as usize] = true;
            }
            edit.apply(m, &[i, j], &faces);
            count += 1;
        }
    }
    count
}

pub(super) fn optimize(
    m: &Mesh,
    a: &Analysis,
    p: Params,
    log: &mut Steps,
    history: Option<&guard::History>,
    peaks: bool,
) -> Result<Mesh> {
    if p.budget >= m.f.len() {
        log.route = "Original dentro del presupuesto".into();
        return Ok(m.clone());
    }
    if !a.topology.clean() || a.topology.boundary_edges > 0 {
        log.notes.push("El intercambio requiere una entrada cerrada y limpia. Se usó QEM libre con ajuste y se mantienen las advertencias de la entrada.".into());
        return relax::optimize(m, a, p, log);
    }
    let reserve = ((p.budget as f64 * (0.03 + 0.07 * p.detail)).round() as usize / 2).min(768);
    let budget = p.budget.saturating_sub(reserve * 2).max(4).min(p.budget);
    let seed = guard::reduce(m, a, Params { budget, ..p }, log, false, history)?;
    let start = seed.f.len();
    if start == m.f.len() {
        return Ok(m.clone());
    }
    let mut samples: Vec<_> =
        m.p.iter()
            .step_by(m.p.len().div_ceil(130000).max(1))
            .copied()
            .collect();
    samples.extend(
        (0..m.f.len())
            .step_by(m.f.len().div_ceil(90000).max(1))
            .map(|i| centroid(m.tri(i))),
    );
    samples.extend(
        metrics::samples(m, (p.budget * 3).clamp(4096, 65000), 37427)
            .into_iter()
            .map(|(_, x)| x),
    );
    let s = Surface {
        mesh: m,
        analysis: a,
        samples,
    };
    let mut out = seed.clone();
    let added = if start + 2 <= p.budget {
        insert(&s, &mut out, p.budget, None)
    } else {
        0
    };
    let swaps = swap_diagonals(&s, &mut out, p);
    let topo = Graph::build(&out).inspect(&out, &Bvh::new(&out));
    let edited = a.topology.compatible(&topo);
    if !edited {
        out = seed;
        log.notes
            .push("Se descartaron los cambios locales por alterar la topología.".into());
    } else {
        log.notes.push(format!(
            "{added} divisiones por desviación y {swaps} cambios de diagonal aceptados."
        ));
        log.inserted = added;
        log.projected = added;
    }
    let mut result = relax::polish_geometry(m, a, p, log, out, "QEM + redistribución")?;
    if peaks {
        let count = peak::optimize(&s, &mut result, p);
        log.notes.push(format!(
            "{count} ajustes locales aceptados para reducir los picos de distancia."
        ));
        if count > 0 {
            log.route.push_str(" · picos");
        }
        peak::reassign(&s, &mut result, p, log)?;
    }
    super::transfer::transfer(m, a, &mut result, false);
    log.seed_triangles = start;
    if !edited {
        log.route = log.route.replace(" + redistribución", " controlado");
    }
    if start > p.budget {
        result.warn("Las restricciones bloquearon la reducción antes de recuperar la reserva.");
    }
    Ok(result)
}

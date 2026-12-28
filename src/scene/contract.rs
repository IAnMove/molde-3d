//! Contracciones de arista sobre la malla original. Se conserva una esquina
//! original por cada lado de la costura, incluyendo las influencias de huesos.
//! Antes de modificar el anillo se valida la condición de enlace y su orientación.
//! El coste de prioridad es QEM clásico más términos de atributos.
use super::quality::{Reference, key};
use crate::mesh::{Tri, cross};
use glam::DVec3;
use meshopt::SimplifyVertex as Flag;
use rayon::prelude::*;
use std::collections::HashMap;

const GONE: u32 = u32::MAX;
/// Cada vértice que se retira y cada centro de cara original tienen una
/// cara de apoyo. Si cambia, se busca otro apoyo en el anillo local. Los
/// pesos baricéntricos se comprueban en todas las poses, no solo en reposo.
struct Supports<'a> {
    coverage: Option<super::coverage::Coverage>,
    tree: Option<crate::spatial::MovingBvh>,
    reference: &'a Reference<'a>,
    by_face: Vec<Vec<Tri>>,
    patches: Vec<(usize, Tri)>,
    pending: Vec<(usize, Tri)>,
    tolerance2: f64,
    pose_limit: Vec<f64>,
    reproject: bool,
}
impl<'a> Supports<'a> {
    fn new(reference: &'a Reference<'a>, cfg: &super::Config) -> Self {
        let pose_limit = reference
            .poses
            .iter()
            .map(|pose| {
                let diag = crate::mesh::Bounds::of(pose.p.iter().copied())
                    .diag()
                    .max(1e-12);
                (diag * cfg.motion_error / 100.).powi(2)
            })
            .collect();
        let adaptive = cfg.strategy == super::Strategy::Adaptive;
        Self {
            reference,
            tree: (cfg.strategy == super::Strategy::Guarded || adaptive)
                .then(|| crate::spatial::MovingBvh::new(&reference.tree)),
            coverage: (adaptive && reference.source.f.len() >= 180)
                .then(|| super::coverage::Coverage::new(&reference.source, cfg)),
            by_face: reference.source.f.iter().map(|&f| vec![f]).collect(),
            patches: Vec::new(),
            pending: Vec::new(),
            pose_limit,
            reproject: cfg.reproject,
            tolerance2: (reference.source.bounds().diag().max(1e-12) * cfg.error / 100.).powi(2),
        }
    }
    fn motion(&self, point: Tri, face: Tri, weight: DVec3) -> bool {
        for (pose, &threshold) in self.reference.poses.iter().zip(&self.pose_limit) {
            let [a, b, c] = face.map(|v| pose.p[v as usize]);
            let p = crate::mesh::centroid(point.map(|v| pose.p[v as usize]));
            let q = a * weight.x + b * weight.y + c * weight.z;
            if p.distance_squared(q) > threshold
                && (!self.reproject
                    || p.distance_squared(crate::spatial::closest(p, [a, b, c]).0) > threshold)
            {
                return false;
            }
        }
        true
    }
    fn assign(&mut self, point: Tri) -> bool {
        let coords = &self.reference.source.p;
        let p = crate::mesh::centroid(point.map(|v| coords[v as usize]));
        let mut best = None;
        let mut max = self.tolerance2;
        for &(id, face) in &self.patches {
            let (q, w) = crate::spatial::closest(p, face.map(|v| coords[v as usize]));
            let d = q.distance_squared(p);
            if d <= max && self.motion(point, face, w) {
                best = Some(id);
                max = d;
            }
        }
        if let Some(id) = best {
            self.pending.push((id, point));
            true
        } else {
            false
        }
    }
    fn accept(&mut self, g: &Graph<'_>, c: Candidate) -> bool {
        let Candidate { u, edge } = c;
        let v = edge.v;
        self.pending.clear();
        self.patches.clear();
        let original = &self.reference.source;
        for &face in &g.stars[u as usize] {
            let mut corners = g.triangles[face as usize];
            let ids = corners.map(|i| g.canonical[i as usize]);
            if ids.contains(&v) {
                continue;
            }
            let k = ids.iter().position(|&i| i == u).unwrap();
            corners[k] = edge.pair(corners[k]).unwrap();
            let p = crate::mesh::centroid(corners.map(|i| original.p[i as usize]));
            let hit = self.reference.tree.nearest(original, p);
            if hit.d2 > self.tolerance2 || !self.motion(corners, original.f[hit.face], hit.bary) {
                return false;
            }
            self.patches.push((face as usize, corners));
        }
        if let Some(tree) = &self.tree
            && !no_new_contacts(g, original, tree, u, &self.patches)
        {
            return false;
        }
        let changed = self.patches.len();
        for &face in &g.stars[v as usize] {
            let corners = g.triangles[face as usize];
            if !corners.iter().any(|&a| g.canonical[a as usize] == u) {
                self.patches.push((face as usize, corners));
            }
        }
        for k in 0..2 {
            let p = edge.corners[k][0];
            if p != GONE && (k == 0 || p != edge.corners[0][0]) && !self.assign([p; 3]) {
                return false;
            }
        }
        for &f in &g.stars[u as usize] {
            let id = f as usize;
            for k in 0..self.by_face[id].len() {
                let witness = self.by_face[id][k];
                if !self.assign(witness) {
                    return false;
                }
            }
        }
        if let Some(mask) = &mut self.coverage
            && !mask.accept(&g.stars[u as usize], &g.triangles, &self.patches[..changed])
        {
            return false;
        }
        for &f in &g.stars[u as usize] {
            self.by_face[f as usize].clear();
        }
        for &(face, witness) in &self.pending {
            self.by_face[face].push(witness);
        }
        true
    }
}

// Antes de cambiar la estrella, descarta contactos con caras ajenas y
// entre las propias caras modificadas. El par se identifica por las dos
// caras de procedencia. Un contacto del original puede subsistir o desaparecer.
fn contact(g: &Graph<'_>, src: &crate::mesh::Mesh, a: Tri, b: Tri) -> bool {
    let f = a.map(|i| g.canonical[i as usize]);
    let h = b.map(|i| g.canonical[i as usize]);
    let fa = f.map(|i| src.p[i as usize]);
    let fb = h.map(|i| src.p[i as usize]);
    if !crate::mesh::Bounds::of(fa).overlap(crate::mesh::Bounds::of(fb))
        || cross(fa).length_squared() <= 1e-40
        || cross(fb).length_squared() <= 1e-40
    {
        return false;
    }
    crate::spatial::face_contact(f, fa, h, fb)
}
fn no_new_contacts(
    g: &Graph<'_>,
    src: &crate::mesh::Mesh,
    tree: &crate::spatial::MovingBvh,
    u: u32,
    changed: &[(usize, Tri)],
) -> bool {
    for (offset, &(i, a)) in changed.iter().enumerate() {
        let mut good = true;
        let region = crate::mesh::Bounds::of(a.map(|v| src.p[v as usize]));
        let added =
            |j: usize, b: Tri| contact(g, src, a, b) && !contact(g, src, src.f[i], src.f[j]);
        tree.query(region, |j| {
            let b = g.triangles[j];
            if good
                && b[0] != GONE
                && !b.iter().any(|&v| g.canonical[v as usize] == u)
                && added(j, b)
            {
                good = false;
            }
        });
        if !good || changed[..offset].iter().any(|&(j, b)| added(j, b)) {
            return false;
        }
    }
    true
}

#[derive(Clone, Copy, Default)]
struct Quadratic([f64; 10]);
impl Quadratic {
    fn plane(&mut self, n: DVec3, x: DVec3, weight: f64) {
        let [a, b, c] = n.to_array();
        let d = -n.dot(x);
        let terms = [
            a * a,
            2. * a * b,
            2. * a * c,
            2. * a * d,
            b * b,
            2. * b * c,
            2. * b * d,
            c * c,
            2. * c * d,
            d * d,
        ];
        for (i, v) in terms.into_iter().enumerate() {
            self.0[i] += v * weight;
        }
    }
    fn eval(&self, x: DVec3) -> f64 {
        let [a, b, c, d, e, f, g, h, i, j] = self.0;
        (x.x * (a * x.x + b * x.y + c * x.z + d)
            + x.y * (e * x.y + f * x.z + g)
            + x.z * (h * x.z + i)
            + j)
            .max(0.)
    }
    fn add(&mut self, q: Self) {
        for (i, v) in q.0.into_iter().enumerate() {
            self.0[i] += v;
        }
    }
}
#[derive(Clone, Copy)]
struct Edge {
    v: u32,
    // Dos orientaciones de una arista, cada una con su esquina de textura.
    corners: [[u32; 2]; 2],
    opposite: [u32; 2],
    winding: [i8; 2],
    cost: f64,
}
impl Edge {
    fn new(v: u32) -> Self {
        Self {
            v,
            corners: [[GONE; 2]; 2],
            opposite: [GONE; 2],
            winding: [0; 2],
            cost: 0.,
        }
    }
    fn pair(&self, u: u32) -> Option<u32> {
        if self.corners[0][0] == u {
            Some(self.corners[0][1])
        } else if self.corners[1][0] == u {
            Some(self.corners[1][1])
        } else {
            None
        }
    }
    fn outer(&self) -> bool {
        self.opposite.contains(&GONE)
    }
}
#[derive(Clone, Copy)]
struct Candidate {
    u: u32,
    edge: Edge,
}
struct Graph<'a> {
    canonical: Vec<u32>,
    triangles: Vec<Tri>,
    stars: Vec<Vec<u32>>,
    quadrics: Vec<Quadratic>,
    priority: Vec<f32>,
    positions: Vec<DVec3>,
    locked: Vec<bool>,
    denied: Vec<Vec<u32>>,
    no_outer: bool,
    uv_limit2: Option<f64>,
    fields: &'a [f32],
    weights: &'a [f32],
    uv: Option<&'a [[f32; 2]]>,
    count: usize,
}
impl<'a> Graph<'a> {
    fn new(input: &'a Input<'_>, flags: &[Flag], cfg: &super::Config) -> Self {
        let m = &input.reference.source;
        let borders = input.borders;
        let n = m.p.len();
        let bounds = m.bounds();
        let d = bounds.diag().max(1e-12);
        let positions =
            m.p.iter()
                .map(|&p| (p - bounds.center()) / d)
                .collect::<Vec<_>>();
        let mut ids = HashMap::<[u32; 3], u32>::new();
        let mut canonical = Vec::with_capacity(n);
        let mut locked = vec![false; n];
        let mut stars = vec![Vec::<u32>::new(); n];
        let mut quadrics = vec![Quadratic::default(); n];
        for (i, p) in m.p.iter().enumerate() {
            let v = *ids.entry(key(p.as_vec3().to_array())).or_insert(i as u32);
            canonical.push(v);
            locked[v as usize] |= flags[i].contains(Flag::Lock);
        }
        let mut edges = HashMap::<[u32; 2], (i32, u32, u32)>::with_capacity(m.f.len() * 2);
        for (j, tri) in m.f.iter().enumerate() {
            let face = tri.map(|a| canonical[a as usize]);
            let p = face.map(|a| positions[a as usize]);
            let normal = cross(p);
            let area = normal.length();
            for k in 0..3 {
                let u = face[k] as usize;
                if area <= 1e-17 {
                    locked[u] = true;
                } else {
                    quadrics[u].plane(normal / area, p[0], 1.);
                }
                stars[u].push(j as u32);
                let a = face[k];
                let b = face[(k + 1) % 3];
                let info = edges
                    .entry([a.min(b), a.max(b)])
                    .or_insert((0, 0, face[(k + 2) % 3]));
                info.0 += if a < b { 1 } else { -1 };
                info.1 += 1;
            }
        }
        let priority = input
            .focus
            .map(|f| f.weights(&positions))
            .unwrap_or_default();
        // Orden fijo para generar exactamente la misma cola en cada ejecución.
        let mut exceptional = edges
            .into_iter()
            .filter(|(_, info)| info.1 != 2 || info.0 != 0)
            .collect::<Vec<_>>();
        exceptional.sort_unstable_by_key(|e| e.0);
        let mut boundary_degree = vec![0u32; n];
        for ([a, b], (_, number, c)) in exceptional {
            let (i, j) = (a as usize, b as usize);
            if number != 1 || borders {
                locked[i] = true;
                locked[j] = true;
                continue;
            }
            boundary_degree[i] += 1;
            boundary_degree[j] += 1;
            let v = positions[j] - positions[i];
            let normal = v
                .cross(positions[c as usize] - positions[i])
                .cross(v)
                .normalize_or_zero();
            for k in [i, j] {
                quadrics[k].plane(normal, positions[i], 6.);
            }
        }
        for (i, k) in boundary_degree.into_iter().enumerate() {
            if k != 0 && k != 2 {
                locked[i] = true;
            }
        }
        Self {
            canonical,
            triangles: m.f.clone(),
            stars,
            quadrics,
            priority,
            positions,
            locked,
            no_outer: borders,
            uv_limit2: cfg.uv_seam.map(|px| (px / 1024.).powi(2)),
            denied: vec![Vec::new(); n],
            fields: input.fields,
            weights: input.weights,
            uv: input.uv,
            count: m.f.len(),
        }
    }
    fn ring(&self, u: u32, edges: &mut Vec<Edge>) -> Option<bool> {
        edges.clear();
        let star = &self.stars[u as usize];
        if star.is_empty() || star.len() > 96 || self.locked[u as usize] {
            return None;
        }
        for &face in star {
            let tri = self.triangles[face as usize];
            let k = tri.iter().position(|&i| self.canonical[i as usize] == u)?;
            let winding = if let (Some(uv), Some(_)) = (self.uv, self.uv_limit2) {
                let [a, b, c] = tri.map(|x| glam::Vec2::from_array(uv[x as usize]).as_dvec2());
                let area = (b - a).perp_dot(c - a);
                if area.abs() < 1e-14 {
                    0
                } else if area > 0. {
                    1
                } else {
                    -1
                }
            } else {
                0
            };
            for side in 0..2 {
                let v0 = tri[(k + 1 + side) % 3];
                let v = self.canonical[v0 as usize];
                let w = self.canonical[tri[(k + 2 - side) % 3] as usize];
                if v == u || w == u || w == v {
                    return None;
                }
                let edge = if let Some(i) = edges.iter().position(|e| e.v == v) {
                    &mut edges[i]
                } else {
                    edges.push(Edge::new(v));
                    edges.last_mut()?
                };
                if edge.opposite[side] != GONE {
                    return None;
                }
                edge.corners[side] = [tri[k], v0];
                edge.opposite[side] = w;
                edge.winding[side] = winding;
            }
        }
        let outer = edges.iter().filter(|e| e.outer()).count();
        if outer == 0 {
            Some(false)
        } else if outer == 2 && !self.no_outer && star.len() >= 2 {
            Some(true)
        } else {
            None
        }
    }
    fn cost(&self, u: u32, e: &Edge) -> f64 {
        let x = self.positions[u as usize];
        let y = self.positions[e.v as usize];
        let mut cost = self.quadrics[u as usize].eval(y) + 0.002 * x.distance_squared(y);
        let stride = self.weights.len();
        for [a, b] in e.corners {
            if a == GONE {
                continue;
            }
            for (i, &w) in self.weights.iter().enumerate() {
                let av = self.fields[a as usize * stride + i];
                let bv = self.fields[b as usize * stride + i];
                let delta = (av - bv) * w;
                cost += 0.12 * f64::from(delta * delta);
            }
        }
        if let Some(&priority) = self.priority.get(u as usize) {
            cost *= 1. + f64::from(priority);
        }
        cost
    }
    // Un vértice solo puede desaparecer si las dos estrellas comparten
    // exactamente el enlace de su arista. También se descarta un tetraedro
    // que quedaría reducido a dos caras superpuestas.
    fn legal(&self, u: u32, e: &Edge, neighbors: &[Edge]) -> bool {
        let v = e.v;
        if e.opposite[0] == e.opposite[1] {
            return false;
        }
        if !e.outer()
            && ((e.corners[0][0] == e.corners[1][0]) != (e.corners[0][1] == e.corners[1][1]))
        {
            return false;
        }
        if let (Some(uv), Some(limit2)) = (self.uv, self.uv_limit2)
            && !uv_preserved(uv, limit2, e, neighbors)
        {
            return false;
        }
        let mut opposite_face = false;
        for &face in &self.stars[v as usize] {
            let ids = self.triangles[face as usize].map(|i| self.canonical[i as usize]);
            if ids.contains(&u) {
                continue;
            }
            if ids.contains(&e.opposite[0]) && ids.contains(&e.opposite[1]) {
                opposite_face = true;
            }
            for j in ids {
                if j != v && !e.opposite.contains(&j) && neighbors.iter().any(|entry| entry.v == j)
                {
                    return false;
                }
            }
        }
        let mut changed = false;
        for &face in &self.stars[u as usize] {
            let tri = self.triangles[face as usize];
            let ids = tri.map(|a| self.canonical[a as usize]);
            if ids.contains(&v) {
                continue;
            }
            if opposite_face && ids.contains(&e.opposite[0]) && ids.contains(&e.opposite[1]) {
                return false;
            }
            let i = ids.iter().position(|&a| a == u).unwrap();
            let Some(replacement) = e.pair(tri[i]) else {
                return false;
            };
            let mut corners = tri;
            corners[i] = replacement;
            let source = cross(tri.map(|a| self.positions[a as usize]));
            let target = cross(corners.map(|a| self.positions[a as usize]));
            if source.dot(target)
                <= 0.08 * (source.length_squared() * target.length_squared()).sqrt()
            {
                return false;
            }
            if let Some(uv) = self.uv {
                let area = |f: Tri| {
                    let [a, b, c] = f.map(|a| glam::Vec2::from_array(uv[a as usize]).as_dvec2());
                    (b - a).perp_dot(c - a)
                };
                let a = area(tri);
                let b = area(corners);
                if a.abs() > 1e-14 && (a * b <= 0. || b.abs() < a.abs() * 0.02) {
                    return false;
                }
            }
            changed = true;
        }
        changed || (e.outer() && self.stars[v as usize].len() > 1)
    }
    fn best(&self, u: u32, edges: &mut Vec<Edge>) -> Option<Candidate> {
        let outer = self.ring(u, edges)?;
        if edges.len() < 2 {
            return None;
        }
        for e in edges.iter_mut() {
            e.cost = self.cost(u, e);
        }
        edges.sort_unstable_by(|a, b| a.cost.total_cmp(&b.cost).then_with(|| a.v.cmp(&b.v)));
        for &edge in edges.iter() {
            if outer == edge.outer()
                && !self.denied[u as usize].contains(&edge.v)
                && self.legal(u, &edge, edges)
            {
                return Some(Candidate { u, edge });
            }
        }
        None
    }
    fn apply(&mut self, c: Candidate, busy: &mut [bool], supports: Option<&mut Supports<'_>>) {
        let Candidate { u, edge } = c;
        let v = edge.v;
        let qu = self.quadrics[u as usize];
        self.quadrics[v as usize].add(qu);
        let faces = std::mem::take(&mut self.stars[u as usize]);
        let revisit = supports.as_ref().is_some_and(|s| s.reproject);
        for &id in &faces {
            let face = &mut self.triangles[id as usize];
            let ids = face.map(|i| self.canonical[i as usize]);
            for i in ids {
                busy[i as usize] = true;
                // Una arista descartada antes puede volver a ser viable al
                // cambiar las caras de apoyo que hay a su alrededor.
                if revisit {
                    self.denied[i as usize].clear();
                }
            }
            if ids.contains(&v) {
                for j in ids {
                    if j != u {
                        let star = &mut self.stars[j as usize];
                        if let Some(k) = star.iter().position(|&x| x == id) {
                            star.swap_remove(k);
                        }
                    }
                }
                *face = [GONE; 3];
                self.count -= 1;
            } else {
                let i = ids.iter().position(|&a| a == u).unwrap();
                face[i] = edge.pair(face[i]).unwrap();
                self.stars[v as usize].push(id);
            }
        }
        if let Some(s) = supports
            && let Some(tree) = &mut s.tree
        {
            let changed = faces.into_iter().map(|v| v as usize).collect::<Vec<_>>();
            tree.update(&self.triangles, &s.reference.source.p, &changed);
        }
    }
    fn solve(
        &mut self,
        target: usize,
        mut supports: Option<Supports<'_>>,
        adaptive: bool,
        history: &mut Stream,
    ) {
        let mut active = (0..self.stars.len() as u32)
            .filter(|&i| !self.stars[i as usize].is_empty() && !self.locked[i as usize])
            .collect::<Vec<_>>();
        let mut busy = vec![false; self.stars.len()];
        // En una vuelta solo se ejecutan contracciones cuyas estrellas
        // siguen intactas. Las prioridades se recalculan en la siguiente.
        while self.count > target && !active.is_empty() {
            let mut queue = if active.len() > 8_000 {
                active
                    .par_iter()
                    .map_init(|| Vec::with_capacity(16), |edges, &u| self.best(u, edges))
                    .flatten()
                    .collect::<Vec<_>>()
            } else {
                let mut edges = Vec::with_capacity(16);
                active
                    .iter()
                    .filter_map(|&u| self.best(u, &mut edges))
                    .collect()
            };
            queue.sort_unstable_by(|a, b| {
                a.edge
                    .cost
                    .total_cmp(&b.edge.cost)
                    .then_with(|| a.u.cmp(&b.u))
            });
            busy.fill(false);
            if queue.is_empty() {
                break;
            }
            // Reordenar antes de ejecutar el extremo caro de cada tanda
            // permite conservar crestas mientras queden tramos lisos.
            if adaptive && queue.len() > 25 {
                queue.truncate(queue.len().div_ceil(3));
            }
            for c in queue {
                if busy[c.u as usize] || busy[c.edge.v as usize] {
                    continue;
                }
                if self.count <= target {
                    break;
                }
                if let Some(s) = &mut supports
                    && !s.accept(self, c)
                {
                    self.denied[c.u as usize].push(c.edge.v);
                    continue;
                }
                history.remember(&self.triangles, &self.stars[c.u as usize]);
                self.apply(c, &mut busy, supports.as_mut());
            }
            active.retain(|&i| !self.stars[i as usize].is_empty());
        }
        history.triangles = std::mem::take(&mut self.triangles);
        history.count = self.count;
    }
}

/// Conserva una única secuencia progresiva. Si un nivel no pasa la
/// evaluación, deshace contracciones completas sin calcular de nuevo el
/// orden, los apoyos, las intersecciones ni las nueve máscaras.
#[derive(Default)]
pub(super) struct Stream {
    locks: usize,
    count: usize,
    triangles: Vec<Tri>,
    saved: Vec<(u32, Tri)>,
    steps: Vec<usize>,
    applied: usize,
}
impl Stream {
    pub fn has_more_than(&self, target: usize) -> bool {
        self.count + 1 >= target && !self.triangles.is_empty()
    }
    fn remember(&mut self, faces: &[Tri], star: &[u32]) {
        self.steps.push(self.saved.len());
        self.applied = self.steps.len();
        self.saved
            .extend(star.iter().map(|&id| (id, faces[id as usize])));
    }
    // Swap only the affected stars. The same slots hold the redo information
    // after undoing a collapse, so testing a finer interval needs no graph copy.
    fn swap_step(&mut self, step: usize) {
        let start = self.steps[step];
        let end = self
            .steps
            .get(step + 1)
            .copied()
            .unwrap_or(self.saved.len());
        for (id, old) in &mut self.saved[start..end] {
            let face = &mut self.triangles[*id as usize];
            self.count += usize::from(face[0] == GONE);
            self.count -= usize::from(old[0] == GONE);
            std::mem::swap(face, old);
        }
    }
    pub(super) fn level(&mut self, target: usize) -> Vec<u32> {
        while self.count > target && self.applied < self.steps.len() {
            self.swap_step(self.applied);
            self.applied += 1;
        }
        while self.count + 1 < target && self.applied > 0 {
            self.applied -= 1;
            self.swap_step(self.applied);
        }
        let mut output = Vec::with_capacity(self.count * 3);
        for f in &self.triangles {
            if f[0] != GONE {
                output.extend(f);
            }
        }
        output
    }
}

pub(super) struct Input<'a> {
    pub reference: &'a Reference<'a>,
    pub fields: &'a [f32],
    pub weights: &'a [f32],
    pub uv: Option<&'a [[f32; 2]]>,
    pub focus: Option<super::Focus>,
    pub borders: bool,
}
impl Input<'_> {
    pub fn contract(
        &self,
        flags: &[Flag],
        target: usize,
        cfg: &super::Config,
        stream: &mut Stream,
    ) -> Vec<u32> {
        let locks = flags.iter().filter(|f| f.contains(Flag::Lock)).count();
        if stream.triangles.is_empty() || stream.locks != locks {
            *stream = Stream {
                locks,
                ..Stream::default()
            };
            let track = matches!(
                cfg.strategy,
                super::Strategy::Tracked | super::Strategy::Guarded | super::Strategy::Adaptive
            )
            .then(|| Supports::new(self.reference, cfg));
            Graph::new(self, flags, cfg).solve(
                target,
                track,
                cfg.strategy == super::Strategy::Adaptive,
                stream,
            );
        }
        stream.level(target)
    }
}

// El signo de las áreas UV por sí solo no evita que el contorno de una isla
// avance sobre otra. Limitamos por separado el desvío de cada uno de los
// dos lados de una costura. Cada distancia se mide en la parametrización
// de su propia esquina (misma unidad que TEXCOORD_0).
fn chart_border(edge: &Edge, uv: &[[f32; 2]]) -> bool {
    edge.outer()
        || (0..2).any(|k| uv[edge.corners[0][k] as usize] != uv[edge.corners[1][k] as usize])
}
fn uv_preserved(uv: &[[f32; 2]], limit2: f64, collapse: &Edge, ring: &[Edge]) -> bool {
    let v = |id: u32| glam::Vec2::from_array(uv[id as usize]).as_dvec2();
    for other in ring {
        if other.v == collapse.v || !chart_border(other, uv) {
            continue;
        }
        if !chart_border(collapse, uv) {
            return false;
        }
        for (side, [from, next]) in other.corners.into_iter().enumerate() {
            if from == GONE {
                continue;
            }
            let Some(to) = collapse.pair(from) else {
                return false;
            };
            let a = v(next);
            let d = v(to) - a;
            let p = v(from) - a;
            let t = if d.length_squared() > 0. {
                (p.dot(d) / d.length_squared()).clamp(0., 1.)
            } else {
                0.
            };
            // En el lado entrante se invierte el giro. Para una isla reflejada
            // también cambia el signo de su triángulo de referencia. Recortar
            // UV propias no expone texeles ajenos, aunque altera el dibujo.
            let turn = d.perp_dot(p) * if side == 0 { 1. } else { -1. };
            let shrinking = turn * f64::from(other.winding[side]) > 0.;
            let max2 = if shrinking { limit2 * 16. } else { limit2 };
            if p.distance_squared(t * d) > max2 {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod uv_tests {
    use super::*;
    #[test]
    fn history_is_reversible_between_partial_levels() {
        let mut history = Stream::default();
        let original: Vec<Tri> = (0..9).map(|i| [i, i + 1, i + 2]).collect();
        let mut faces = original.clone();
        for step in [0u32, 2, 4] {
            history.remember(&faces, &[step, step + 1, 8]);
            faces[step as usize] = [GONE; 3];
            faces[step as usize + 1] = [GONE; 3];
            faces[8][0] = step;
        }
        history.triangles = faces;
        history.count = 3;
        let smallest = history.level(3);
        let middle = history.level(5);
        assert_eq!(middle.len(), 15);
        assert_eq!(history.level(9), original.concat());
        assert_eq!(history.level(3), smallest);
        assert_eq!(history.level(7).len(), 21);
        assert_eq!(history.level(5), middle);
        assert_eq!(history.level(9), original.concat());
    }

    fn edge(v: u32, corners: [[u32; 2]; 2]) -> Edge {
        Edge {
            v,
            corners,
            opposite: [0, 1],
            winding: [0; 2],
            cost: 0.,
        }
    }
    #[test]
    fn both_sides_of_the_chart_are_constrained() {
        let mut uv = [
            [0.5, 0.],
            [0.5, 0.3],
            [1., 0.],
            [1., 0.3],
            [0., 0.],
            [0., 0.3],
        ];
        let c = edge(2, [[0, 2], [1, 3]]);
        let ring = [c, edge(4, [[0, 4], [1, 5]])];
        assert!(uv_preserved(&uv, 0., &c, &ring));
        uv[1][1] += 0.004;
        assert!(!uv_preserved(&uv, 0.002f64.powi(2), &c, &ring));
        assert!(uv_preserved(&uv, 0.005f64.powi(2), &c, &ring));
        uv[1] = [1.2, 0.3];
        assert!(!uv_preserved(&uv, 0.005f64.powi(2), &c, &ring));
    }
    #[test]
    fn open_edges_are_handled_without_uv_of_missing_faces() {
        let uv = [[0.5, 0.1], [1., 0.], [0., 0.]];
        let mut c = Edge::new(1);
        c.corners[0] = [0, 1];
        c.opposite[0] = 2;
        let mut neighbor = Edge::new(2);
        neighbor.corners[1] = [0, 2];
        neighbor.opposite[1] = 1;
        assert!(!uv_preserved(&uv, 0., &c, &[c, neighbor]));
        assert!(uv_preserved(&uv, 0.11f64.powi(2), &c, &[c, neighbor]));
    }

    #[test]
    fn only_a_shrinking_island_can_use_the_inward_margin() {
        let mut uv = [[0.5, -0.003], [1., 0.], [0., 0.]];
        let mut c = Edge::new(0);
        c.corners[0] = [0, 2];
        c.opposite[0] = 1;
        let mut right = Edge::new(1);
        right.corners[0] = [0, 1];
        right.opposite[0] = 2;
        right.winding[0] = 1;
        let limit = 0.001f64.powi(2);
        assert!(uv_preserved(&uv, limit, &c, &[c, right]));
        uv[0][1] = 0.003;
        assert!(!uv_preserved(&uv, limit, &c, &[c, right]));
        right.winding[0] = -1;
        assert!(uv_preserved(&uv, limit, &c, &[c, right]));
        uv[0][1] = 0.006;
        assert!(!uv_preserved(&uv, limit, &c, &[c, right]));
    }
}

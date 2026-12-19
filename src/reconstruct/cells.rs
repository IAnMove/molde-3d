//! Coarsening por celdas de Voronoi discretas, sin coste cuádrico ni QEM.
//! Semillas lejanas en el grafo, dual de regiones y centroides reproyectados.
//! No es ACVD completo: la pertenencia se calcula en la métrica del grafo.
use super::{Params, Steps, transfer};
use crate::{
    analysis::{Analysis, Graph, NONE},
    mesh::*,
    spatial::{Bvh, closest},
};
use anyhow::Result;
use glam::DVec3;
use std::{
    cmp::{Ordering, Reverse},
    collections::BinaryHeap,
};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Item(f64, usize);
impl Eq for Item {}
impl Ord for Item {
    fn cmp(&self, b: &Self) -> Ordering {
        self.0.total_cmp(&b.0).then(self.1.cmp(&b.1))
    }
}
impl PartialOrd for Item {
    fn partial_cmp(&self, b: &Self) -> Option<Ordering> {
        Some(self.cmp(b))
    }
}

struct Partition {
    neighbors: Vec<Vec<(usize, f64)>>,
    score: Vec<f64>,
    boundary: Vec<bool>,
    owner: Vec<usize>,
    distance: Vec<f64>,
    candidates: BinaryHeap<Item>,
    seeds: Vec<usize>,
    weight: Vec<f64>,
}
impl Partition {
    fn new(m: &Mesh, g: &Graph, p: Params) -> Self {
        let n = m.p.len();
        let mut neighbors = vec![vec![]; n];
        let mut feature = vec![0f64; n];
        let mut boundary = vec![false; n];
        let mut area = vec![0.; n];
        let mut hard = vec![Vec::<usize>::new(); n];
        for (f, &face) in m.f.iter().enumerate() {
            for (k, [a, b]) in edges(face).into_iter().enumerate() {
                let (u, v) = (a as usize, b as usize);
                area[u] += g.areas[f] / 3.;
                if g.adj[f][k] < f {
                    continue;
                }
                let angle = (g.angles[f][k] as f64 / 70.).min(1.);
                let edge_len = m.p[u].distance(m.p[v]);
                let d = edge_len * (1. + p.edges * angle * 3.);
                neighbors[u].push((v, d));
                neighbors[v].push((u, d));
                for (i, j) in [(u, v), (v, u)] {
                    feature[i] = feature[i].max(angle);
                    if g.adj[f][k] == NONE {
                        boundary[i] = true;
                    }
                    if angle > 0.5 {
                        hard[i].push(j);
                    }
                }
            }
        }
        let mut score = vec![0.; n];
        let mut weight = vec![0.; n];
        for i in 0..n {
            let corner = match hard[i].as_slice() {
                [] => 0.,
                &[a, b] => {
                    1. + (m.p[a] - m.p[i])
                        .normalize()
                        .dot((m.p[b] - m.p[i]).normalize())
                }
                _ => 1.,
            };
            score[i] =
                1. + 2.7 * feature[i].sqrt() * p.detail + p.edges * (feature[i] + 5. * corner);
            weight[i] = area[i] * score[i].powi(2);
        }
        let candidates = (0..n).map(|i| Item(f64::INFINITY, i)).collect();
        Self {
            neighbors,
            score,
            boundary,
            owner: vec![NONE; n],
            distance: vec![f64::INFINITY; n],
            candidates,
            seeds: vec![],
            weight,
        }
    }

    /// Solo cambian distancias donde la nueva semilla gana a las anteriores.
    fn grow(&mut self, goal: usize) {
        let mut queue = BinaryHeap::new();
        while self.seeds.len() < goal {
            let Some(Item(priority, start)) = self.candidates.pop() else {
                break;
            };
            if self.distance[start] == 0. || priority != self.distance[start] * self.score[start] {
                continue;
            }
            self.seeds.push(start);
            self.owner[start] = start;
            self.distance[start] = 0.;
            queue.push(Reverse(Item(0., start)));
            while let Some(Reverse(Item(d, i))) = queue.pop() {
                if d != self.distance[i] {
                    continue;
                }
                for &(j, cost) in &self.neighbors[i] {
                    let next = d + cost;
                    if next < self.distance[j] {
                        self.distance[j] = next;
                        self.owner[j] = start;
                        queue.push(Reverse(Item(next, j)));
                        self.candidates.push(Item(next * self.score[j], j));
                    }
                }
            }
            if self.candidates.len() > self.owner.len() * 4 {
                self.candidates = (0..self.owner.len())
                    .filter(|&i| self.distance[i] > 0.)
                    .map(|i| Item(self.distance[i] * self.score[i], i))
                    .collect();
            }
        }
    }
}

/// Construcción del cociente de regiones. Cada identificación de dos estrellas
/// debe cumplir la condición del enlace. Si falla, se retiene el sitio local.
struct Dual {
    faces: Vec<Tri>,
    star: Vec<Vec<usize>>,
    boundary: Vec<bool>,
    owner: Vec<usize>,
}
impl Dual {
    fn new(m: &Mesh, g: &Graph, p: &Partition) -> Self {
        Self {
            faces: m.f.clone(),
            star: g.vertex_faces.clone(),
            boundary: p.boundary.clone(),
            owner: (0..m.p.len()).collect(),
        }
    }
    fn join(&mut self, u: usize, v: usize) -> bool {
        if u == v
            || self.star[u].is_empty()
            || self.star[v].is_empty()
            || self.boundary[u] && !self.boundary[v]
        {
            return false;
        }
        let (x, y) = (u as u32, v as u32);
        let mut link = vec![];
        let mut opposite = vec![];
        for &i in &self.star[u] {
            let f = self.faces[i];
            for w in f {
                if w == x || w == y {
                    continue;
                }
                if f.contains(&y) {
                    opposite.push(w);
                }
                if !link.contains(&w) {
                    link.push(w);
                }
            }
        }
        if opposite.len() != 2 && !(opposite.len() == 1 && self.boundary[u] && self.boundary[v]) {
            return false;
        }
        if self.boundary[u] && self.boundary[v] && opposite.len() != 1 {
            return false;
        }
        if opposite.len() == 2 && opposite[0] == opposite[1] {
            return false;
        }
        for &i in &self.star[v] {
            let f = self.faces[i];
            if f.iter().any(|w| link.contains(w) && !opposite.contains(w)) {
                return false;
            }
            // Colapsar la última arista de un tetraedro duplicaría el triángulo opuesto.
            if opposite.len() == 2
                && f.contains(&opposite[0])
                && f.contains(&opposite[1])
                && self.star[u].iter().any(|&j| {
                    self.faces[j].contains(&opposite[0]) && self.faces[j].contains(&opposite[1])
                })
            {
                return false;
            }
        }
        let old = std::mem::take(&mut self.star[u]);
        for i in old {
            let f = self.faces[i];
            if f.contains(&y) {
                for w in f {
                    if w != x {
                        self.star[w as usize].retain(|&j| j != i);
                    }
                }
                self.faces[i] = [u32::MAX; 3];
            } else {
                self.faces[i] = f.map(|w| if w == x { y } else { w });
                self.star[v].push(i);
            }
        }
        self.owner[u] = v;
        true
    }

    fn from_cells(m: &Mesh, g: &Graph, partition: &Partition) -> Self {
        let mut dual = Self::new(m, g, partition);
        let mut order: Vec<_> = (0..m.p.len())
            .filter(|&i| partition.owner[i] != i && partition.owner[i] != NONE)
            .collect();
        order.sort_unstable_by(|&i, &j| {
            partition.distance[i]
                .total_cmp(&partition.distance[j])
                .then(i.cmp(&j))
        });
        for _ in 0..3 {
            let old = order.len();
            order.retain(|&i| !dual.join(i, partition.owner[i]));
            if order.len() == old {
                break;
            }
        }
        // Un sitio rechazado puede pertenecer a la región vecina más próxima.
        for u in order {
            let mut candidates: Vec<_> = dual.star[u]
                .iter()
                .flat_map(|&f| dual.faces[f])
                .map(|v| v as usize)
                .filter(|&v| partition.owner[v] == v)
                .collect();
            candidates.sort_unstable_by(|&i, &j| {
                m.p[u]
                    .distance_squared(m.p[i])
                    .total_cmp(&m.p[u].distance_squared(m.p[j]))
                    .then(i.cmp(&j))
            });
            for v in candidates {
                if dual.join(u, v) {
                    break;
                }
            }
        }
        dual
    }

    fn surface(&self, m: &Mesh, g: &Graph, partition: &Partition, nudge: f64) -> Mesh {
        let mut out = m.template();
        out.p = m.p.clone();
        let mut centers = vec![DVec3::ZERO; m.p.len()];
        let mut masses = vec![0.; m.p.len()];
        for (i, &label) in self.owner.iter().enumerate() {
            let w = partition.weight[i];
            centers[label] += m.p[i] * w;
            masses[label] += w;
        }
        for i in 0..centers.len() {
            if masses[i] > 0. {
                centers[i] /= masses[i];
            }
        }
        let mut best = vec![f64::INFINITY; m.p.len()];
        for (i, &id) in self.owner.iter().enumerate() {
            if partition.boundary[id] || nudge == 0. {
                continue;
            }
            let point = m.p[id].lerp(centers[id], nudge);
            // Solo se proyecta en la estrella original de la propia región.
            for &f in &g.vertex_faces[i] {
                let (q, _) = closest(point, m.tri(f));
                let dist = q.distance_squared(point);
                if dist < best[id] {
                    best[id] = dist;
                    out.p[id] = q;
                }
            }
        }
        for &f in &self.faces {
            if f[0] != u32::MAX {
                out.face(f, Surface::default());
            }
        }
        out.compact();
        out
    }
}

pub(super) fn remesh(m: &Mesh, a: &Analysis, p: Params, log: &mut Steps) -> Result<Mesh> {
    log.route = "Celdas geodésicas y dual proyectado".into();
    let mut cells = Partition::new(m, &a.graph, p);
    let goal =
        (p.budget as i64 / 2 + a.topology.euler).max(4 * a.topology.components as i64) as usize;
    let mut candidate = None;
    let mut peak = f64::INFINITY;
    // Si la cobertura inicial da una intersección, se ensaya una partición
    // con más sitios. Las particiones comparten la misma serie de semillas.
    for fraction in [0.83, 0.94, 1.] {
        let n = ((goal as f64 * fraction) as usize)
            .max(4 * a.topology.components)
            .min(m.p.len());
        cells.grow(n);
        let dual = Dual::from_cells(m, &a.graph, &cells);
        for amount in [0.78, 0.35, 0.] {
            let local = dual.surface(m, &a.graph, &cells, amount);
            if local.f.is_empty() {
                continue;
            }
            let Ok(out) = local.finish() else {
                continue;
            };
            if out.removed > 0 || candidate.is_some() && out.f.len() > p.budget {
                continue;
            }
            let bvh = Bvh::new(&out);
            let graph = Graph::build(&out);
            let t = graph.inspect(&out, &bvh);
            if !a.topology.compatible(&t) {
                continue;
            }
            let d =
                m.p.iter()
                    .step_by(m.p.len().div_ceil(50000))
                    .map(|&v| bvh.nearest(&out, v).d2)
                    .chain((0..out.f.len()).map(|i| a.bvh.nearest(m, centroid(out.tri(i))).d2))
                    .fold(0., f64::max)
                    .sqrt();
            if d < peak {
                peak = d;
                log.regions = n;
                log.seed_triangles = out.f.len();
                log.projected = if amount > 0. { out.p.len() } else { 0 };
                candidate = Some(out);
            }
            break;
        }
        if peak <= p.limit(m) {
            break;
        }
    }
    if let Some(mut out) = candidate {
        transfer::transfer(m, a, &mut out, false);
        Ok(out)
    } else {
        log.notes
            .push("El dual de las celdas alteraba la topología. Se conserva el original.".into());
        Ok(m.clone())
    }
}

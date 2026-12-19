//! QEM clásico (Garland y Heckbert) con comprobaciones *antes* del colapso.
//! La condición del enlace conserva la variedad en una malla cerrada válida.
//! Se fijan bordes externos y abanicos ambiguos. La BVH se reajusta tras cada
//! cambio para detectar colisiones incluso contra partes lejanas de la malla.
mod contours;
pub(super) use contours::Contours;
mod prune;
use super::{Params, Steps, transfer};
use crate::{
    analysis::{Analysis, NONE},
    mesh::*,
    spatial::{MovingBvh, face_contact},
};
use anyhow::Result;
use glam::{DMat3, DVec3};
pub(super) use prune::tighten;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

#[derive(Clone, Copy)]
struct Metric {
    a: DMat3,
    b: DVec3,
    c: f64,
}
impl Metric {
    fn zero() -> Self {
        Self {
            a: DMat3::ZERO,
            b: DVec3::ZERO,
            c: 0.,
        }
    }
    fn plane(&mut self, n: DVec3, x: DVec3, weight: f64) {
        let t = n.dot(x);
        self.a += DMat3::from_cols(n * n.x, n * n.y, n * n.z) * weight;
        self.b += n * (t * weight);
        self.c += t * t * weight;
    }
    fn plus(self, rhs: Self) -> Self {
        Self {
            a: self.a + rhs.a,
            b: self.b + rhs.b,
            c: self.c + rhs.c,
        }
    }
    fn target(self, x: DVec3, y: DVec3) -> (DVec3, f64) {
        let center = (x + y) * 0.5;
        let trace = self.a.x_axis.x + self.a.y_axis.y + self.a.z_axis.z;
        let lambda = trace * 2e-5;
        let inv = (self.a + lambda * DMat3::IDENTITY).inverse();
        let delta = inv * (self.b - self.a * center);
        let point = if delta.is_finite() {
            center + delta.clamp_length_max(0.65 * x.distance(y))
        } else {
            center
        };
        let cost = (point.dot(self.a * point - 2. * self.b) + self.c).max(0.)
            + lambda * x.distance_squared(y);
        (point, cost)
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    edge: [u32; 2],
    epoch: [u32; 2],
    cost: f64,
}
impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Candidate {}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| other.edge.cmp(&self.edge))
            .then_with(|| other.epoch.cmp(&self.epoch))
    }
}

struct State {
    points: Vec<DVec3>,
    faces: Vec<Tri>,
    fans: Vec<Vec<usize>>,
    bvh: MovingBvh,
    queue: BinaryHeap<Candidate>,
    epoch: Vec<u32>,
    origin: DVec3,
    metrics: Vec<Metric>,
    locked: Vec<bool>,
}
struct Proposed {
    index: usize,
    face: Tri,
    points: Points,
    bounds: Bounds,
}
const DEAD: Tri = [u32::MAX; 3];

impl State {
    fn new(m: &Mesh, a: &Analysis, p: Params) -> Self {
        let origin = m.bounds().center();
        let graph = &a.graph;
        let mut metrics = vec![Metric::zero(); m.p.len()];
        let mut locked = vec![false; m.p.len()];
        let avg_area = graph.areas.iter().sum::<f64>() / graph.areas.len() as f64;
        for (i, &tri) in m.f.iter().enumerate() {
            let n = graph.normals[i];
            let weight = (graph.areas[i] / avg_area)
                .clamp(0.1, 10.)
                .powf(0.55 * (1. - p.detail));
            for v in tri {
                metrics[v as usize].plane(n, m.p[v as usize] - origin, weight);
            }
            for (k, [u, v]) in edges(tri).into_iter().enumerate() {
                let j = graph.adj[i][k];
                if j == NONE || m.surface[i].mat != m.surface[j].mat {
                    locked[u as usize] = true;
                    locked[v as usize] = true;
                    continue;
                }
                let angle = graph.angles[i][k] as f64;
                let sharp = ((angle - 42.) / 60.).clamp(0., 1.);
                if sharp > 0. && p.edges > 0. {
                    let start = m.p[u as usize];
                    let support = n.cross(m.p[v as usize] - start).normalize_or_zero();
                    for id in [u, v] {
                        metrics[id as usize].plane(
                            support,
                            start - origin,
                            weight * p.edges * sharp.powi(2) * 2.,
                        );
                    }
                }
            }
        }
        let mut state = Self {
            points: m.p.clone(),
            faces: m.f.clone(),
            fans: graph.vertex_faces.clone(),
            bvh: MovingBvh::new(&a.bvh),
            queue: BinaryHeap::new(),
            epoch: vec![0; m.p.len()],
            origin,
            metrics,
            locked,
        };
        for (i, &tri) in m.f.iter().enumerate() {
            for (k, [u, v]) in edges(tri).into_iter().enumerate() {
                if i < graph.adj[i][k] {
                    state.enqueue(edge(u, v));
                }
            }
        }
        state
    }
    fn target(&self, e: [u32; 2]) -> (DVec3, f64) {
        let [u, v] = e.map(|x| x as usize);
        let (point, cost) = self.metrics[u]
            .plus(self.metrics[v])
            .target(self.points[u] - self.origin, self.points[v] - self.origin);
        (point + self.origin, cost)
    }
    fn enqueue(&mut self, edge: [u32; 2]) {
        if edge.iter().any(|&v| self.locked[v as usize]) {
            return;
        }
        let epoch = edge.map(|v| self.epoch[v as usize]);
        let cost = self.target(edge).1;
        self.queue.push(Candidate { edge, epoch, cost });
    }
    fn neighbors(&self, v: u32) -> Vec<u32> {
        let mut ring = Vec::with_capacity(self.fans[v as usize].len());
        for &face in &self.fans[v as usize] {
            for x in self.faces[face] {
                if x != v && !ring.contains(&x) {
                    ring.push(x);
                }
            }
        }
        ring
    }
    fn link(&self, u: u32, v: u32) -> bool {
        let a = self.neighbors(u);
        let b = self.neighbors(v);
        if a.len() != self.fans[u as usize].len() || b.len() != self.fans[v as usize].len() {
            return false;
        }
        if !a.contains(&v) || a.iter().filter(|x| b.contains(x)).count() != 2 {
            return false;
        }
        self.fans[u as usize]
            .iter()
            .filter(|&&id| self.faces[id].contains(&v))
            .count()
            == 2
    }
    fn proposal(&self, u: u32, v: u32, pos: DVec3, changed: &[usize]) -> Option<Vec<Proposed>> {
        let mut proposed = Vec::<Proposed>::with_capacity(changed.len());
        for &index in changed {
            let tri = self.faces[index];
            if tri.contains(&u) && tri.contains(&v) {
                continue;
            }
            let face = tri.map(|x| if x == v { u } else { x });
            let points = face.map(|x| if x == u { pos } else { self.points[x as usize] });
            let old = cross(tri.map(|x| self.points[x as usize]));
            let new = cross(points);
            if new.length_squared() < old.length_squared() * 0.0004
                || new.dot(old) < 0.36 * new.length() * old.length()
            {
                return None;
            }
            let bounds = Bounds::of(points);
            if proposed
                .iter()
                .any(|other| face_contact(face, points, other.face, other.points))
            {
                return None;
            }
            proposed.push(Proposed {
                index,
                face,
                points,
                bounds,
            });
        }
        let region = Bounds::of(proposed.iter().flat_map(|x| x.points));
        let mut blocked = false;
        self.bvh.query(region, |i| {
            let tri = self.faces[i];
            if blocked || tri == DEAD || tri.contains(&u) || tri.contains(&v) {
                return;
            }
            let other = tri.map(|x| self.points[x as usize]);
            let bbox = Bounds::of(other);
            blocked = proposed
                .iter()
                .any(|x| x.bounds.overlap(bbox) && face_contact(x.face, x.points, tri, other));
        });
        (!blocked).then_some(proposed)
    }

    fn collapse(&mut self, c: Candidate) -> bool {
        self.collapse_if(c, |_, _, _, _| true)
    }

    fn collapse_if(
        &mut self,
        c: Candidate,
        accept: impl FnOnce(&Self, &[usize], &[Proposed], DVec3) -> bool,
    ) -> bool {
        let [u, v] = c.edge;
        if !self.link(u, v) {
            return false;
        }
        let mut changed = self.fans[u as usize].clone();
        for &i in &self.fans[v as usize] {
            if !self.faces[i].contains(&u) {
                changed.push(i);
            }
        }
        let pos = self.target(c.edge).0;
        let Some(proposed) = self.proposal(u, v, pos, &changed) else {
            return false;
        };
        if !accept(self, &changed, &proposed, pos) {
            return false;
        }
        let [a, b] = [u as usize, v as usize];
        for &id in &changed {
            for x in self.faces[id] {
                self.fans[x as usize].retain(|&face| face != id);
            }
            self.faces[id] = DEAD;
        }
        for item in proposed {
            self.faces[item.index] = item.face;
            for x in item.face {
                self.fans[x as usize].push(item.index);
            }
        }
        self.points[a] = pos;
        self.epoch[a] += 1;
        self.epoch[b] += 1;
        self.metrics[a] = self.metrics[a].plus(self.metrics[b]);
        self.bvh.update(&self.faces, &self.points, &changed);
        for x in self.neighbors(u) {
            self.enqueue(edge(u, x));
        }
        true
    }
}

struct Collapse {
    edge: [u32; 2],
    position: DVec3,
    rejected: usize,
}

/// Prefijos de la misma cola de colapsos, sin cuantizar las posiciones.
/// Los parámetros que influyen en la cola son bordes y detalle. El techo
/// únicamente decide cuándo se para. El ajuste y los mapas se rehacen para
/// cada nivel contra la fuente sin modificar.
pub(crate) struct History {
    events: Vec<Collapse>,
    rejected: usize,
    params: Params,
}

impl History {
    pub(crate) fn new(m: &Mesh, a: &Analysis, p: Params) -> Self {
        let mut h = Self {
            events: Vec::new(),
            rejected: 0,
            params: p,
        };
        if p.budget >= m.f.len() {
            return h;
        }
        let mut state = State::new(m, a, p);
        let mut n = m.f.len();
        while n > p.budget {
            let Some(c) = state.queue.pop() else {
                break;
            };
            if c.edge.map(|x| state.epoch[x as usize]) != c.epoch {
                continue;
            }
            if state.collapse(c) {
                n -= 2;
                h.events.push(Collapse {
                    edge: c.edge,
                    position: state.points[c.edge[0] as usize],
                    rejected: h.rejected,
                });
            } else {
                h.rejected += 1;
            }
        }
        h
    }

    fn replay(&self, m: &Mesh, p: Params, log: &mut Steps) -> Result<Mesh> {
        let k = m.f.len().saturating_sub(p.budget).div_ceil(2);
        let take = k.min(self.events.len());
        if take == 0 {
            if p.budget < m.f.len() {
                log.notes
                    .push("No se encontró un colapso admisible.".into());
            }
            return Ok(m.clone());
        }
        let events = &self.events[..take];
        let mut out = m.template();
        out.p = m.p.clone();
        let mut remap: Vec<u32> = (0..m.p.len() as u32).collect();
        for event in events {
            out.p[event.edge[0] as usize] = event.position;
        }
        // Al recorrer los eventos en orden inverso ya se conoce el destino
        // final de quien absorbió cada vértice. No se repite ninguna búsqueda.
        for event in events.iter().rev() {
            let [u, v] = event.edge.map(|x| x as usize);
            remap[v] = remap[u];
        }
        for tri in &m.f {
            let [a, b, c] = tri.map(|x| remap[x as usize]);
            if a != b && a != c && b != c {
                out.face([a, b, c], Surface::default());
            }
        }
        anyhow::ensure!(
            out.f.len() + 2 * take == m.f.len(),
            "Registro de colapsos inconsistente"
        );
        let rejected = if k > take {
            self.rejected
        } else {
            events[take - 1].rejected
        };
        log.notes.push(format!(
            "{take} colapsos aceptados. {rejected} intentos rechazados."
        ));
        out.finish()
    }
}

pub(super) fn reduce(
    m: &Mesh,
    a: &Analysis,
    p: Params,
    log: &mut Steps,
    reproject: bool,
    history: Option<&History>,
) -> Result<Mesh> {
    log.route = "QEM con control de topología y colisiones".into();
    log.seed_triangles = m.f.len();
    if p.budget >= m.f.len() {
        return Ok(m.clone());
    }
    if let Some(h) = history.filter(|h| {
        h.params.budget <= p.budget && h.params.detail == p.detail && h.params.edges == p.edges
    }) {
        let mut out = h.replay(m, p, log)?;
        if reproject && out.f.len() != m.f.len() {
            transfer::transfer(m, a, &mut out, false);
        }
        return Ok(out);
    }
    let mut state = State::new(m, a, p);
    let mut n = m.f.len();
    let mut rejected = 0;
    while n > p.budget {
        let Some(c) = state.queue.pop() else {
            break;
        };
        if c.edge.map(|x| state.epoch[x as usize]) != c.epoch {
            continue;
        }
        if state.collapse(c) {
            n -= 2;
        } else {
            rejected += 1;
        }
    }
    if n == m.f.len() {
        log.notes
            .push("No se encontró un colapso admisible.".into());
        return Ok(m.clone());
    }
    let mut out = m.template();
    out.p = state.points;
    for face in state.faces {
        if face != DEAD {
            out.face(face, Surface::default());
        }
    }
    let mut out = out.finish()?;
    log.notes.push(format!(
        "{} colapsos aceptados. {rejected} intentos rechazados.",
        (m.f.len() - n) / 2
    ));
    if reproject {
        transfer::transfer(m, a, &mut out, false);
    }
    Ok(out)
}

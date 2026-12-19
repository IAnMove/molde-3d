//! Reconstrucción en cartas locales. Una decisión global por vértice de borde
//! impide uniones en T incluso cuando una de las cartas no se puede proyectar.
use super::{Params, Steps, transfer};
use crate::{
    analysis::{Analysis, Graph, NONE},
    mesh::*,
    spatial::Bvh,
};
use anyhow::Result;
use glam::DVec3;
use spade::{
    ConstrainedDelaunayTriangulation, HasPosition, Point2, PositionInTriangulation, Triangulation,
};
use std::collections::{BTreeMap, HashSet};

fn segment_dist2(p: DVec3, a: DVec3, b: DVec3) -> f64 {
    let e = b - a;
    if e.length_squared() == 0. {
        return p.distance_squared(a);
    }
    p.distance_squared(a + e * ((p - a).dot(e) / e.length_squared()).clamp(0., 1.))
}
/// Douglas–Peucker iterativo, incluidos contornos cerrados. No reduce anillos a menos de tres puntos.
fn simplify(p: &[DVec3], anchors: &[bool], tolerance: f64) -> Vec<usize> {
    let n = p.len();
    if n <= 3 {
        return (0..n).collect();
    }
    let mut keep = anchors.to_vec();
    let far = |i: usize| {
        (0..n)
            .max_by(|&u, &v| {
                p[i].distance_squared(p[u])
                    .total_cmp(&p[i].distance_squared(p[v]))
            })
            .unwrap()
    };
    let start = keep.iter().position(|&x| x).unwrap_or_else(|| far(0));
    keep[start] = true;
    if keep.iter().filter(|&&b| b).count() < 2 {
        keep[far(start)] = true;
    }
    let mut ids: Vec<_> = (0..n).filter(|&i| keep[i]).collect();
    ids.push(ids[0] + n);
    let mut stack: Vec<_> = ids.windows(2).map(|w| (w[0], w[1])).collect();
    while let Some((a, b)) = stack.pop() {
        let mut worst = tolerance * tolerance;
        let mut next = NONE;
        for i in a + 1..b {
            let d = segment_dist2(p[i % n], p[a % n], p[b % n]);
            if d > worst {
                worst = d;
                next = i;
            }
        }
        if next != NONE {
            keep[next % n] = true;
            stack.push((a, next));
            stack.push((next, b));
        }
    }
    let mut indices: Vec<_> = (0..n).filter(|&i| keep[i]).collect();
    if indices.len() < 3 {
        let d = |i: usize| segment_dist2(p[i], p[indices[0]], p[indices[1]]);
        let extra = (0..n)
            .filter(|i| !keep[*i])
            .max_by(|&i, &j| d(i).total_cmp(&d(j)))
            .unwrap();
        indices.push(extra);
        indices.sort_unstable();
    }
    indices
}
pub(super) fn simplify_loop(p: &[DVec3], tol: f64) -> Vec<usize> {
    simplify(p, &vec![false; p.len()], tol)
}

#[derive(Clone, Copy, Debug)]
struct Site {
    xy: Point2<f64>,
    id: u32,
}
impl HasPosition for Site {
    type Scalar = f64;
    fn position(&self) -> Point2<f64> {
        self.xy
    }
}
type Cdt = ConstrainedDelaunayTriangulation<Site>;

struct Patch {
    faces: Vec<usize>,
    loops: Vec<Vec<u32>>,
    samples: Vec<u32>,
    origin: DVec3,
    u: DVec3,
    v: DVec3,
    locked: bool,
    cdt: Option<Cdt>,
}
impl Patch {
    fn site(&self, m: &Mesh, id: u32) -> Site {
        let w = m.p[id as usize] - self.origin;
        Site {
            xy: Point2::new(self.u.dot(w), self.v.dot(w)),
            id,
        }
    }
    fn triangulate(&self, m: &Mesh, keep: &[bool]) -> Option<Cdt> {
        let mut cdt = Cdt::new();
        let mut links = vec![];
        let mut boundary = 0;
        for ring in &self.loops {
            let mut ids = vec![];
            for &id in ring.iter().filter(|&&v| keep[v as usize]) {
                let handle = cdt.insert(self.site(m, id)).ok()?;
                boundary += 1;
                if cdt.num_vertices() != boundary {
                    return None;
                }
                ids.push(handle);
            }
            if ids.len() < 3 {
                return None;
            }
            for k in 0..ids.len() {
                links.push((ids[k], ids[(k + 1) % ids.len()]));
            }
        }
        for (u, v) in links {
            if cdt.try_add_constraint(u, v).len() != 1 {
                return None;
            }
        }
        let count = inside(&cdt)?.into_iter().filter(|&x| x).count();
        let expected = boundary + 2 * (self.loops.len() - 1) - 2;
        if count != expected || count > self.faces.len() {
            return None;
        }
        Some(cdt)
    }
    fn candidates(&self, m: &Mesh, tol: f64, choices: &mut Vec<(f64, usize, u32)>, id: usize) {
        let Some(t) = &self.cdt else {
            return;
        };
        let Some(mask) = inside(t) else {
            return;
        };
        let mut worst = vec![(tol, 0u32); mask.len()];
        for &v in &self.samples {
            let site = self.site(m, v);
            let f = match t.locate(site.xy) {
                PositionInTriangulation::OnFace(h) => t.face(h),
                PositionInTriangulation::OnEdge(h) => {
                    let e = t.directed_edge(h);
                    if e.is_constraint_edge() {
                        continue;
                    }
                    let Some(face) = e.face().as_inner() else {
                        continue;
                    };
                    face
                }
                _ => continue,
            };
            if !mask[f.index()] {
                continue;
            }
            let tri = f.vertices().map(|q| m.p[q.data().id as usize]);
            let weights = f.barycentric_interpolation(site.xy);
            let q = tri[0] * weights[0] + tri[1] * weights[1] + tri[2] * weights[2];
            let distance = q.distance(m.p[v as usize]);
            if distance > worst[f.index()].0 {
                worst[f.index()] = (distance, v);
            }
        }
        for (d, v) in worst {
            if d > tol {
                choices.push((d, id, v));
            }
        }
    }
}

/// Paridad desde la cara infinita a través de la triangulación dual. Respeta
/// todos los huecos sin decidir qué anillo es el exterior por su tamaño.
fn inside(t: &Cdt) -> Option<Vec<bool>> {
    let mut adj = vec![Vec::<(usize, bool)>::new(); t.num_all_faces()];
    for edge in t.undirected_edges() {
        let d = edge.as_directed();
        let a = d.face().index();
        let b = d.rev().face().index();
        let toggle = edge.is_constraint_edge();
        adj[a].push((b, toggle));
        adj[b].push((a, toggle));
    }
    let start = t.outer_face().index();
    let mut seen = vec![false; adj.len()];
    let mut odd = vec![false; adj.len()];
    let mut stack = vec![start];
    seen[start] = true;
    while let Some(i) = stack.pop() {
        for &(j, toggle) in &adj[i] {
            let value = odd[i] ^ toggle;
            if seen[j] {
                if odd[j] != value {
                    return None;
                }
                continue;
            }
            odd[j] = value;
            seen[j] = true;
            stack.push(j);
        }
    }
    Some(odd)
}

fn rings(edges: &[[u32; 2]]) -> Option<Vec<Vec<u32>>> {
    let mut next = BTreeMap::new();
    for &[a, b] in edges {
        if next.insert(a, b).is_some() {
            return None;
        }
    }
    let mut result = vec![];
    while let Some((&start, _)) = next.first_key_value() {
        let mut ring = vec![];
        let mut u = start;
        loop {
            ring.push(u);
            u = next.remove(&u)?;
            if u == start {
                break;
            }
        }
        if ring.len() < 3 {
            return None;
        }
        result.push(ring);
    }
    (!result.is_empty()).then_some(result)
}

/// Las cartas curvas son gráficos locales de altura. El cono de normales
/// excluye pliegues respecto a la dirección fija de cada carta.
fn partition(m: &Mesh, a: &Analysis, p: Params, planar: bool) -> (Vec<Patch>, Vec<bool>) {
    let g = &a.graph;
    let mut labels = vec![NONE; m.f.len()];
    let mut patches = vec![];
    let mut order: Vec<_> = (0..m.f.len()).collect();
    order.sort_unstable_by(|&i, &j| g.areas[j].total_cmp(&g.areas[i]).then(i.cmp(&j)));
    let max_angle = (72. - 42. * p.edges) as f32;
    let cone = (62. - 12. * p.detail).to_radians().cos();
    let textured = m.textured();
    let scale = m.bounds().diag();
    // En láminas abiertas el área vectorial proporciona una proyección global
    // más estable que elegir la normal de una cara que podría estar en una ladera.
    let mut axes = vec![DVec3::ZERO; g.topology.components];
    let mut area = vec![0.; g.topology.components];
    for (i, &id) in g.component.iter().enumerate() {
        axes[id] += g.areas[i] * g.normals[i];
        area[id] += g.areas[i];
    }
    for (d, s) in axes.iter_mut().zip(area) {
        *d = if d.length() > 0.3 * s {
            d.normalize()
        } else {
            DVec3::ZERO
        };
    }
    for (i, &id) in g.component.iter().enumerate() {
        if g.normals[i].dot(axes[id]) < 0.24 {
            axes[id] = DVec3::ZERO;
        }
    }
    for seed in order {
        if labels[seed] != NONE {
            continue;
        }
        let id = patches.len();
        let axis = axes[g.component[seed]];
        let n = if !planar && axis != DVec3::ZERO {
            axis
        } else {
            g.normals[seed]
        };
        let origin = m.tri(seed)[0];
        let mut faces = vec![seed];
        labels[seed] = id;
        let mut k = 0;
        while k < faces.len() {
            let i = faces[k];
            k += 1;
            for (e, &j) in g.adj[i].iter().enumerate() {
                if j == NONE
                    || labels[j] != NONE
                    || m.surface[i].mat != m.surface[j].mat
                    || textured && g.seams[i][e]
                {
                    continue;
                }
                let ok = if planar {
                    n.dot(g.normals[j]) > 0.999999
                        && m.tri(j)
                            .iter()
                            .all(|&q| (q - origin).dot(n).abs() < scale * 1e-7)
                } else {
                    g.angles[i][e] < max_angle && n.dot(g.normals[j]) >= cone
                };
                if ok {
                    labels[j] = id;
                    faces.push(j);
                }
            }
        }
        let u = n.any_orthonormal_vector();
        patches.push(Patch {
            faces,
            origin,
            u: u / scale,
            v: n.cross(u) / scale,
            locked: false,
            loops: vec![],
            samples: vec![],
            cdt: None,
        });
    }
    let mut pairs = vec![None; m.p.len()];
    let mut anchors = vec![false; m.p.len()];
    for (id, patch) in patches.iter_mut().enumerate() {
        let mut rim = vec![];
        for &i in &patch.faces {
            for (k, [u, v]) in edges(m.f[i]).into_iter().enumerate() {
                let j = g.adj[i][k];
                let other = if j == NONE { NONE } else { labels[j] };
                if other == id {
                    continue;
                }
                rim.push([u, v]);
                let pair = (id.min(other), id.max(other));
                for idx in [u as usize, v as usize] {
                    if pairs[idx].is_some_and(|prev| prev != pair) {
                        anchors[idx] = true;
                    }
                    pairs[idx] = Some(pair);
                }
            }
        }
        patch.loops = rings(&rim).unwrap_or_default();
        patch.locked = patch.faces.len() <= 2 || patch.loops.is_empty();
        if patch.locked {
            for &v in rim.iter().flatten() {
                anchors[v as usize] = true;
            }
        }
        if !planar && !patch.locked {
            let rim: HashSet<u32> = rim.into_iter().flatten().collect();
            patch.samples = patch
                .faces
                .iter()
                .flat_map(|&f| m.f[f])
                .filter(|v| !rim.contains(v))
                .collect();
            patch.samples.sort_unstable();
            patch.samples.dedup();
        }
    }
    (patches, anchors)
}

fn rebuild(
    m: &Mesh,
    a: &Analysis,
    p: Params,
    planar: bool,
    log: &mut Steps,
    strict: bool,
) -> Result<Mesh> {
    let (mut patches, mut keep) = partition(m, a, p, planar);
    log.regions = patches.len();
    let limit = p.limit(m);
    let tol = if planar || strict {
        m.bounds().diag() * 1e-8
    } else {
        limit * (0.9 - 0.65 * p.edges)
    };
    let anchors = keep.clone();
    for patch in &patches {
        if patch.locked {
            continue;
        }
        for ring in &patch.loops {
            let xyz: Vec<_> = ring.iter().map(|&v| m.p[v as usize]).collect();
            let lock: Vec<_> = ring.iter().map(|&v| anchors[v as usize]).collect();
            for i in simplify(&xyz, &lock, tol) {
                keep[ring[i] as usize] = true;
            }
        }
    }
    // Si una proyección cruza restricciones, se protege todo su contorno y
    // se reconstruye de nuevo el vecino. No se parchean grietas a posteriori.
    loop {
        let mut changed = false;
        for patch in &mut patches {
            if patch.locked {
                continue;
            }
            patch.cdt = patch.triangulate(m, &keep);
            if patch.cdt.is_none() {
                patch.locked = true;
                for &v in patch.loops.iter().flatten() {
                    changed |= !keep[v as usize];
                    keep[v as usize] = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut count = 0;
    for patch in &patches {
        count += match &patch.cdt {
            Some(t) => inside(t).unwrap().iter().filter(|&&x| x).count(),
            None => patch.faces.len(),
        };
    }
    log.seed_triangles = count;
    if !planar {
        let target = limit * (0.97 - 0.35 * p.detail);
        let mut choices = vec![];
        while count + 2 <= p.budget.min(m.f.len()) {
            choices.clear();
            for (id, patch) in patches.iter().enumerate() {
                patch.candidates(m, target, &mut choices, id);
            }
            if choices.is_empty() {
                break;
            }
            choices.sort_unstable_by(|a, b| {
                b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2))
            });
            let before = count;
            for &(_, i, v) in &choices {
                if count + 2 > p.budget.min(m.f.len()) {
                    break;
                }
                let site = patches[i].site(m, v);
                let t = patches[i].cdt.as_mut().unwrap();
                let n = t.num_vertices();
                if t.insert(site).is_ok() && t.num_vertices() > n {
                    count += 2;
                    log.inserted += 1;
                }
            }
            if before == count {
                break;
            }
        }
    }
    let mut out = m.template();
    out.p = m.p.clone();
    let mut unchanged = vec![];
    for patch in patches {
        if let Some(t) = patch.cdt {
            let mask = inside(&t).expect("paridad comprobada antes de refinar");
            for f in t.inner_faces().filter(|f| mask[f.index()]) {
                let tri = f.vertices().map(|v| v.data().id);
                out.face(tri, Surface::default());
            }
            log.replaced += 1;
        } else {
            log.retained += 1;
            for i in patch.faces {
                unchanged.push((out.f.len(), i));
                out.face(m.f[i], m.surface[i]);
            }
        }
    }
    let mut out = out.finish()?;
    transfer::transfer(m, a, &mut out, false);
    if out.removed == 0 {
        for (j, i) in unchanged {
            out.surface[j] = m.surface[i];
        }
    }
    Ok(out)
}

pub(super) fn remesh(
    m: &Mesh,
    a: &Analysis,
    p: Params,
    planar: bool,
    log: &mut Steps,
) -> Result<Mesh> {
    let route = if planar {
        "Retriangulación plana"
    } else {
        "Parches · Delaunay restringida"
    };
    for strict in [false, true] {
        let mut stats = Steps {
            route: route.into(),
            ..Default::default()
        };
        let result = rebuild(m, a, p, planar, &mut stats, strict)?;
        let graph = Graph::build(&result);
        let t = graph.inspect(&result, &Bvh::new(&result));
        if a.topology.compatible(&t) {
            stats.notes.append(&mut log.notes);
            *log = stats;
            return Ok(result);
        }
        if planar {
            break;
        }
        log.notes
            .push("El primer ajuste alteraba la topología. Se protegieron las fronteras.".into());
    }
    log.route = route.into();
    log.notes
        .push("Se mantuvo el original porque las nuevas caras empeoraban la topología.".into());
    Ok(m.clone())
}

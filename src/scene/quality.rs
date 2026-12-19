//! Control de las aristas propuestas. Los puntos de correspondencia se fijan
//! en reposo y se transportan con ambas superficies al probar poses.
use super::{Config, pose::Frame};
use crate::{
    mesh::{Mesh, Tri, centroid, cross},
    metrics::silhouette,
    spatial::Bvh,
};
use glam::DVec3;
use rayon::prelude::*;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

pub(super) fn surface(pos: &[[f32; 3]], indices: &[u32]) -> Mesh {
    Mesh {
        p: pos
            .iter()
            .map(|p| DVec3::from_array(p.map(f64::from)))
            .collect(),
        f: triangles(indices),
        ..Mesh::default()
    }
}
pub(super) fn triangles(indices: &[u32]) -> Vec<Tri> {
    indices
        .chunks_exact(3)
        .map(|p| [p[0], p[1], p[2]])
        .collect()
}
#[derive(Clone, Copy, Debug, Serialize, Default)]
pub(super) struct Topology {
    pub components: usize,
    pub boundary: usize,
    pub nonmanifold: usize,
    pub euler: i64,
    pub degenerate: usize,
    pub duplicate: usize,
    pub inconsistent: usize,
}
fn root(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        let up = parent[parent[i as usize] as usize];
        parent[i as usize] = up;
        i = up;
    }
    i
}
pub(super) fn key(p: [f32; 3]) -> [u32; 3] {
    p.map(|v| if v == 0. { 0 } else { v.to_bits() })
}
impl Topology {
    pub fn from(m: &Mesh) -> Self {
        let mut t = Self::default();
        let mut welded = HashMap::<[u32; 3], u32>::new();
        let mut parent = Vec::new();
        let mut pairs = HashMap::<[u32; 2], (u32, i32)>::new();
        let mut faces = HashSet::with_capacity(m.f.len());
        for tri in &m.f {
            if cross(tri.map(|v| m.p[v as usize])).length_squared() <= 1e-40 {
                t.degenerate += 1;
                continue;
            }
            let [a, b, c] = tri.map(|i| {
                let k = key(m.p[i as usize].as_vec3().to_array());
                *welded.entry(k).or_insert_with(|| {
                    let id = parent.len() as u32;
                    parent.push(id);
                    id
                })
            });
            let mut ids = [a, b, c];
            ids.sort_unstable();
            if !faces.insert(ids) {
                t.duplicate += 1;
                continue;
            }
            for (p, q) in [(a, b), (b, c), (c, a)] {
                let u = root(&mut parent, p);
                let v = root(&mut parent, q);
                parent[u as usize] = v;
                let entry = pairs.entry([p.min(q), p.max(q)]).or_default();
                entry.0 += 1;
                entry.1 += if p < q { 1 } else { -1 };
            }
        }
        t.components = parent
            .iter()
            .enumerate()
            .filter(|(i, j)| *i == **j as usize)
            .count();
        t.euler = parent.len() as i64 - pairs.len() as i64 + faces.len() as i64;
        for &(number, dir) in pairs.values() {
            match number {
                1 => t.boundary += 1,
                2 if dir != 0 => t.inconsistent += 1,
                2 => (),
                _ => t.nonmanifold += 1,
            }
        }
        t
    }
    pub fn supports(&self, b: &Self) -> bool {
        self.components == b.components
            && self.euler == b.euler
            && b.duplicate <= self.duplicate
            && b.degenerate <= self.degenerate
            && b.nonmanifold <= self.nonmanifold
            && b.inconsistent <= self.inconsistent
            && (self.boundary == 0) == (b.boundary == 0)
            && b.boundary <= self.boundary
    }
}
/// Marca las aristas geométricas conflictivas después de unir las costuras de
/// atributos por posición. Los duplicados de UV se siguen guardando por separado.
/// Permite volver a simplificar sin sacrificar la topología de todo el modelo.
pub(super) fn guard_vertices(source: &Mesh, candidate: &Mesh, expand: bool) -> Vec<u32> {
    let n = source.p.len();
    let mut ids = HashMap::<[u32; 3], u32>::new();
    let canonical: Vec<_> = source
        .p
        .iter()
        .enumerate()
        .map(|(i, p)| *ids.entry(key(p.as_vec3().to_array())).or_insert(i as u32))
        .collect();
    let mut edges = HashMap::<[u32; 2], (usize, i32)>::new();
    let mut faces = HashSet::with_capacity(candidate.f.len());
    let mut marked = vec![false; n];
    for f in &candidate.f {
        let [a, b, c] = f.map(|v| canonical[v as usize]);
        let mut tri = [a, b, c];
        tri.sort_unstable();
        if cross(f.map(|v| source.p[v as usize])).length_squared() <= 1e-40 || !faces.insert(tri) {
            for i in tri {
                marked[i as usize] = true
            }
            continue;
        }
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let item = edges.entry([u.min(v), u.max(v)]).or_default();
            item.0 += 1;
            item.1 += if u < v { 1 } else { -1 };
        }
    }
    for ([a, b], (k, winding)) in edges {
        if k != 2 || winding != 0 {
            marked[a as usize] = true;
            marked[b as usize] = true;
        }
    }
    if expand {
        let original = marked.clone();
        let mut parent: Vec<_> = (0..n as u32).collect();
        for f in &source.f {
            let [a, b, c] = f.map(|v| canonical[v as usize]);
            let a = root(&mut parent, a);
            let b = root(&mut parent, b);
            let c = root(&mut parent, c);
            parent[a as usize] = c;
            parent[b as usize] = c;
        }
        let mut kept = vec![0usize; n];
        for f in &candidate.f {
            kept[root(&mut parent, canonical[f[0] as usize]) as usize] += 1;
        }
        for f in &source.f {
            let tri = f.map(|v| canonical[v as usize] as usize);
            if tri.iter().any(|&v| original[v])
                || kept[root(&mut parent, tri[0] as u32) as usize] < 5
            {
                for v in tri {
                    marked[v] = true;
                }
            }
        }
    }
    (0..n as u32)
        .filter(|&i| marked[canonical[i as usize] as usize])
        .collect()
}
/// Pares de caras en contacto en reposo, sin confundir los dos lados de
/// una costura UV con dos superficies independientes.
pub(super) fn contacts(mesh: &Mesh) -> usize {
    let mut ids = HashMap::<[u32; 3], u32>::new();
    let canonical: Vec<_> = mesh
        .p
        .iter()
        .enumerate()
        .map(|(i, p)| *ids.entry(key(p.as_vec3().to_array())).or_insert(i as u32))
        .collect();
    let f = mesh
        .f
        .iter()
        .filter(|tri| cross(tri.map(|v| mesh.p[v as usize])).length_squared() > 1e-40)
        .map(|tri| tri.map(|a| canonical[a as usize]))
        .collect::<Vec<_>>();
    if f.is_empty() {
        return 0;
    }
    let welded = Mesh {
        p: mesh.p.clone(),
        f,
        ..Mesh::default()
    };
    Bvh::new(&welded).intersections(&welded)
}

#[derive(Default, Serialize, Clone, Debug)]
pub(super) struct Stats {
    pub vertices_and_samples: usize,
    pub max_pct: f64,
    pub mean_pct: f64,
    pub normal_deg: f64,
    pub silhouette_pct: f64,
    pub worst_view_pct: f64,
    pub pose_pct: f64,
    pub pose_samples: usize,
    pub pose_nearest: usize,
    pub worst_clip: Option<usize>,
    pub worst_time: f32,
}
#[derive(Clone, Copy)]
struct Link {
    from: Tri,
    to: Tri,
    bary: DVec3,
    reverse: bool,
}
impl Link {
    fn discrepancy(&self, pose: &[DVec3]) -> f64 {
        let [a, b, c] = self.from.map(|i| pose[i as usize]);
        let [x, y, z] = self.to.map(|i| pose[i as usize]);
        let q = x * self.bary.x + y * self.bary.y + z * self.bary.z;
        let p = if self.from[0] == self.from[1] {
            a
        } else {
            (a + b + c) / 3.
        };
        p.distance_squared(q)
    }
}
#[derive(Default)]
struct Accumulator {
    links: Vec<Link>,
    max: f64,
    sum: f64,
    n: usize,
    normal: f64,
    area: f64,
    bad: Vec<u32>,
}
impl Accumulator {
    fn sample(
        &mut self,
        src: &Mesh,
        face: Tri,
        other: &Mesh,
        bvh: &Bvh,
        animated: Option<bool>,
        limit: f64,
    ) {
        let vertex = face[0] == face[1];
        let point = if vertex {
            src.p[face[0] as usize]
        } else {
            centroid(face.map(|v| src.p[v as usize]))
        };
        let hit = bvh.nearest(other, point);
        let dist = hit.d2.sqrt();
        if !dist.is_finite() {
            self.max = f64::INFINITY;
            return;
        }
        self.max = self.max.max(dist);
        self.sum += dist;
        self.n += 1;
        if dist > limit {
            self.bad.extend(face);
            self.bad.extend(other.f[hit.face]);
        }
        if !vertex {
            let n = cross(face.map(|v| src.p[v as usize]));
            let area = n.length();
            let m = cross(other.tri(hit.face));
            if area > 0. && m.length_squared() > 0. {
                let angle = n
                    .normalize()
                    .dot(m.normalize())
                    .clamp(-1., 1.)
                    .acos()
                    .to_degrees();
                self.normal += angle * area;
                self.area += area;
            }
        }
        if let Some(reverse) = animated {
            self.links.push(Link {
                from: face,
                to: other.f[hit.face],
                bary: hit.bary,
                reverse,
            })
        }
    }
}
pub(super) struct Posed<'a> {
    pub p: Vec<DVec3>,
    pub frame: &'a Frame,
}
pub(super) struct Reference<'a> {
    pub source: Mesh,
    pub tree: Bvh,
    pub topology: Topology,
    pub poses: Vec<Posed<'a>>,
    pub used: Vec<u32>,
}
#[derive(Default)]
pub(super) struct ResultQuality {
    pub stats: Stats,
    pub bad: Vec<u32>,
    pub reason: Option<&'static str>,
    pub topology: Topology,
}
impl Reference<'_> {
    pub fn check(&self, indices: &[u32], cfg: &Config) -> ResultQuality {
        self.check_positions(indices, cfg, None)
    }
    pub fn check_positions(
        &self,
        indices: &[u32],
        cfg: &Config,
        positions: Option<&[[f32; 3]]>,
    ) -> ResultQuality {
        let src = &self.source;
        let dst = Mesh {
            p: positions
                .map(|all| {
                    all.iter()
                        .map(|p| DVec3::from_array(p.map(f64::from)))
                        .collect()
                })
                .unwrap_or_else(|| src.p.clone()),
            f: triangles(indices),
            ..Mesh::default()
        };
        let top = Topology::from(&dst);
        let mut result = ResultQuality {
            topology: top,
            ..ResultQuality::default()
        };
        if !self.topology.supports(&top) {
            result.reason = Some("topología");
            result.bad = guard_vertices(src, &dst, true);
            return result;
        }
        let diag = src.bounds().diag().max(1e-12);
        let target_tree = Bvh::new(&dst);
        let mut keep = vec![false; src.p.len()];
        for &v in indices {
            keep[v as usize] = true
        }
        let mut sums = Accumulator::default();
        let animated = !self.poses.is_empty();
        let limit = diag * cfg.error / 100.;
        for &v in &self.used {
            if keep[v as usize] && src.p[v as usize] == dst.p[v as usize] {
                sums.n += 1
            } else {
                sums.sample(
                    src,
                    [v; 3],
                    &dst,
                    &target_tree,
                    animated.then_some(false),
                    limit,
                )
            }
        }
        if positions.is_some() {
            for (v, &alive) in keep.iter().enumerate() {
                if alive && src.p[v] != dst.p[v] {
                    sums.sample(&dst, [v as u32; 3], src, &self.tree, None, limit);
                }
            }
        }
        for (m, other, bvh) in [(src, &dst, &target_tree), (&dst, src, &self.tree)] {
            let stride = m.f.len().div_ceil(125_000).max(1);
            for &f in m.f.iter().step_by(stride) {
                sums.sample(
                    m,
                    f,
                    other,
                    bvh,
                    animated.then_some(std::ptr::eq(m, &dst)),
                    limit,
                )
            }
        }
        let score = &mut result.stats;
        score.vertices_and_samples = sums.n;
        score.max_pct = sums.max / diag * 100.;
        score.mean_pct = sums.sum / (sums.n.max(1) as f64 * diag) * 100.;
        score.normal_deg = sums.normal / sums.area.max(1e-30);
        if !score.max_pct.is_finite() || score.max_pct > cfg.error {
            result.reason = Some("distancia");
            result.bad = sums.bad;
            return result;
        }
        if score.normal_deg > cfg.max_normal {
            result.reason = Some("normales");
            return result;
        }
        if animated {
            let summaries = self
                .poses
                .par_iter()
                .map(|pose| {
                    let diagonal = crate::mesh::Bounds::of(pose.p.iter().copied())
                        .diag()
                        .max(1e-12);
                    let mut largest = 0.0_f64;
                    let mut bad = Vec::new();
                    let mut forward = None;
                    let mut backward = None;
                    let mut checked = 0;
                    let limit = (diagonal * cfg.motion_error / 100.).powi(2);
                    for link in &sums.links {
                        let mut err = link.discrepancy(&pose.p);
                        if err > limit {
                            // Un punto puede cambiar de cara más cercana durante
                            // la animación, por ejemplo al separar la mano del torso.
                            let (cache, mesh) = if link.reverse {
                                (&mut backward, src)
                            } else {
                                (&mut forward, &dst)
                            };
                            let (m, tree) = cache.get_or_insert_with(|| {
                                let m = Mesh {
                                    p: pose.p.clone(),
                                    f: mesh.f.clone(),
                                    ..Mesh::default()
                                };
                                let tree = Bvh::new(&m);
                                (m, tree)
                            });
                            let p = centroid(link.from.map(|i| pose.p[i as usize]));
                            err = err.min(tree.nearest(m, p).d2);
                            checked += 1;
                        }
                        if err > limit {
                            bad.extend(link.from);
                            bad.extend(link.to);
                        }
                        largest = largest.max(err);
                    }
                    (largest.sqrt() / diagonal * 100., bad, checked)
                })
                .collect::<Vec<_>>();
            score.pose_samples = self.poses.len();
            for ((max, bad, checked), pose) in summaries.into_iter().zip(&self.poses) {
                score.pose_nearest += checked;
                result.bad.extend(bad);
                if max > score.pose_pct {
                    score.pose_pct = max;
                    score.worst_clip = pose.frame.clip;
                    score.worst_time = pose.frame.seconds
                }
            }
            if score.pose_pct > cfg.motion_error {
                result.reason = Some("deformación");
                return result;
            }
        }
        let losses = silhouette::losses(src, &dst, cfg.resolution);
        score.silhouette_pct = losses.iter().sum::<f64>() / losses.len().max(1) as f64;
        score.worst_view_pct = losses.iter().copied().fold(0., f64::max);
        if losses.is_empty()
            || score.silhouette_pct > cfg.max_silhouette
            || score.worst_view_pct > cfg.max_silhouette * 3.
        {
            result.reason = Some("silueta");
        }
        result
    }
}

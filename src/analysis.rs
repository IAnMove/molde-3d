use crate::{mesh::*, spatial::Bvh};
use glam::DVec3;
use serde::Serialize;

pub const NONE: usize = usize::MAX;

#[derive(Clone, Debug, Serialize, Default)]
pub struct Topology {
    pub vertices: usize,
    pub triangles: usize,
    pub edges: usize,
    pub components: usize,
    pub boundary_edges: usize,
    pub boundary_loops: usize,
    pub nonmanifold_edges: usize,
    pub nonmanifold_vertices: usize,
    pub flipped_edges: usize,
    pub intersections: usize,
    pub degenerate_removed: usize,
    pub euler: i64,
    pub genus: Option<usize>,
    pub volume: Option<f64>,
}
impl Topology {
    pub fn compatible(&self, other: &Self) -> bool {
        self.components == other.components
            && self.boundary_loops == other.boundary_loops
            && self.genus == other.genus
            && self.euler == other.euler
            && (self.boundary_edges > 0) == (other.boundary_edges > 0)
            && other.nonmanifold_edges <= self.nonmanifold_edges
            && other.nonmanifold_vertices <= self.nonmanifold_vertices
            && other.flipped_edges <= self.flipped_edges
            && other.intersections <= self.intersections
            && other.degenerate_removed == 0
    }
    pub fn clean(&self) -> bool {
        self.nonmanifold_edges + self.nonmanifold_vertices + self.flipped_edges + self.intersections
            == 0
    }
}

#[derive(Clone, Debug)]
pub struct Graph {
    /// El lado k va de la esquina k a (k+1)%3. NONE marca borde o incidencia ambigua.
    pub adj: Vec<[usize; 3]>,
    pub angles: Vec<[f32; 3]>,
    pub seams: Vec<[bool; 3]>,
    pub normals: Vec<DVec3>,
    pub areas: Vec<f64>,
    pub vertex_faces: Vec<Vec<usize>>,
    pub component: Vec<usize>,
    pub topology: Topology,
}

struct Union(Vec<usize>);
impl Union {
    fn new(n: usize) -> Self {
        Self((0..n).collect())
    }
    fn root(&mut self, mut x: usize) -> usize {
        while self.0[x] != x {
            self.0[x] = self.0[self.0[x]];
            x = self.0[x];
        }
        x
    }
    fn join(&mut self, x: usize, y: usize) {
        let a = self.root(x);
        let b = self.root(y);
        self.0[a.max(b)] = a.min(b);
    }
}

pub fn uv_seam(m: &Mesh, i: usize, j: usize) -> bool {
    let a = m.surface[i];
    let b = m.surface[j];
    if a.mat != b.mat {
        return true;
    }
    match (a.uv, b.uv) {
        (None, None) => false,
        (Some(u), Some(v)) => m.f[i].iter().enumerate().any(|(k, x)| {
            m.f[j]
                .iter()
                .position(|y| y == x)
                .is_some_and(|l| u[k].distance_squared(v[l]) > 1e-12)
        }),
        _ => true,
    }
}

impl Graph {
    pub fn build(m: &Mesh) -> Self {
        let n = m.f.len();
        let v = m.p.len();
        let mut adj = vec![[NONE; 3]; n];
        let mut angles = vec![[180.; 3]; n];
        let mut seams = vec![[true; 3]; n];
        let mut all = Vec::with_capacity(n * 3);
        let mut normals = Vec::with_capacity(n);
        let mut areas = Vec::with_capacity(n);
        let mut vertex_faces = vec![Vec::new(); v];
        let mut topology = Topology {
            vertices: v,
            triangles: n,
            degenerate_removed: m.removed,
            ..Default::default()
        };
        let mut union = Union::new(n);
        let mut border = Union::new(v);
        let mut degree = vec![0usize; v];
        let mut invalid = vec![false; v];
        for (i, &f) in m.f.iter().enumerate() {
            let c = cross(m.tri(i));
            normals.push(c.normalize_or_zero());
            areas.push(c.length() * 0.5);
            for (k, [a, b]) in edges(f).into_iter().enumerate() {
                vertex_faces[a as usize].push(i);
                all.push((edge(a, b), i * 3 + k));
            }
        }
        all.sort_unstable();
        for group in all.chunk_by(|x, y| x.0 == y.0) {
            topology.edges += 1;
            let [a, b] = group[0].0.map(|x| x as usize);
            let id = group[0].1;
            let (f, k) = (id / 3, id % 3);
            match group.len() {
                1 => {
                    topology.boundary_edges += 1;
                    degree[a] += 1;
                    degree[b] += 1;
                    border.join(a, b);
                }
                2 => {
                    let other = group[1].1;
                    let (g, l) = (other / 3, other % 3);
                    union.join(f, g);
                    if m.f[f][k] == m.f[g][l] {
                        topology.flipped_edges += 1;
                    }
                    adj[f][k] = g;
                    adj[g][l] = f;
                    let angle = normals[f]
                        .dot(normals[g])
                        .clamp(-1., 1.)
                        .acos()
                        .to_degrees() as f32;
                    angles[f][k] = angle;
                    angles[g][l] = angle;
                    let seam = uv_seam(m, f, g);
                    seams[f][k] = seam;
                    seams[g][l] = seam;
                }
                _ => {
                    topology.nonmanifold_edges += 1;
                    invalid[a] = true;
                    invalid[b] = true;
                    for &(_, i) in group {
                        union.join(f, i / 3);
                    }
                }
            }
        }
        drop(all);
        let mut loops = vec![false; v];
        let mut broken = vec![false; v];
        for (i, &d) in degree.iter().enumerate() {
            if d != 0 {
                let r = border.root(i);
                loops[r] = true;
                if d != 2 {
                    invalid[i] = true;
                    broken[r] = true;
                }
            }
        }
        topology.boundary_loops = loops
            .iter()
            .zip(&broken)
            .filter(|(x, y)| **x && !**y)
            .count();
        // La estrella de un vértice debe ser un solo abanico (también detecta dos sólidos que se tocan).
        let mut visited = vec![NONE; n];
        let mut stack = vec![];
        for (i, incident) in vertex_faces.iter().enumerate() {
            if invalid[i] || incident.is_empty() {
                continue;
            }
            let mut seen = 0;
            stack.push(incident[0]);
            while let Some(f) = stack.pop() {
                if visited[f] == i {
                    continue;
                }
                seen += 1;
                visited[f] = i;
                for (k, &g) in adj[f].iter().enumerate() {
                    if g != NONE
                        && visited[g] != i
                        && (m.f[f][k] as usize == i || m.f[f][(k + 1) % 3] as usize == i)
                    {
                        stack.push(g);
                    }
                }
            }
            if seen != incident.len() {
                invalid[i] = true;
            }
        }
        topology.nonmanifold_vertices = invalid.iter().filter(|&&b| b).count();
        let mut components = vec![NONE; n];
        let component: Vec<_> = (0..n)
            .map(|i| {
                let root = union.root(i);
                if components[root] == NONE {
                    components[root] = topology.components;
                    topology.components += 1;
                }
                components[root]
            })
            .collect();
        topology.euler = v as i64 - topology.edges as i64 + n as i64;
        if topology.clean() {
            let twice =
                2 * topology.components as i64 - topology.boundary_loops as i64 - topology.euler;
            if twice >= 0 && twice % 2 == 0 {
                topology.genus = Some(twice as usize / 2);
            }
        }
        Self {
            adj,
            angles,
            seams,
            normals,
            areas,
            vertex_faces,
            component,
            topology,
        }
    }

    pub fn inspect(&self, m: &Mesh, bvh: &Bvh) -> Topology {
        let mut t = self.topology.clone();
        t.intersections = bvh.intersections(m);
        if t.clean() && t.boundary_edges == 0 {
            let origin = m.bounds().center();
            let mut volumes = vec![0.; t.components];
            for i in 0..m.f.len() {
                let [a, b, c] = m.tri(i).map(|x| x - origin);
                volumes[self.component[i]] += a.dot(b.cross(c)) / 6.;
            }
            // El signo de la envolvente importa en cavidades concéntricas.
            t.volume = Some(volumes.iter().sum::<f64>().abs());
        }
        t
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Features {
    pub planar_regions: usize,
    pub planar_area_pct: f64,
    pub sharp_edges: usize,
    pub attribute_seams: usize,
    pub mean_dihedral_deg: f64,
    pub cylinders: usize,
    pub spheres: usize,
    pub conical_regions: usize,
    pub cylindrical_fillets: usize,
    pub spherical_corners: usize,
}
#[derive(Clone, Debug)]
pub struct Analysis {
    pub fits: crate::fit::Fits,
    pub graph: Graph,
    pub bvh: Bvh,
    pub topology: Topology,
    pub features: Features,
    pub planes: Vec<usize>,
}

impl Analysis {
    pub fn new(m: &Mesh) -> Self {
        let (graph, bvh) = rayon::join(|| Graph::build(m), || Bvh::new(m));
        let (topology, fits) =
            rayon::join(|| graph.inspect(m, &bvh), || crate::fit::detect(m, &graph));
        let (planes, mut features) = detect(m, &graph, &fits.curved);
        features.spheres = fits
            .solids
            .iter()
            .filter(|x| matches!(x, Some(crate::fit::Solid::Sphere { .. })))
            .count();
        features.cylinders = fits.cylinders.len();
        features.conical_regions = fits.frusta;
        features.cylindrical_fillets = fits.fillets;
        features.spherical_corners = fits.corners;
        Self {
            graph,
            bvh,
            topology,
            features,
            planes,
            fits,
        }
    }
}
/// Crecimiento con respecto al plano de la semilla. Evita la deriva por encadenar diedros suaves.
pub(crate) fn detect(m: &Mesh, g: &Graph, curved: &[bool]) -> (Vec<usize>, Features) {
    let mut features = Features::default();
    let mut count = 0;
    for (i, adj) in g.adj.iter().enumerate() {
        for (k, &j) in adj.iter().enumerate() {
            if j <= i || j == NONE {
                continue;
            }
            let angle = g.angles[i][k] as f64;
            if angle >= 35. {
                features.sharp_edges += 1;
            }
            if g.seams[i][k] {
                features.attribute_seams += 1;
            }
            features.mean_dihedral_deg += angle;
            count += 1;
        }
    }
    features.mean_dihedral_deg /= count.max(1) as f64;
    let tol = m.bounds().diag() * 1e-5;
    let mut labels = vec![NONE; m.f.len()];
    let mut seen = curved.to_vec();
    let mut group = vec![];
    let mut area = 0.;
    let mut order: Vec<_> = (0..m.f.len()).collect();
    order.sort_unstable_by(|&a, &b| g.areas[b].total_cmp(&g.areas[a]).then(a.cmp(&b)));
    for i in order {
        if seen[i] {
            continue;
        }
        let n = g.normals[i];
        let q = m.tri(i)[0];
        group.clear();
        group.push(i);
        seen[i] = true;
        let mut k = 0;
        while k < group.len() {
            let f = group[k];
            k += 1;
            for j in g.adj[f] {
                if j == NONE || seen[j] || n.dot(g.normals[j]) < 0.99996 {
                    continue;
                }
                if m.tri(j).iter().all(|&p| (p - q).dot(n).abs() <= tol) {
                    seen[j] = true;
                    group.push(j);
                }
            }
        }
        if group.len() >= 4 {
            for &j in &group {
                labels[j] = features.planar_regions;
                area += g.areas[j];
            }
            features.planar_regions += 1;
        }
    }
    features.planar_area_pct = (100. * area / g.areas.iter().sum::<f64>()).min(100.);
    (labels, features)
}

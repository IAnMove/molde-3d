//! Consultas en espacio del modelo. La BVH solo guarda índices y se comparte en lectura.
use crate::mesh::*;
use glam::DVec3;
use rayon::prelude::*;

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub face: usize,
    pub point: DVec3,
    pub bary: DVec3,
    pub d2: f64,
}

/// Regiones de Voronoi del triángulo (Ericson, Real-Time Collision Detection, §5.1.5).
pub fn closest(p: DVec3, [a, b, c]: Points) -> (DVec3, DVec3) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0. && d2 <= 0. {
        return (a, DVec3::X);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0. && d4 <= d3 {
        return (b, DVec3::Y);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0. && d1 >= 0. && d3 <= 0. {
        let v = d1 / (d1 - d3);
        return (a + v * ab, DVec3::new(1. - v, v, 0.));
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0. && d5 <= d6 {
        return (c, DVec3::Z);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0. && d2 >= 0. && d6 <= 0. {
        let w = d2 / (d2 - d6);
        return (a + w * ac, DVec3::new(1. - w, 0., w));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0. && d4 >= d3 && d5 >= d6 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + w * (c - b), DVec3::new(0., 1. - w, w));
    }
    let inv = 1. / (va + vb + vc);
    let v = vb * inv;
    let w = vc * inv;
    (a + ab * v + ac * w, DVec3::new(1. - v - w, v, w))
}

#[derive(Clone, Debug)]
struct Node {
    bounds: Bounds,
    start: usize,
    end: usize,
    right: usize,
}
#[derive(Clone, Debug)]
pub struct Bvh {
    nodes: Vec<Node>,
    order: Vec<usize>,
}

impl Bvh {
    pub fn new(m: &Mesh) -> Self {
        let mut b = Self {
            // Una sola reserva para árboles equilibrados con hojas de 3 a 6 caras.
            nodes: Vec::with_capacity(m.f.len().div_ceil(3) * 2),
            order: (0..m.f.len()).collect(),
        };
        let centers: Vec<_> = (0..m.f.len()).map(|i| centroid(m.tri(i))).collect();
        b.build(m, &centers, 0, m.f.len());
        b
    }
    fn build(&mut self, m: &Mesh, centers: &[DVec3], start: usize, end: usize) -> usize {
        let id = self.nodes.len();
        let indices = &mut self.order[start..end];
        // Los centroides determinan la partición. La caja geométrica se
        // calcula en las hojas y se propaga hacia arriba. Así se leen las
        // posiciones una sola vez en vez de repetirlas en cada nivel.
        let leaf = end - start <= 6;
        let bounds = if leaf {
            Bounds::of(indices.iter().flat_map(|&i| m.tri(i)))
        } else {
            Bounds::of(std::iter::empty())
        };
        self.nodes.push(Node {
            bounds,
            start,
            end,
            right: 0,
        });
        if !leaf {
            let axis = Bounds::of(indices.iter().map(|&i| centers[i]))
                .size()
                .max_position();
            let mid = (start + end) / 2;
            indices.select_nth_unstable_by(mid - start, |&a, &b| {
                centers[a][axis]
                    .total_cmp(&centers[b][axis])
                    .then(a.cmp(&b))
            });
            let left = self.build(m, centers, start, mid);
            let right = self.build(m, centers, mid, end);
            let a = self.nodes[left].bounds;
            let b = self.nodes[right].bounds;
            self.nodes[id].right = right;
            self.nodes[id].bounds = Bounds {
                min: a.min.min(b.min),
                max: a.max.max(b.max),
            };
        }
        id
    }
    /// La conectividad es constante durante un clip. Basta actualizar las
    /// cajas de las hojas y propagar los límites desde abajo.
    pub(crate) fn refit(&mut self, mesh: &Mesh) {
        debug_assert_eq!(mesh.f.len(), self.order.len());
        for id in (0..self.nodes.len()).rev() {
            let node = &self.nodes[id];
            let region = if node.right == 0 {
                Bounds::of(
                    self.order[node.start..node.end]
                        .iter()
                        .flat_map(|&f| mesh.tri(f)),
                )
            } else {
                let a = self.nodes[id + 1].bounds;
                let b = self.nodes[node.right].bounds;
                Bounds {
                    min: a.min.min(b.min),
                    max: a.max.max(b.max),
                }
            };
            self.nodes[id].bounds = region;
        }
    }
    pub fn nearest(&self, m: &Mesh, p: DVec3) -> Hit {
        self.filtered(m, p, |_| true)
            .expect("una BVH requiere al menos una cara válida")
    }
    pub fn filtered(&self, m: &Mesh, p: DVec3, accept: impl Fn(usize) -> bool) -> Option<Hit> {
        let mut hit = Hit {
            point: p,
            bary: DVec3::ZERO,
            d2: f64::INFINITY,
            face: usize::MAX,
        };
        self.visit(m, p, 0, &mut hit, &accept);
        (hit.face != usize::MAX).then_some(hit)
    }
    fn visit(
        &self,
        m: &Mesh,
        p: DVec3,
        id: usize,
        best: &mut Hit,
        accept: &impl Fn(usize) -> bool,
    ) {
        let node = &self.nodes[id];
        if node.right == 0 {
            for &i in &self.order[node.start..node.end] {
                if !accept(i) {
                    continue;
                }
                let (point, bary) = closest(p, m.tri(i));
                let d2 = point.distance_squared(p);
                if d2 < best.d2 || d2 == best.d2 && i < best.face {
                    *best = Hit {
                        point,
                        bary,
                        d2,
                        face: i,
                    };
                }
            }
        } else {
            let a = id + 1;
            let b = node.right;
            let da = self.nodes[a].bounds.distance2(p);
            let db = self.nodes[b].bounds.distance2(p);
            let order = if da < db {
                [(a, da), (b, db)]
            } else {
                [(b, db), (a, da)]
            };
            for (child, d) in order {
                if d <= best.d2 {
                    self.visit(m, p, child, best, accept);
                }
            }
        }
    }
    fn candidates(&self, id: usize, region: Bounds, f: &mut impl FnMut(usize)) {
        let node = &self.nodes[id];
        if !region.overlap(node.bounds) {
            return;
        }
        if node.right == 0 {
            for &i in &self.order[node.start..node.end] {
                f(i);
            }
        } else {
            self.candidates(id + 1, region, f);
            self.candidates(node.right, region, f);
        }
    }
    /// Detección numérica por pares. Incluye solapes coplanares y contactos no incidentes.
    pub fn intersections(&self, m: &Mesh) -> usize {
        (0..m.f.len())
            .into_par_iter()
            .map(|i| {
                let tri = m.tri(i);
                let region = Bounds::of(tri);
                let mut count = 0;
                self.candidates(0, region, &mut |j| {
                    if j <= i {
                        return;
                    }
                    let other = m.tri(j);
                    if !region.overlap(Bounds::of(other)) {
                        return;
                    }
                    if face_contact(m.f[i], tri, m.f[j], other) {
                        count += 1;
                    }
                });
                count
            })
            .sum()
    }

    /// Marca incidentes de ambos lados de un contacto, incluidos pares
    /// con índices anteriores. No materializa un vector de todos los pares.
    pub(crate) fn has_contact(&self, m: &Mesh, i: usize) -> bool {
        let tri = m.tri(i);
        let region = Bounds::of(tri);
        let mut touches = false;
        self.candidates(0, region, &mut |j| {
            if i != j && !touches {
                let other = m.tri(j);
                touches =
                    region.overlap(Bounds::of(other)) && face_contact(m.f[i], tri, m.f[j], other);
            }
        });
        touches
    }
}

/// Contacto entre dos caras que excede su arista o vértice común, si lo hay.
pub(crate) fn face_contact(f: Tri, tri: Points, g: Tri, other: Points) -> bool {
    // Una cara con índices repetidos no tiene un vértice opuesto definido.
    let collapsed = |[a, b, c]: Tri| a == b || b == c || c == a;
    if collapsed(f) || collapsed(g) {
        return false;
    }
    let shared = f.map(|v| g.contains(&v));
    let n = shared.iter().filter(|&&b| b).count();
    if n == 3 {
        return true;
    }
    if n == 2 {
        // Dos adyacentes solo se pueden solapar fuera de la arista si son coplanares.
        let k = shared.iter().position(|&b| !b).unwrap();
        let a = tri[(k + 1) % 3];
        let e = tri[(k + 2) % 3] - a;
        let opposite = other[g.iter().position(|v| !f.contains(v)).unwrap()];
        let na = e.cross(tri[k] - a).normalize_or_zero();
        let nb = e.cross(opposite - a).normalize_or_zero();
        return na.dot(nb) > 1. - 1e-12;
    }
    let mut a = tri;
    let mut b = other;
    if n == 1 {
        // Excluye únicamente el contacto legítimo en el vértice común.
        let v = shared.iter().position(|&b| b).unwrap();
        let w = g.iter().position(|&x| x == f[v]).unwrap();
        a[v] = a[v].lerp(centroid(a), 1e-7);
        b[w] = b[w].lerp(centroid(b), 1e-7);
    }
    intersects(a, b)
}

/// BVH de conectividad fija y cajas actualizables para colapsos locales.
/// Los índices de caras se conservan hasta compactar la malla.
pub(crate) struct MovingBvh {
    bvh: Bvh,
    leaf: Vec<usize>,
    parent: Vec<usize>,
}
impl MovingBvh {
    pub fn new(bvh: &Bvh) -> Self {
        let mut leaf = vec![0; bvh.order.len()];
        let mut parent = vec![0; bvh.nodes.len()];
        for (i, n) in bvh.nodes.iter().enumerate() {
            if n.right != 0 {
                parent[i + 1] = i;
                parent[n.right] = i;
            } else {
                for &face in &bvh.order[n.start..n.end] {
                    leaf[face] = i;
                }
            }
        }
        Self {
            bvh: bvh.clone(),
            leaf,
            parent,
        }
    }
    pub fn query(&self, region: Bounds, mut f: impl FnMut(usize)) {
        self.bvh.candidates(0, region, &mut f);
    }
    pub fn update(&mut self, faces: &[Tri], points: &[DVec3], changed: &[usize]) {
        let nodes = &mut self.bvh.nodes;
        for &face in changed {
            let mut id = self.leaf[face];
            loop {
                let node = &nodes[id];
                let bounds = if node.right == 0 {
                    Bounds::of(
                        self.bvh.order[node.start..node.end]
                            .iter()
                            .copied()
                            .filter(|&j| faces[j][0] != u32::MAX)
                            .flat_map(|j| faces[j].map(|x| points[x as usize])),
                    )
                } else {
                    let a = nodes[id + 1].bounds;
                    let b = nodes[node.right].bounds;
                    Bounds {
                        min: a.min.min(b.min),
                        max: a.max.max(b.max),
                    }
                };
                if node.bounds.min == bounds.min && node.bounds.max == bounds.max {
                    break;
                }
                nodes[id].bounds = bounds;
                if id == 0 {
                    break;
                }
                id = self.parent[id];
            }
        }
    }
}

/// Teorema del eje separador, con ejes en el plano para la degeneración coplanar.
fn intersects(a: Points, b: Points) -> bool {
    let origin = a[0];
    let a = a.map(|v| v - origin);
    let b = b.map(|v| v - origin);
    let axes = |[a, b, c]: Points| [b - a, c - b, a - c];
    let ea = axes(a);
    let eb = axes(b);
    let na = cross(a);
    let nb = cross(b);
    let scale = ea
        .iter()
        .chain(&eb)
        .map(|p| p.length_squared())
        .fold(0., f64::max)
        .sqrt();
    let separated = |axis: DVec3| {
        let da = a.map(|p| axis.dot(p));
        let db = b.map(|p| axis.dot(p));
        let eps = axis.length() * scale * 1e-12;
        let lo = |d: [f64; 3]| d[0].min(d[1]).min(d[2]);
        let hi = |d: [f64; 3]| d[0].max(d[1]).max(d[2]);
        hi(da) + eps < lo(db) || hi(db) + eps < lo(da)
    };
    if separated(na) || separated(nb) {
        return false;
    }
    for x in ea {
        if separated(na.cross(x)) {
            return false;
        }
        for y in eb {
            if separated(x.cross(y)) {
                return false;
            }
        }
    }
    !eb.iter().any(|e| separated(nb.cross(*e)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn barycentric() {
        let t = [DVec3::ZERO, DVec3::X, DVec3::Y];
        for (p, q) in [
            (DVec3::new(0.2, 0.4, 1.), DVec3::new(0.2, 0.4, 0.)),
            (DVec3::ONE, DVec3::new(0.5, 0.5, 0.)),
            (-DVec3::ONE, DVec3::ZERO),
        ] {
            let (x, w) = closest(p, t);
            assert!(x.distance(q) < 1e-12 && (w.element_sum() - 1.).abs() < 1e-12);
        }
    }
    #[test]
    fn overlapping() {
        let t = [DVec3::ZERO, DVec3::X, DVec3::Y];
        assert!(!intersects(t, t.map(|x| x + DVec3::splat(1.))));
        assert!(intersects(t, t.map(|x| x + DVec3::new(0.1, 0.2, 0.))));
        assert!(!intersects(t, t.map(|x| x + DVec3::new(0.6, 0.6, 0.))));
        assert!(intersects(
            t,
            [
                DVec3::new(0.1, 0.1, -1.),
                DVec3::new(0.5, 0.5, 1.),
                DVec3::X * 2.
            ]
        ));
    }
}

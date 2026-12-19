//! Ajustes algebraicos seguidos de un contraste de residuos geométricos.
//! Todos se calculan sobre la malla, sin consultar nombres, metadatos ni el generador.
use crate::{
    analysis::{Graph, NONE},
    mesh::*,
};
use glam::{DMat3, DVec2, DVec3};

#[derive(Clone, Copy, Debug)]
pub struct Cylinder {
    pub origin: DVec3,
    pub axis: DVec3,
    pub radius: f64,
    pub area: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub origin: DVec3,
    pub basis: DMat3,
    pub half: DVec3,
    pub radius: f64,
}
#[derive(Clone, Copy, Debug)]
pub enum Solid {
    Sphere { center: DVec3, radius: f64 },
    Block(Block),
}
#[derive(Clone, Debug, Default)]
pub struct Fits {
    pub solids: Vec<Option<Solid>>,
    pub cylinders: Vec<Cylinder>,
    pub curved: Vec<bool>,
    pub frusta: usize,
    pub fillets: usize,
    pub corners: usize,
}

fn outer(x: DVec3) -> DMat3 {
    DMat3::from_cols(x * x.x, x * x.y, x * x.z)
}
fn sphere(p: &[DVec3], tol: f64) -> Option<Solid> {
    if p.len() < 12 {
        return None;
    }
    let mean = p.iter().copied().sum::<DVec3>() / p.len() as f64;
    let mut a = DMat3::ZERO;
    let mut b = DVec3::ZERO;
    for &v in p {
        let q = v - mean;
        a += outer(q);
        b += q * q.length_squared() * 0.5;
    }
    if a.determinant().abs() < 1e-12 * a.x_axis.x.powi(3) || a.determinant() == 0. {
        return None;
    }
    let center = mean + a.inverse() * b;
    let r = p.iter().map(|&v| v.distance(center)).sum::<f64>() / p.len() as f64;
    if r > 2. * Bounds::of(p.iter().copied()).diag() || !r.is_finite() {
        return None;
    }
    p.iter()
        .all(|v| (v.distance(center) - r).abs() < tol)
        .then_some(Solid::Sphere { center, radius: r })
}

fn block(p: &[DVec3], basis: DMat3, tol: f64) -> Option<Solid> {
    let proj = basis.transpose();
    let bounds = Bounds::of(p.iter().map(|&x| proj * x));
    let half = bounds.size() * 0.5;
    let c = bounds.center();
    let small = half.min_element();
    if small < tol {
        return None;
    }
    // La esquina más alejada de los planos de soporte determina el radio de redondeo.
    let gap = |v: DVec3| half - (proj * v - c).abs();
    let d = p
        .iter()
        .map(|&v| gap(v))
        .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))?;
    let mut low = 0.;
    let mut high = small;
    for _ in 0..50 {
        let r = (low + high) * 0.5;
        if (DVec3::splat(r) - d).max(DVec3::ZERO).length() > r {
            high = r;
        } else {
            low = r;
        }
    }
    let r = if low < tol { 0. } else { low };
    if r >= small - tol {
        return None;
    }
    let core = half - DVec3::splat(r);
    let ok = p.iter().all(|&x| {
        let q = (proj * x - c).abs() - core;
        let sdf = q.max(DVec3::ZERO).length() + q.max_element().min(0.) - r;
        sdf.abs() <= tol
    });
    ok.then_some(Solid::Block(Block {
        origin: basis * c,
        basis,
        half,
        radius: r,
    }))
}

fn circle(points: &[DVec2]) -> Option<(DVec2, f64)> {
    let mut xx = 0.;
    let mut xy = 0.;
    let mut yy = 0.;
    let mut b = DVec2::ZERO;
    let mean = points.iter().copied().sum::<DVec2>() / points.len() as f64;
    for &p in points {
        let v = p - mean;
        xx += v.x * v.x;
        xy += v.x * v.y;
        yy += v.y * v.y;
        b += v * (v.length_squared() * 0.5);
    }
    let det = xx * yy - xy * xy;
    if det <= 1e-10 * (xx + yy).powi(2) {
        return None;
    }
    let center = mean + DVec2::new(yy * b.x - xy * b.y, xx * b.y - xy * b.x) / det;
    let radius = points.iter().map(|v| v.distance(center)).sum::<f64>() / points.len() as f64;
    Some((center, radius))
}

fn cylinder(m: &Mesh, g: &Graph, group: &[usize]) -> Option<Cylinder> {
    if group.len() < 12 {
        return None;
    }
    let start = g.normals[group[0]];
    let across = group
        .iter()
        .map(|&i| g.normals[i])
        .min_by(|a, b| start.dot(*a).abs().total_cmp(&start.dot(*b).abs()))?;
    if start.dot(across).abs() > 0.92 {
        return None;
    }
    let mut axis = start.cross(across).normalize();
    let mut cov = DMat3::ZERO;
    let mut area = 0.;
    for &i in group {
        area += g.areas[i];
        cov += outer(g.normals[i]) * g.areas[i];
    }
    let matrix = (cov / area + DMat3::IDENTITY * 1e-8).inverse();
    for _ in 0..4 {
        axis = (matrix * axis).normalize_or_zero();
    }
    if axis.length_squared() < 0.9 || group.iter().any(|&i| axis.dot(g.normals[i]).abs() > 0.015) {
        return None;
    }
    if axis[axis.abs().max_position()] < 0. {
        axis = -axis;
    }
    let u = axis.any_orthonormal_vector();
    let v = axis.cross(u);
    let center = m.tri(group[0])[0];
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let points: Vec<_> = group
        .iter()
        .flat_map(|&i| m.tri(i))
        .map(|x| {
            let d = x - center;
            let y = d.dot(axis);
            min = min.min(y);
            max = max.max(y);
            DVec2::new(d.dot(u), d.dot(v))
        })
        .collect();
    let (c, r) = circle(&points)?;
    if max - min < r * 1e-5
        || points
            .iter()
            .any(|&p| (p.distance(c) - r).abs() > r * 0.0005)
    {
        return None;
    }
    Some(Cylinder {
        origin: center + c.x * u + c.y * v + axis * (min + max) * 0.5,
        axis,
        radius: r,
        area,
    })
}

pub fn detect(m: &Mesh, g: &Graph) -> Fits {
    let mut fits = Fits {
        curved: vec![false; m.f.len()],
        ..Default::default()
    };
    let mut faces = vec![vec![]; g.topology.components];
    for (i, &id) in g.component.iter().enumerate() {
        faces[id].push(i);
    }
    let mut visited = vec![false; m.f.len()];
    let mut group = vec![];
    for component in faces {
        let points: Vec<_> = component.iter().flat_map(|&i| m.tri(i)).collect();
        let tol = Bounds::of(points.iter().copied()).diag() * 0.00002;
        let mut solid = None;
        if component.len() >= 12 && component.iter().all(|&i| !g.adj[i].contains(&NONE)) {
            solid = sphere(&points, tol).or_else(|| block(&points, DMat3::IDENTITY, tol));
            if solid.is_none() {
                let largest = |ids: &[usize]| {
                    ids.iter()
                        .max_by(|&&i, &&j| g.areas[i].total_cmp(&g.areas[j]))
                        .map(|&i| g.normals[i])
                };
                let x = largest(&component).unwrap();
                let perp: Vec<_> = component
                    .iter()
                    .copied()
                    .filter(|&i| g.normals[i].dot(x).abs() < 1e-4)
                    .collect();
                if let Some(y) = largest(&perp) {
                    let z = x.cross(y).normalize();
                    let basis = DMat3::from_cols(x, z.cross(x), z);
                    solid = block(&points, basis, tol);
                }
            }
        }
        fits.solids.push(solid);
        if matches!(solid, Some(Solid::Sphere { .. })) {
            for &f in &component {
                fits.curved[f] = true;
            }
            continue;
        }
        if let Some(Solid::Block(b)) = solid {
            if b.radius > 0. {
                // Los planos de soporte, las doce bandas y los ocho octantes
                // se distinguen en el marco de la caja ajustada.
                let core = b.half - DVec3::splat(b.radius);
                for &f in &component {
                    let p = b.basis.transpose() * (centroid(m.tri(f)) - b.origin);
                    let dims = (p.abs() - core)
                        .to_array()
                        .iter()
                        .filter(|&&d| d > tol)
                        .count();
                    fits.curved[f] = dims >= 2;
                }
                fits.fillets += 12;
                fits.corners += 8;
            }
            continue;
        }
        let start = fits.cylinders.len();
        let mut possible_cones = vec![];
        for &seed in &component {
            if visited[seed] {
                continue;
            }
            group.clear();
            group.push(seed);
            visited[seed] = true;
            let mut k = 0;
            while k < group.len() {
                let i = group[k];
                k += 1;
                for (e, j) in g.adj[i].into_iter().enumerate() {
                    if j != NONE && !visited[j] && g.angles[i][e] < 32. {
                        visited[j] = true;
                        group.push(j);
                    }
                }
            }
            if let Some(cyl) = cylinder(m, g, &group) {
                for &f in &group {
                    fits.curved[f] = true;
                }
                fits.cylinders.push(cyl);
            } else if group.len() >= 12 {
                possible_cones.push(group.clone());
            }
        }
        if let Some(c) = fits.cylinders[start..]
            .iter()
            .max_by(|a, b| a.area.total_cmp(&b.area))
        {
            for group in possible_cones {
                let project = |p: DVec3| {
                    let d = p - c.origin;
                    let h = d.dot(c.axis);
                    DVec2::new((d - h * c.axis).length(), h)
                };
                let base = project(m.tri(group[0])[0]);
                let far = group
                    .iter()
                    .flat_map(|&f| m.tri(f))
                    .map(project)
                    .max_by(|a, b| {
                        a.distance_squared(base)
                            .total_cmp(&b.distance_squared(base))
                    })
                    .unwrap();
                let line = (far - base).normalize_or_zero();
                if line.abs().min_element() < 0.025 {
                    continue;
                }
                if group
                    .iter()
                    .flat_map(|&f| m.tri(f))
                    .map(project)
                    .all(|p| (p - base).perp_dot(line).abs() < tol)
                {
                    for &f in &group {
                        fits.curved[f] = true;
                    }
                    fits.frusta += 1;
                }
            }
        }
    }
    fits.cylinders.sort_by(|a, b| b.area.total_cmp(&a.area));
    fits
}

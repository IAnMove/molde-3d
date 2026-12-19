use crate::mesh::*;
use glam::{DVec2, DVec3};
use rayon::prelude::*;

pub const VIEWS: [[f64; 3]; 9] = [
    [1., 0., 0.],
    [0., 1., 0.],
    [0., 0., 1.],
    [1., 1., 1.],
    [-1., 1., 1.],
    [1., 1., -1.],
    [-1., 1., -1.],
    [1., 0., 1.],
    [-1., 0., 1.],
];

/// La misma regla de relleno para las medidas y las máscaras de trabajo.
/// La poda usa otras orientaciones, otro encuadre y otra resolución.
#[derive(Clone, Copy)]
pub(crate) struct Projection {
    center: DVec3,
    u: DVec3,
    v: DVec3,
    scale: f64,
    size: usize,
}

impl Projection {
    pub fn new(center: DVec3, dir: DVec3, dimension: f64, size: usize) -> Self {
        let up = if dir.y.abs() > 0.98 {
            DVec3::Z
        } else {
            DVec3::Y
        };
        let u = up.cross(dir).normalize();
        Self {
            center,
            u,
            v: dir.cross(u),
            scale: (size - 2) as f64 / dimension,
            size,
        }
    }

    pub fn point(&self, p: DVec3) -> DVec2 {
        let p = p - self.center;
        DVec2::new(p.dot(self.u), p.dot(self.v)) * self.scale
            + DVec2::splat((self.size - 1) as f64 * 0.5)
    }

    pub fn raster(&self, [a, b, c]: [DVec2; 3], mut visit: impl FnMut(usize)) {
        let size = self.size;
        let min = a.min(b).min(c).ceil().max(DVec2::ZERO);
        let max = a.max(b).max(c).floor().min(DVec2::splat(size as f64 - 1.));
        let e = b - a;
        let g = c - a;
        let det = e.perp_dot(g);
        if det.abs() < 1e-12 || min.x > max.x || min.y > max.y {
            return;
        }
        let d = 1. / det;
        for y in min.y as usize..=max.y as usize {
            for x in min.x as usize..=max.x as usize {
                let p = DVec2::new(x as f64, y as f64) - a;
                let b = p.perp_dot(g) * d;
                let c = e.perp_dot(p) * d;
                if b >= -1e-9 && c >= -1e-9 && b + c <= 1. + 1e-9 {
                    visit(y * size + x);
                }
            }
        }
    }

    pub fn draw(&self, m: &Mesh, mut visit: impl FnMut(usize)) {
        let pos: Vec<_> = m.p.iter().map(|&p| self.point(p)).collect();
        for f in &m.f {
            self.raster(f.map(|i| pos[i as usize]), &mut visit);
        }
    }

    pub fn mask(&self, m: &Mesh) -> Vec<bool> {
        let mut image = vec![false; self.size * self.size];
        self.draw(m, |i| image[i] = true);
        image
    }
}

pub fn losses(a: &Mesh, b: &Mesh, size: usize) -> Vec<f64> {
    let ba = a.bounds();
    let bb = b.bounds();
    let bounds = Bounds {
        min: ba.min.min(bb.min),
        max: ba.max.max(bb.max),
    };
    VIEWS
        .par_iter()
        .filter_map(|&view| {
            let dir = DVec3::from_array(view).normalize();
            let projection = Projection::new(bounds.center(), dir, bounds.diag(), size);
            let x = projection.mask(a);
            let y = projection.mask(b);
            let mut union = 0;
            let mut both = 0;
            for (u, v) in x.into_iter().zip(y) {
                union += usize::from(u || v);
                both += usize::from(u && v);
            }
            // Dos siluetas vacías, por ejemplo una lámina de canto, no aportan evidencia.
            (union != 0).then(|| 100. * (1. - both as f64 / union as f64))
        })
        .collect()
}

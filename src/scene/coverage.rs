//! Control de cobertura durante una contracción. La máscara base es fija.
//! El contador de caras por píxel permite simular la sustitución del anillo
//! sin tener que renderizar el modelo completo tras cada cambio.
use super::Config;
use crate::{
    mesh::{Mesh, Tri},
    metrics::silhouette::{Projection, VIEWS},
};
use glam::{DVec2, DVec3};

const UNTOUCHED: i32 = i32::MIN;
struct Plane {
    projection: Projection,
    pos: Vec<DVec2>,
    base: Vec<bool>,
    coverage: Vec<i32>,
    delta: Vec<i32>,
    touched: Vec<usize>,
    union: i64,
    lost: i64,
    pending: (i64, i64),
}
impl Plane {
    fn new(source: &Mesh, projection: Projection, size: usize) -> Self {
        let pos = source
            .p
            .iter()
            .map(|&p| projection.point(p))
            .collect::<Vec<_>>();
        let mut coverage = vec![0i32; size * size];
        for f in &source.f {
            projection.raster(f.map(|v| pos[v as usize]), |j| coverage[j] += 1);
        }
        let base = coverage.iter().map(|&c| c > 0).collect::<Vec<_>>();
        let union = base.iter().filter(|&&b| b).count() as i64;
        Self {
            projection,
            pos,
            base,
            coverage,
            delta: vec![UNTOUCHED; size * size],
            touched: Vec::new(),
            union,
            lost: 0,
            pending: (0, 0),
        }
    }
    fn mark(&mut self, face: Tri, change: i32) {
        let xy = face.map(|v| self.pos[v as usize]);
        self.projection.raster(xy, |pixel| {
            if self.delta[pixel] == UNTOUCHED {
                self.touched.push(pixel);
                self.delta[pixel] = change;
            } else {
                self.delta[pixel] += change;
            }
        });
    }
    fn predict(&mut self, remove: &[u32], faces: &[Tri], insert: &[(usize, Tri)]) -> Option<f64> {
        for &idx in remove {
            self.mark(faces[idx as usize], -1);
        }
        for &(_, t) in insert {
            self.mark(t, 1);
        }
        let mut lost = self.lost;
        let mut union = self.union;
        for &j in &self.touched {
            let prev = self.coverage[j];
            let after = prev + self.delta[j];
            debug_assert!(after >= 0);
            let d = i64::from(after > 0) - i64::from(prev > 0);
            if self.base[j] {
                lost -= d;
            } else {
                lost += d;
                union += d;
            }
        }
        self.pending = (lost, union);
        (union > 0).then_some(100. * lost as f64 / union as f64)
    }
    fn finish(&mut self, accept: bool) {
        if accept {
            (self.lost, self.union) = self.pending;
        }
        for j in self.touched.drain(..) {
            if accept {
                self.coverage[j] += self.delta[j];
            }
            self.delta[j] = UNTOUCHED;
        }
    }
}

pub(super) struct Coverage {
    views: Vec<Plane>,
    limit: f64,
}
impl Coverage {
    pub fn new(source: &Mesh, cfg: &Config) -> Self {
        let bounds = source.bounds();
        let size = cfg.resolution.min(640);
        let views = VIEWS
            .iter()
            .map(|&v| {
                let p = Projection::new(
                    bounds.center(),
                    DVec3::from_array(v).normalize(),
                    bounds.diag(),
                    size,
                );
                Plane::new(source, p, size)
            })
            .collect();
        Self {
            views,
            limit: cfg.max_silhouette,
        }
    }
    pub fn accept(&mut self, remove: &[u32], faces: &[Tri], insert: &[(usize, Tri)]) -> bool {
        let mut sum = 0.;
        let mut n = 0;
        let mut ok = true;
        let mut checked = 0;
        for view in &mut self.views {
            checked += 1;
            if let Some(loss) = view.predict(remove, faces, insert) {
                sum += loss;
                n += 1;
                if loss > self.limit * 3.0 {
                    ok = false;
                    break;
                }
            }
        }
        ok &= n > 0 && sum <= self.limit * n as f64;
        for view in &mut self.views[..checked] {
            view.finish(ok);
        }
        ok
    }
}

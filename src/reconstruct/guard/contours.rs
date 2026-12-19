//! Control de cobertura proyectada. La evaluación pública utiliza cámaras distintas.
//! Se mantienen números de capas porque al retirar un triángulo puede aparecer
//! otro detrás. Solo cambiamos las cuentas cuando se acepta todo el parche.
use crate::{
    mesh::{Mesh, Points},
    metrics::silhouette::Projection,
};
use glam::DVec3;
use rayon::prelude::*;
use std::mem;

const SIZE: usize = 384;
const VIEWS: usize = 16;

struct View {
    camera: Projection,
    target: Vec<bool>,
    coverage: Vec<i32>,
}

fn direction(i: usize) -> DVec3 {
    // Espiral de Fibonacci en un hemisferio. Evita las vistas axiales.
    let z = (i as f64 + 0.5) / VIEWS as f64;
    let r = (1. - z * z).sqrt();
    let theta = (i as f64 + 0.5) * std::f64::consts::PI * (3. - 5.0_f64.sqrt());
    DVec3::new(theta.cos() * r, z, theta.sin() * r)
}

pub(in crate::reconstruct) struct Contours {
    views: Vec<View>,
    delta: Vec<i32>,
    touched: Vec<usize>,
    staged: Vec<(usize, usize, i32)>,
    allowance: i64,
    pub rejected: usize,
    pub change: i64,
}

impl Contours {
    pub fn new(source: &Mesh, seed: &Mesh, detail: f64) -> Self {
        let bounds = source.bounds();
        let views = (0..VIEWS)
            .into_par_iter()
            .map(|i| {
                // El encuadre se fija una vez. Hay margen para la superficie nueva.
                let camera =
                    Projection::new(bounds.center(), direction(i), bounds.diag() * 1.04, SIZE);
                let mut coverage = vec![0; SIZE * SIZE];
                camera.draw(seed, |i| coverage[i] += 1);
                View {
                    camera,
                    target: camera.mask(source),
                    coverage,
                }
            })
            .collect();
        Self {
            views,
            delta: vec![0; SIZE * SIZE],
            touched: Vec::new(),
            staged: Vec::new(),
            allowance: ((1. - detail) * 3.).floor() as i64,
            rejected: 0,
            change: 0,
        }
    }

    /// Después de revertir una zona en conflicto las cuentas incrementales
    /// pueden corresponder a una propuesta anterior. Volver a rasterizar
    /// mide la variación neta respecto a la semilla sin retocar sus contadores.
    pub fn final_change(&self, result: &Mesh) -> i64 {
        self.change
            + self
                .views
                .par_iter()
                .map(|view| {
                    let mask = view.camera.mask(result);
                    mask.into_iter()
                        .zip(&view.coverage)
                        .zip(&view.target)
                        .map(|((now, &count), &truth)| {
                            i64::from(now != truth) - i64::from((count > 0) != truth)
                        })
                        .sum::<i64>()
                })
                .sum::<i64>()
    }

    /// 'old' y 'new' contienen exclusivamente las caras del parche. Una
    /// cuenta que pasa de 4 a 2 conserva la silueta. Una que pasa de 1 a 0
    /// descubre fondo, lo cual puede corregir o producir un error.
    pub fn accept(
        &mut self,
        old: impl Iterator<Item = Points> + Clone,
        new: impl Iterator<Item = Points> + Clone,
    ) -> bool {
        let mut damage = 0_i64;
        let delta = &mut self.delta;
        let touched = &mut self.touched;
        self.staged.clear();
        for (v, view) in self.views.iter().enumerate() {
            let mut raster = |face: Points, amount: i32| {
                let tri = face.map(|p| view.camera.point(p));
                view.camera.raster(tri, |i| {
                    if delta[i] == 0 {
                        touched.push(i);
                    }
                    delta[i] += amount;
                });
            };
            for face in old.clone() {
                raster(face, -1);
            }
            for face in new.clone() {
                raster(face, 1);
            }
            for i in touched.drain(..) {
                // Con dos pasos por cero puede haber una segunda entrada
                // para el mismo píxel. Solo la primera lee el cambio neto.
                let d = mem::take(&mut delta[i]);
                if d == 0 {
                    continue;
                }
                let before = view.coverage[i];
                let after = before + d;
                debug_assert!(after >= 0);
                if (before > 0) != (after > 0) {
                    damage += if (after > 0) == view.target[i] { -1 } else { 1 };
                }
                self.staged.push((v, i, after));
            }
        }
        if damage > self.allowance {
            self.rejected += 1;
            return false;
        }
        self.change += damage;
        for (v, i, n) in self.staged.drain(..) {
            self.views[v].coverage[i] = n;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        metrics::silhouette::VIEWS as AUDIT,
        samples::{Sample, generate},
    };
    #[test]
    fn training_directions_are_separate_from_evaluation() {
        for i in 0..VIEWS {
            let d = direction(i);
            assert!((d.length() - 1.).abs() < 1e-12);
            for camera in AUDIT {
                assert!(d.dot(DVec3::from_array(camera).normalize()).abs() < 0.99999);
            }
        }
    }

    #[test]
    fn incremental_layers_match_a_full_rebuild_after_rejection_and_commit() {
        let src = generate(Sample::Box, 4, 2718).unwrap();
        let mut checker = Contours::new(&src, &src, 1.);
        let original = || (0..src.f.len()).map(|i| src.tri(i));
        let empty = std::iter::empty::<Points>();
        let assert_same = |checker: &Contours, mesh: &Mesh| {
            for v in &checker.views {
                let mut counts = vec![0; SIZE * SIZE];
                v.camera.draw(mesh, |i| counts[i] += 1);
                assert_eq!(v.coverage, counts);
            }
        };
        assert!(!checker.accept(original(), empty.clone()));
        assert_same(&checker, &src);
        // Añadir una capa por detrás no debe penalizar la proyección.
        assert!(checker.accept(empty.clone(), original()));
        let mut twice = src.clone();
        twice.f.extend_from_slice(&src.f);
        assert_same(&checker, &twice);
        assert!(checker.accept(original(), empty.clone()));
        assert_same(&checker, &src);
        assert!(checker.accept(original(), original().chain(original())));
        assert_same(&checker, &twice);
        assert_eq!(checker.change, 0);
        let mut scaled = src.clone();
        for p in &mut scaled.p {
            *p *= 0.86;
        }
        let mut closer = Contours::new(&src, &scaled, 1.);
        assert!(closer.accept((0..scaled.f.len()).map(|i| scaled.tri(i)), original()));
        assert!(closer.change < 0);
        assert_same(&closer, &src);
        assert_eq!(closer.final_change(&src), closer.change);
        assert_eq!(closer.final_change(&scaled), 0);
        assert!(checker.final_change(&scaled) > 0);
    }
}

//! Campo de distancias firmadas en una banda estrecha. El signo se estima
//! con seis recuentos de cruces orientados. La magnitud procede del BVH
//! original. Marching Tetrahedra extrae una superficie con lados compartidos.
//! El método reinterpreta el volumen. No intenta conservar la conectividad.
use super::{Params, Steps, guard, relax};
use crate::{analysis::Analysis, mesh::*};
use anyhow::{Result, ensure};
use glam::DVec3;
use rayon::prelude::*;
use std::collections::HashMap;

struct Grid {
    size: [usize; 3],
    stride: [usize; 3],
    origin: DVec3,
    step: f64,
}

impl Grid {
    fn new(m: &Mesh, resolution: usize) -> Self {
        let b = m.bounds();
        let delta = b.max - b.min;
        let step = delta.max_element() / (resolution - 5) as f64;
        let size = delta.to_array().map(|d| (d / step).ceil() as usize + 5);
        // Evita que una columna de muestreo se alinee exactamente con
        // todas las diagonales de una cuadrícula de entrada.
        let offset = DVec3::from_array(size.map(|d| 0.5 * (d - 1) as f64))
            + DVec3::new(0.013, -0.019, 0.023);
        Self {
            size,
            stride: [1, size[0], size[0] * size[1]],
            origin: b.center() - step * offset,
            step,
        }
    }

    fn count(&self) -> usize {
        self.size.into_iter().product()
    }

    fn position(&self, id: usize) -> DVec3 {
        let coords = std::array::from_fn(|k| ((id / self.stride[k]) % self.size[k]) as f64);
        self.origin + self.step * DVec3::from_array(coords)
    }

    fn signs(&self, m: &Mesh) -> Vec<u8> {
        let mut votes = vec![0u8; self.count()];
        let mut crossings = vec![0i32; self.count()];
        let points: Vec<_> = m.p.iter().map(|&p| (p - self.origin) / self.step).collect();
        for z in 0..3 {
            let x = (z + 1) % 3;
            let y = (z + 2) % 3;
            let [sx, sy, sz] = [x, y, z].map(|i| self.stride[i]);
            crossings.fill(0);
            for &f in &m.f {
                let [a, b, c] = f.map(|v| points[v as usize]);
                let u = b - a;
                let v = c - a;
                let det = u[x] * v[y] - u[y] * v[x];
                if det.abs() < 1e-14 {
                    continue;
                }
                let low = a.min(b).min(c).ceil();
                let high = a.max(b).max(c).floor();
                let sign = if det > 0. { 1 } else { -1 };
                for j in low[y] as usize..=high[y] as usize {
                    for i in low[x] as usize..=high[x] as usize {
                        let h = i as f64 - a[x];
                        let k = j as f64 - a[y];
                        let r = (h * v[y] - k * v[x]) / det;
                        let s = (k * u[x] - h * u[y]) / det;
                        if r < 0. || s < 0. || r + s > 1. {
                            continue;
                        }
                        let depth = (a[z] + r * u[z] + s * v[z]).ceil() as usize;
                        if depth < self.size[z] {
                            crossings[i * sx + j * sy + depth * sz] += sign;
                        }
                    }
                }
            }
            for j in 1..self.size[y] - 1 {
                for i in 1..self.size[x] - 1 {
                    let start = i * sx + j * sy;
                    let total: i32 = (0..self.size[z]).map(|k| crossings[start + k * sz]).sum();
                    let mut sum = 0;
                    for k in 1..self.size[z] - 1 {
                        let id = start + k * sz;
                        sum += crossings[id];
                        votes[id] += u8::from(sum != 0) + u8::from(total - sum != 0);
                    }
                }
            }
        }
        for v in &mut votes {
            *v = u8::from(*v >= 4);
        }
        votes
    }

    fn corners(&self, id: usize) -> [usize; 8] {
        let [_, y, z] = self.stride;
        [
            id,
            id + 1,
            id + y,
            id + y + 1,
            id + z,
            id + z + 1,
            id + z + y,
            id + z + y + 1,
        ]
    }

    fn surface(&self, m: &Mesh, a: &Analysis, cell_budget: usize) -> Result<Mesh> {
        let signs = self.signs(m);
        let mut cells = Vec::new();
        let mut band = vec![0u8; self.count()];
        let [nx, ny, nz] = self.size;
        for z in 0..nz - 1 {
            for y in 0..ny - 1 {
                for x in 0..nx - 1 {
                    let id = (z * ny + y) * nx + x;
                    let corners = self.corners(id);
                    if corners.iter().any(|&v| signs[v] != signs[id]) {
                        cells.push(id);
                        ensure!(
                            cells.len() <= cell_budget,
                            "Banda de distancia demasiado amplia. Reduce el presupuesto o el detalle."
                        );
                        for v in corners {
                            band[v] = 1;
                        }
                    }
                }
            }
        }
        ensure!(
            !cells.is_empty(),
            "El voto de interior no delimitó un volumen. Prueba otro método para una lámina abierta."
        );
        let distances: Vec<_> = band
            .into_par_iter()
            .enumerate()
            .map(|(i, mark)| {
                if mark == 0 {
                    return 0.;
                }
                let d = a.bvh.nearest(m, self.position(i)).d2.sqrt() / self.step;
                d.clamp(0.07, 1.3) * if signs[i] == 0 { 1. } else { -1. }
            })
            .collect();

        let mut extractor = Extractor {
            grid: self,
            field: &distances,
            shared: HashMap::with_capacity(cells.len() * 3),
            mesh: m.template(),
        };
        // La misma diagonal espacial y la misma partición en cada cubo
        // inducen exactamente la misma diagonal en cada cara compartida.
        for cell in cells {
            let c = self.corners(cell);
            for [i, j] in [[1, 3], [3, 2], [2, 6], [6, 4], [4, 5], [5, 1]] {
                extractor.tetrahedron([c[0], c[i], c[j], c[7]]);
            }
        }
        extractor.mesh.finish()
    }
}

struct Extractor<'a> {
    grid: &'a Grid,
    field: &'a [f64],
    shared: HashMap<(u32, u32), u32>,
    mesh: Mesh,
}

impl Extractor<'_> {
    fn cut(&mut self, a: usize, b: usize) -> u32 {
        let key = (a.min(b) as u32, a.max(b) as u32);
        *self.shared.entry(key).or_insert_with(|| {
            let t = self.field[a] / (self.field[a] - self.field[b]);
            self.mesh
                .vertex(self.grid.position(a).lerp(self.grid.position(b), t))
        })
    }

    fn add(&mut self, mut tri: Tri, out: DVec3) {
        if cross(tri.map(|v| self.mesh.p[v as usize])).dot(out) < 0. {
            tri.swap(1, 2);
        }
        self.mesh.face(tri, Surface::default());
    }

    fn tetrahedron(&mut self, ids: [usize; 4]) {
        let mut order = [0; 4];
        let mut k = 0;
        let mut j = 4;
        for v in ids {
            if self.field[v] < 0. {
                order[k] = v;
                k += 1;
            } else {
                j -= 1;
                order[j] = v;
            }
        }
        if k == 0 || k == 4 {
            return;
        }
        let outside = self.grid.position(order[3]) - self.grid.position(order[0]);
        if k == 3 {
            order.reverse();
        }
        let [a, b, c, d] = order;
        if k != 2 {
            let tri = [b, c, d].map(|x| self.cut(a, x));
            self.add(tri, outside);
        } else {
            let [p, q, r, s] = [(a, c), (a, d), (b, d), (b, c)].map(|(x, y)| self.cut(x, y));
            let dist =
                |u: u32, v: u32| self.mesh.p[u as usize].distance_squared(self.mesh.p[v as usize]);
            if dist(p, r) <= dist(q, s) {
                self.add([p, q, r], outside);
                self.add([p, r, s], outside);
            } else {
                self.add([p, q, s], outside);
                self.add([q, r, s], outside);
            }
        }
    }
}

pub(super) fn build(m: &Mesh, a: &Analysis, p: Params, log: &mut Steps) -> Result<Mesh> {
    let web = cfg!(target_arch = "wasm32");
    let cap = if web { 112. } else { 164. };
    let size = (p.budget.min(m.f.len()) as f64).sqrt();
    let resolution = (44. + size * (0.89 + 0.60 * p.detail))
        .round()
        .clamp(48., cap) as usize;
    let grid = Grid::new(m, resolution);
    let surface = grid.surface(m, a, if web { 45_000 } else { 145_000 })?;
    let seed = surface.f.len();
    let interior = Analysis::new(&surface);
    ensure!(
        interior.topology.clean() && interior.topology.boundary_edges == 0,
        "La superficie extraída de la rejilla no superó el control de cierre y contactos"
    );
    let budget = p.budget.min(m.f.len());
    let low = guard::reduce(
        &surface,
        &interior,
        Params { budget, ..p },
        log,
        false,
        None,
    )?;
    let base = if seed > budget {
        "SDF + QEM controlado"
    } else {
        "SDF"
    };
    let result = relax::polish(m, a, p, log, low, base)?;
    let [x, y, z] = grid.size;
    log.notes.push(format!("Campo de distancia {x} × {y} × {z} por votación de cruces. Se extrajeron {seed} caras por tetraedros. La nueva envolvente puede unir piezas y cerrar huecos."));
    log.seed_triangles = seed;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{SEED, Sample, generate};

    #[test]
    fn tetrahedra_share_vertices_and_keep_a_through_hole() -> Result<()> {
        for case in [Sample::Box, Sample::Washer] {
            let mut m = generate(case, 12, SEED)?;
            let a = Analysis::new(&m);
            let grid = Grid::new(&m, 25);
            let surface = grid.surface(&m, &a, 24000)?;
            let topo = Analysis::new(&surface).topology;
            assert!(topo.clean() && topo.boundary_edges == 0, "{topo:?}");
            assert_eq!(a.topology.genus, topo.genus);
            let signs = grid.signs(&m);
            for f in &mut m.f {
                f.swap(0, 1);
            }
            assert_eq!(signs, grid.signs(&m));
        }
        Ok(())
    }
}

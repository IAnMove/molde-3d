//! Remallado volumétrico opcional. Se descarta la conectividad de entrada
//! deliberadamente. Sigue vigente la comprobación topológica del informe.
use super::{Params, Steps, guard, qem, relax};
use crate::{
    analysis::Analysis,
    mesh::{Mesh, Surface},
};
use anyhow::{Result, ensure};
use glam::Vec3;
use meshopt::RemeshOptions;

struct Grid {
    positions: Vec<[f32; 3]>,
    indices: Vec<u32>,
    resolution: u32,
}

impl Grid {
    fn new(m: &Mesh, p: Params) -> Self {
        let bbox = m.bounds();
        let positions =
            m.p.iter()
                .map(|&x| ((x - bbox.center()) / bbox.diag()).as_vec3().to_array())
                .collect();
        let indices = m.f.iter().flatten().copied().collect();
        // La resolución es lineal. La superficie de salida crece
        // aproximadamente con el cuadrado de este parámetro.
        let max_side = if cfg!(target_arch = "wasm32") {
            96.
        } else {
            144.
        };
        let resolution = ((p.budget.min(m.f.len()) as f64).sqrt() * (1.12 + 0.76 * p.detail))
            .round()
            .clamp(20., max_side) as u32;
        Self {
            positions,
            indices,
            resolution,
        }
    }
    fn build(&self, m: &Mesh, solve: bool) -> Result<Mesh> {
        let options = if solve {
            RemeshOptions::Solve
        } else {
            RemeshOptions::None
        };
        let points =
            meshopt::remesh_decoder(&self.indices, &self.positions, self.resolution, options);
        ensure!(
            !points.is_empty() && points.len().is_multiple_of(3),
            "La rejilla no produjo ninguna superficie válida"
        );
        let bbox = m.bounds();
        let mut out = m.template();
        out.p.reserve(points.len());
        out.f.reserve(points.len() / 3);
        out.surface.reserve(points.len() / 3);
        for xyz in points.chunks_exact(3) {
            let face = [0, 1, 2].map(|i| {
                out.vertex(bbox.center() + Vec3::from_array(xyz[i]).as_dvec3() * bbox.diag())
            });
            out.face(face, Surface::default());
        }
        // El remallador devuelve tres posiciones por cara. Se sueldan
        // únicamente las coincidentes antes de reconstruir adyacencias.
        out.finish()
    }
}

pub(super) fn build(m: &Mesh, a: &Analysis, p: Params, log: &mut Steps) -> Result<Mesh> {
    let grid = Grid::new(m, p);
    let mut surface = grid.build(m, true)?;
    let mut analysis = Analysis::new(&surface);
    let bad = |a: &Analysis| !a.topology.clean() || a.topology.boundary_edges > 0;
    let mut solved = true;
    if bad(&analysis) {
        // La solución más próxima a la entrada puede plegarse. La rejilla
        // sin ajuste ofrece una segunda semilla con otra geometría.
        let basic = grid.build(m, false)?;
        let other = Analysis::new(&basic);
        if !bad(&other) {
            surface = basic;
            analysis = other;
            solved = false;
        }
    }
    let initial = surface.f.len();
    let budget = p.budget.min(m.f.len());
    let params = Params { budget, ..p };
    let (low, route) = if initial <= budget {
        (surface, "")
    } else if !bad(&analysis) {
        (
            guard::reduce(&surface, &analysis, params, log, false, None)?,
            " + QEM controlado",
        )
    } else {
        (qem::relocate_geometry(&surface, budget)?, " + QEM libre")
    };
    let resolution = grid.resolution;
    let label = if solved {
        "ajuste local"
    } else {
        "sin ajuste local"
    };
    let base = format!("Vóxeles {resolution}³{route}");
    log.notes.push(format!("meshoptimizer generó {initial} caras por voxelización con {label}. Pueden desaparecer huecos, juntarse piezas o perderse paredes finas."));
    let out = relax::polish(m, a, p, log, low, &base)?;
    log.seed_triangles = initial;
    Ok(out)
}

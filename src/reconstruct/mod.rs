//! Cada estrategia recibe el original inmutable. Ninguna usa el resultado de otra comparación.
mod analytic;
mod atlas;
pub mod bake;
mod cells;
mod charts;
mod exchange;
mod guard;
mod orient;
pub(crate) use guard::History;
mod qem;
mod refine;
mod relax;
mod sdf;
mod transfer;
mod voxel;

use crate::{analysis::Analysis, mesh::Mesh};
use anyhow::{Result, ensure};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    Mold,
    Charts,
    Planar,
    Cells,
    Voxel,
    Sdf,
    Hybrid,
    Fit,
    Guard,
    Polish,
    Exchange,
    Peak,
    Prune,
    Contour,
    Orient,
    Align,
    Update,
    Qem,
}
impl Method {
    pub const ALL: [Self; 18] = [
        Self::Mold,
        Self::Charts,
        Self::Planar,
        Self::Cells,
        Self::Voxel,
        Self::Sdf,
        Self::Hybrid,
        Self::Fit,
        Self::Guard,
        Self::Polish,
        Self::Exchange,
        Self::Peak,
        Self::Prune,
        Self::Contour,
        Self::Orient,
        Self::Align,
        Self::Update,
        Self::Qem,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Mold => "Molde adaptativo",
            Self::Charts => "Parches adaptativos",
            Self::Planar => "Solo planos",
            Self::Cells => "Celdas geodésicas",
            Self::Voxel => "Vóxeles + ajuste",
            Self::Sdf => "SDF + QEM controlado",
            Self::Hybrid => "Híbrido QEM",
            Self::Fit => "QEM + ajuste",
            Self::Guard => "QEM con controles",
            Self::Polish => "QEM controlado + ajuste",
            Self::Exchange => "QEM + redistribución",
            Self::Peak => "QEM + control de picos",
            Self::Prune => "QEM + poda acotada",
            Self::Contour => "QEM + poda por silueta",
            Self::Orient => "QEM + ajuste de normales",
            Self::Align => "QEM + silueta y normales",
            Self::Update => "QEM libre",
            Self::Qem => "QEM convencional",
        }
    }
    pub fn id(self) -> String {
        format!("{self:?}").to_lowercase()
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Mold => {
                "Ajusta primitivas y perfiles. En formas libres reconstruye parches por error."
            }
            Self::Charts => {
                "Triangula los contornos compartidos e inserta muestras en los peores residuos."
            }
            Self::Planar => "Sustituye regiones coplanares. Conserva el resto de la malla.",
            Self::Cells => {
                "Muestrea por distancia sobre la malla, genera el dual y proyecta los centroides."
            }
            Self::Voxel => {
                "Reconstruye el volumen con meshoptimizer, reduce con QEM si hace falta y ajusta al original. Puede unir piezas y cerrar huecos."
            }
            Self::Sdf => {
                "Delimita el interior por votación, extrae una envolvente por tetraedros y ajusta al original. Para sólidos dañados. Puede perder paredes finas o huecos."
            }
            Self::Hybrid => {
                "Decima con meshoptimizer y reinvierte parte del presupuesto en aristas proyectadas."
            }
            Self::Fit => {
                "Ajusta una base QEM libre midiendo distancias en ambos sentidos. Para recuperar las texturas prueba la exportación con atlas."
            }
            Self::Qem => {
                "Referencia convencional de meshoptimizer con el mismo techo de triángulos."
            }
            Self::Polish => {
                "Colapsos con control topológico y ajuste posterior al original. No cambia la conectividad durante el ajuste."
            }
            Self::Exchange => {
                "Reserva caras para los mayores errores, cambia diagonales y reajusta la superficie. Para sólidos cerrados y limpios."
            }
            Self::Peak => {
                "Tras redistribuir, intenta bajar los picos de distancia moviendo pequeños grupos de vértices sin añadir caras. Para sólidos cerrados y limpios."
            }
            Self::Prune => {
                "Tras el control de picos, quita aristas si el parche sigue cubriendo el original dentro del margen en ambos sentidos. Revisa silueta y normales."
            }
            Self::Contour => {
                "Poda con cota de distancia. Permite más cambios locales y controla los contornos en 16 vistas distintas de las de evaluación. Para sólidos cerrados y limpios."
            }
            Self::Guard => {
                "Decimación QEM que comprueba conectividad, orientación y colisiones en cada paso. Conserva los bordes abiertos."
            }
            Self::Orient => {
                "Ajusta las posiciones tras QEM controlado para reducir el error de orientación de las caras. Comprueba la distancia continua. Para sólidos cerrados con un material."
            }
            Self::Align => {
                "Añade un ajuste geométrico de normales después de la poda por silueta. Verifica los movimientos con 16 vistas y el margen de distancia en los dos sentidos."
            }
            Self::Update => {
                "QEM convencional con reubicación de vértices sin restricciones UV. Revisa las texturas."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Params {
    pub budget: usize,
    /// Porcentaje de la diagonal original, p. ej. 0.3 = 0.3 %.
    pub tolerance_pct: f64,
    pub edges: f64,
    pub detail: f64,
}
impl Default for Params {
    fn default() -> Self {
        Self {
            budget: 1200,
            tolerance_pct: 0.3,
            edges: 0.7,
            detail: 0.55,
        }
    }
}
impl Params {
    pub fn validate(self) -> Result<()> {
        ensure!(
            (1..=100_000_000).contains(&self.budget),
            "Presupuesto fuera de rango"
        );
        ensure!(
            self.tolerance_pct.is_finite() && (0.0..=100.).contains(&self.tolerance_pct),
            "Tolerancia fuera de rango"
        );
        ensure!(
            (0.0..=1.).contains(&self.edges) && (0.0..=1.).contains(&self.detail),
            "Bordes y detalle deben estar entre 0 y 1"
        );
        Ok(())
    }
    pub fn limit(self, m: &Mesh) -> f64 {
        self.tolerance_pct * 0.01 * m.bounds().diag()
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Steps {
    pub route: String,
    pub regions: usize,
    pub replaced: usize,
    pub retained: usize,
    pub seed_triangles: usize,
    pub inserted: usize,
    pub projected: usize,
    pub notes: Vec<String>,
}
pub struct Product {
    pub mesh: Mesh,
    pub steps: Steps,
}

pub fn build(m: &Mesh, a: &Analysis, method: Method, p: Params) -> Result<Product> {
    build_with_history(m, a, method, p, None)
}

pub(crate) fn build_with_history(
    m: &Mesh,
    a: &Analysis,
    method: Method,
    p: Params,
    history: Option<&History>,
) -> Result<Product> {
    p.validate()?;
    let mut steps = Steps::default();
    let mut mesh = match method {
        Method::Mold => {
            if let Some(model) = analytic::fit(m, a, p, &mut steps)? {
                model
            } else {
                charts::remesh(m, a, p, false, &mut steps)?
            }
        }
        Method::Charts => charts::remesh(m, a, p, false, &mut steps)?,
        Method::Planar => charts::remesh(m, a, p, true, &mut steps)?,
        Method::Cells => cells::remesh(m, a, p, &mut steps)?,
        Method::Voxel => voxel::build(m, a, p, &mut steps)?,
        Method::Sdf => sdf::build(m, a, p, &mut steps)?,
        Method::Hybrid => refine::hybrid(m, a, p, &mut steps)?,
        Method::Fit => relax::optimize(m, a, p, &mut steps)?,
        Method::Guard => guard::reduce(m, a, p, &mut steps, true, history)?,
        Method::Exchange | Method::Peak | Method::Prune | Method::Contour | Method::Align => {
            let seed =
                exchange::optimize(m, a, p, &mut steps, history, method != Method::Exchange)?;
            if matches!(method, Method::Prune | Method::Contour | Method::Align) {
                guard::tighten(m, a, p, &mut steps, seed, method != Method::Prune)?
            } else {
                seed
            }
        }
        Method::Polish | Method::Orient => {
            let seed = guard::reduce(m, a, p, &mut steps, false, history)?;
            if seed.f.len() == m.f.len() {
                seed
            } else {
                relax::polish(m, a, p, &mut steps, seed, "QEM controlado")?
            }
        }
        Method::Update => {
            steps.route = "meshoptimizer · QEM con reubicación".into();
            let out = qem::relocate(m, a, p.budget)?;
            steps.seed_triangles = out.f.len();
            out
        }
        Method::Qem => {
            steps.route = "meshoptimizer · QEM".into();
            let out = qem::reduce(m, a, p.budget, None)?;
            steps.seed_triangles = out.f.len();
            out
        }
    };
    if matches!(method, Method::Orient | Method::Align) && mesh.f.len() < m.f.len() {
        mesh = orient::fit(m, a, mesh, p, &mut steps);
    }
    if mesh.f.len() > p.budget {
        steps.notes.push(format!(
            "Presupuesto superado por {} triángulos",
            mesh.f.len() - p.budget
        ));
    }
    if mesh.removed > 0 {
        steps
            .notes
            .push(format!("Se descartaron {} caras degeneradas", mesh.removed));
    }
    if mesh.f.len() >= m.f.len() && p.budget < m.f.len() {
        steps
            .notes
            .push("Sin reducción segura para estos parámetros".into());
    }
    if matches!(
        method,
        Method::Guard
            | Method::Polish
            | Method::Exchange
            | Method::Peak
            | Method::Prune
            | Method::Contour
            | Method::Orient
            | Method::Align
            | Method::Voxel
            | Method::Sdf
            | Method::Fit
            | Method::Update
    ) && mesh.textured()
        && mesh.surface.iter().all(|s| s.normals.is_none())
    {
        steps.notes.push("El sombreado plano duplica vértices en el GLB. Un atlas con normales permite compartir más vértices.".into());
    }
    steps.notes.append(&mut mesh.warnings);
    Ok(Product { mesh, steps })
}

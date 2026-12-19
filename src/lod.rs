//! Perfiles editables, compartidos por escritorio, CLI y WebAssembly.
//! Un perfil elige un techo y una tolerancia. No certifica rendimiento en un dispositivo.
use crate::{
    experiment::Source,
    reconstruct::{Method, Params},
};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Near,
    Balanced,
    Mobile,
    Distant,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Preset {
    pub id: Level,
    pub label: &'static str,
    pub params: Params,
    pub atlas: Option<u32>,
}

pub fn suggested_method(src: &Source) -> Method {
    let topo = &src.info.topology;
    let fits = &src.analysis.fits;
    if src.info.sample.is_some()
        || !src.mesh.textured() && src.info.features.planar_area_pct > 60.
        || topo.genus == Some(0) && fits.solids.iter().all(Option::is_some)
        || topo.genus == Some(1)
            && !fits.cylinders.is_empty()
            && src.info.features.planar_area_pct > 15.
    {
        Method::Mold
    } else if topo.clean() && topo.boundary_edges == 0 {
        Method::Polish
    } else {
        Method::Fit
    }
}

impl Level {
    pub const ALL: [Self; 4] = [Self::Near, Self::Balanced, Self::Mobile, Self::Distant];
    pub fn preset(self, src: &Source) -> Preset {
        let (label, cap, divisor, tolerance_pct, atlas) = match self {
            Self::Near => ("Cerca", 24_000, 2, 0.2, 2048),
            Self::Balanced => ("Equilibrado", 12_000, 3, 0.3, 2048),
            Self::Mobile => ("Móvil", 6_000, 6, 0.6, 1024),
            Self::Distant => ("Lejos", 3_000, 12, 1.0, 512),
        };
        let n = src.mesh.f.len();
        let budget = (n / divisor).clamp(12, cap).min(n);
        Preset {
            id: self,
            label,
            params: Params {
                budget,
                tolerance_pct,
                ..Params::default()
            },
            atlas: src.mesh.textured().then_some(atlas),
        }
    }
}

pub struct Export {
    pub method: Method,
    pub keep_uv: bool,
    pub edges: f64,
    pub detail: f64,
    pub protocol: crate::metrics::Protocol,
}

impl Export {
    /// La ruta de salida se elige fuera de este módulo. Cada GLB se mide por
    /// separado. El JSON y CSV se escriben también tras cada nivel completo.
    pub fn write(
        &self,
        src: &Source,
        levels: &[Level],
        folder: &std::path::Path,
    ) -> anyhow::Result<Vec<crate::experiment::Report>> {
        use crate::experiment::{Batch, write_reports};
        self.protocol.validate()?;
        anyhow::ensure!(!levels.is_empty(), "Elige al menos un nivel de detalle");
        let preset = |level: Level| {
            let mut cfg = level.preset(src);
            cfg.params.edges = self.edges;
            cfg.params.detail = self.detail;
            if self.keep_uv {
                cfg.atlas = None;
            }
            cfg
        };
        let batch = if levels.len() > 1 {
            let min = levels
                .iter()
                .map(|&l| preset(l).params)
                .min_by_key(|x| x.budget)
                .unwrap();
            Batch::prepare(src, self.method, min)?
        } else {
            Batch::default()
        };
        let mut rows = vec![];
        let stem = std::path::Path::new(&src.info.name)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        for &level in levels {
            let cfg = preset(level);
            let trial = batch.run(src, self.method, cfg.params, self.protocol, cfg.atlas)?;
            let number = Level::ALL.iter().position(|&x| x == level).unwrap();
            let path = folder.join(format!("{stem}_LOD{number}.glb"));
            if let Some(input) = &src.path {
                crate::io::protect(input, &path)?;
            }
            trial.save(&path)?;
            rows.push(trial.report);
            write_reports(folder, &rows)?;
        }
        Ok(rows)
    }
}

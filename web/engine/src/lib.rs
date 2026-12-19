use wasm_bindgen::prelude::*;
#[cfg(target_arch = "wasm32")]
mod allocator;
use glam::Vec2;
use molde::{
    experiment::{self, Source, Trial},
    io,
    metrics::{self, Protocol, Verdict},
    reconstruct::{Method, Params},
    render::{self, Camera, Display, Mode, View},
    samples::{SEED, Sample},
};
use serde::Deserialize;
mod scene;

#[wasm_bindgen]
pub fn methods() -> String {
    let options = molde::reconstruct::Method::ALL.map(|m| (m.id(), m.label(), m.description()));
    serde_json::to_string(&options).unwrap()
}

#[derive(Deserialize)]
struct Settings {
    method: String,
    budget: usize,
    error: f64,
    edges: f64,
    detail: f64,
    samples: usize,
    resolution: usize,
    cells: usize,
    atlas: Option<u32>,
    search: Option<molde::search::Goal>,
}

fn message(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

#[wasm_bindgen]
pub struct Workbench {
    source: Source,
    trials: Vec<Trial>,
    batch: experiment::Batch,
}

#[wasm_bindgen]
impl Workbench {
    pub fn from_glb(name: String, bytes: &[u8]) -> Result<Self, String> {
        let source = Source::from_glb(name, bytes).map_err(message)?;
        Ok(Self {
            source,
            trials: vec![],
            batch: experiment::Batch::default(),
        })
    }

    pub fn example(id: &str) -> Result<Self, String> {
        let sample = Sample::ALL
            .into_iter()
            .find(|x| x.id() == id)
            .ok_or("Ejemplo desconocido")?;
        let source = Source::example(sample, 32, SEED).map_err(message)?;
        Ok(Self {
            source,
            trials: vec![],
            batch: experiment::Batch::default(),
        })
    }

    pub fn info(&self) -> String {
        let t = &self.source.info.topology;
        let presets = molde::lod::Level::ALL.map(|l| l.preset(&self.source));
        serde_json::json!({"source":self.source.info,"textured":self.source.mesh.textured(),
            "presets":presets,"suggested":molde::lod::suggested_method(&self.source),
            "clean":t.clean(),"closed":t.clean() && t.boundary_edges==0})
        .to_string()
    }
    pub fn clear(&mut self) {
        self.batch = experiment::Batch::default();
        self.trials.clear();
    }
    pub fn prepare_levels(&mut self, json: &str) -> Result<(), String> {
        let s: Settings = serde_json::from_str(json).map_err(message)?;
        let method = Method::ALL
            .into_iter()
            .find(|m| m.id() == s.method)
            .ok_or("Método desconocido")?;
        let mut p = molde::lod::Level::Distant.preset(&self.source).params;
        p.edges = s.edges;
        p.detail = s.detail;
        self.batch = experiment::Batch::prepare(&self.source, method, p).map_err(message)?;
        Ok(())
    }
    pub fn end_levels(&mut self) {
        self.batch = experiment::Batch::default();
    }
    pub fn count(&self) -> usize {
        self.trials.len()
    }
    pub fn discard_last(&mut self) {
        self.trials.pop();
    }

    pub fn process(&mut self, json: &str) -> Result<String, String> {
        let cfg: Settings = serde_json::from_str(json).map_err(message)?;
        let method = Method::ALL
            .into_iter()
            .find(|m| m.id() == cfg.method)
            .ok_or("Método desconocido")?;
        if self.trials.len() >= 3 {
            return Err("Reinicia la comparación antes de añadir más resultados".into());
        }
        let p = Params {
            budget: cfg.budget,
            tolerance_pct: cfg.error,
            edges: cfg.edges,
            detail: cfg.detail,
        };
        let protocol = Protocol {
            samples: cfg.samples,
            resolution: cfg.resolution,
            bound_cells: cfg.cells,
            ..Default::default()
        };
        let mut trial = if let Some(goal) = cfg.search {
            molde::search::optimize(&self.source, method, p, protocol, cfg.atlas, goal)
        } else {
            self.batch.run(&self.source, method, p, protocol, cfg.atlas)
        }
        .map_err(message)?;
        trial.report.matched_to = self.trials.first().and_then(|t| t.report.method);
        let report = serde_json::to_string(&trial.report).map_err(message)?;
        self.trials.push(trial);
        Ok(report)
    }

    /// La escena de la izquierda y las descargas se emiten siempre con datos
    /// normalizados e incrustados. El visor JS nunca resuelve URI del usuario.
    pub fn glb(&mut self, slot: usize) -> Result<Vec<u8>, String> {
        if slot == 0 {
            #[cfg(target_arch = "wasm32")]
            if let Some(b) = self.source.normalized.take() {
                return Ok(b);
            }
            io::glb(&self.source.mesh).map_err(message)
        } else {
            let t = self.trials.get_mut(slot - 1).ok_or("Sin resultado")?;
            if let Some(b) = t.normalized.take() {
                return Ok(b);
            }
            io::encode_glb(&t.mesh, true).map(|p| p.0).map_err(message)
        }
    }

    /// La validación recibe los bytes que el visor conserva para la descarga.
    /// Vuelve a leer el orden de índices y atributos realmente exportado, con
    /// otra semilla. No altera el experimento, el horneado ni sus mapas de calor.
    pub fn verify_glb(&self, slot: usize, bytes: &[u8]) -> Result<String, String> {
        let trial = slot
            .checked_sub(1)
            .and_then(|i| self.trials.get(i))
            .ok_or("Selecciona un resultado")?;
        let r = &trial.report;
        if bytes.len() != r.result_glb_bytes {
            return Err("La descarga no tiene el tamaño previsto".into());
        }
        let mesh = io::from_glb(bytes).map_err(message)?;
        if mesh.f.len() != r.result.triangles {
            return Err("El número de caras cambió al abrir el GLB".into());
        }
        let protocol = Protocol {
            samples: 185_317,
            seed: 3_265_271,
            resolution: 1024,
            bound_cells: 6_000_000,
        };
        let evaluation = metrics::evaluate(
            &self.source.mesh,
            &self.source.analysis,
            &mesh,
            r.parameters.limit(&self.source.mesh),
            protocol,
        )
        .map_err(message)?;
        let s = &evaluation.scores;
        let geometry_ok = r.within_budget
            && self.source.info.topology.clean()
            && evaluation.topology.clean()
            && s.topology_compatible
            && s.observed_within_tolerance
            && s.envelope.verdict == Verdict::Within;
        Ok(serde_json::json!({
            "protocol":protocol, "result":evaluation.topology, "scores":s,
            "geometry_ok":geometry_ok, "bytes":bytes.len(), "warnings":mesh.warnings
        })
        .to_string())
    }

    /// Cada registro contiene posición, distancia relativa, corrección en el
    /// baricentro y región. La corrección hace visible el interior de las caras.
    pub fn overlay(&self, slot: usize, right: bool) -> Result<Vec<f32>, String> {
        let trial = slot.checked_sub(1).and_then(|i| self.trials.get(i));
        let (m, planes, heat) = if right {
            let t = trial.ok_or("Sin resultado")?;
            (
                &t.mesh,
                &t.evaluation.planes,
                Some(&t.evaluation.result_heat),
            )
        } else {
            (
                &self.source.mesh,
                &self.source.analysis.planes,
                trial.map(|t| &t.evaluation.source_heat),
            )
        };
        let limit = trial
            .map_or(1., |t| t.report.parameters.limit(&self.source.mesh))
            .max(1e-16) as f32;
        let mut out = Vec::with_capacity(m.f.len() * 18);
        for (i, &tri) in m.f.iter().enumerate() {
            let d = tri.map(|v| heat.map_or(0., |h| h.vertices[v as usize]) / limit);
            let residual = heat.map_or(0., |h| h.centers[i]) / limit - d.iter().sum::<f32>() / 3.;
            let label = if planes[i] == usize::MAX {
                -1.
            } else {
                (planes[i] % 8) as f32
            };
            for k in 0..3 {
                out.extend(m.p[tri[k] as usize].as_vec3().to_array());
                out.extend([d[k], residual, label]);
            }
        }
        Ok(out)
    }

    /// Visor de reserva cuando no hay contexto WebGL 2 disponible.
    pub fn frame(&self, slot: usize, right: bool, options: &str) -> Result<Vec<u8>, String> {
        #[derive(Deserialize)]
        struct Frame {
            width: usize,
            height: usize,
            yaw: f32,
            pitch: f32,
            zoom: f32,
            pan: [f32; 2],
            focus: Option<[f64; 3]>,
            mode: usize,
            grid: bool,
            quick: bool,
        }
        let cfg: Frame = serde_json::from_str(options).map_err(message)?;
        if !(8..=2048).contains(&cfg.width) || !(8..=2048).contains(&cfg.height) {
            return Err("Tamaño de vista no válido".into());
        }
        let t = slot.checked_sub(1).and_then(|i| self.trials.get(i));
        let (m, planes, heat) = if right {
            let t = t.ok_or("Sin resultado")?;
            (
                &t.mesh,
                &t.evaluation.planes,
                Some(&t.evaluation.result_heat),
            )
        } else {
            (
                &self.source.mesh,
                &self.source.analysis.planes,
                t.map(|t| &t.evaluation.source_heat),
            )
        };
        let camera = Camera {
            yaw: cfg.yaw,
            pitch: cfg.pitch,
            zoom: cfg.zoom,
            pan: Vec2::from_array(cfg.pan),
            focus: cfg.focus.map(glam::DVec3::from_array),
        };
        let view = View::fit(&self.source.mesh, camera, cfg.width, cfg.height);
        let display = Display {
            mode: *Mode::ALL.get(cfg.mode).ok_or("Modo no disponible")?,
            heat,
            limit: t.map_or(1., |t| t.report.parameters.limit(&self.source.mesh)),
            planes: Some(planes),
            grid: cfg.grid,
            result: right,
            quality: !cfg.quick,
        };
        Ok(render::render(m, view, &display).into_raw())
    }
}

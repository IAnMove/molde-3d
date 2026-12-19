//! Ejecución reproducible en la CLI y en la ventana. Tiempos separados para no
//! atribuir al algoritmo el coste de medir la calidad ni de codificar la salida.
use crate::{
    analysis::{Analysis, Features, Topology},
    io,
    mesh::Mesh,
    metrics::{self, Evaluation, Protocol, Scores},
    reconstruct::{self, Method, Params, Steps},
    samples::{Sample, generate},
};
use anyhow::{Context, Result};
use serde::Serialize;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{fmt::Write as _, fs, path::Path};
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.
}

fn csv_text(raw: &str) -> String {
    let prefix = if raw.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", raw.replace('"', "\"\""))
}

#[derive(Clone, Debug, Serialize)]
pub struct SourceInfo {
    pub draw: io::DrawStats,
    pub name: String,
    pub sample: Option<Sample>,
    pub density: Option<usize>,
    pub seed: Option<u64>,
    pub input_file_bytes: Option<u64>,
    pub glb_bytes: u64,
    pub render_vertices: usize,
    pub diagonal: f64,
    pub load_ms: f64,
    pub analysis_ms: f64,
    pub topology: Topology,
    pub features: Features,
    pub warnings: Vec<String>,
    pub fingerprint: String,
}
pub struct Source {
    // El navegador transfiere este buffer al visor una sola vez. Evita volver
    // a generar índices, tangentes y una copia de todas las imágenes.
    #[cfg(target_arch = "wasm32")]
    pub normalized: Option<Vec<u8>>,
    pub path: Option<std::path::PathBuf>,
    pub mesh: Mesh,
    pub analysis: Analysis,
    pub info: SourceInfo,
}
impl Source {
    pub fn from_glb(name: String, bytes: &[u8]) -> Result<Self> {
        let start = Instant::now();
        let m = io::from_glb(bytes)?;
        let mut data = Self::prepare(name, m, ms(start))?;
        data.info.input_file_bytes = Some(bytes.len() as u64);
        Ok(data)
    }
    pub fn file(path: &Path) -> Result<Self> {
        let start = Instant::now();
        let m = io::load(path)?;
        let name = path
            .file_name()
            .context("Elige un archivo")?
            .to_string_lossy()
            .to_string();
        let mut data = Self::prepare(name, m, ms(start))?;
        data.path = Some(path.canonicalize()?);
        data.info.input_file_bytes = Some(fs::metadata(path)?.len());
        Ok(data)
    }
    pub fn example(sample: Sample, density: usize, seed: u64) -> Result<Self> {
        let start = Instant::now();
        let m = generate(sample, density, seed)?;
        let mut data = Self::prepare(sample.label().into(), m, ms(start))?;
        data.info.sample = Some(sample);
        data.info.density = Some(density);
        data.info.seed = Some(seed);
        Ok(data)
    }
    pub fn prepare(name: String, mesh: Mesh, load_ms: f64) -> Result<Self> {
        let start = Instant::now();
        let analysis = Analysis::new(&mesh);
        let analysis_ms = ms(start);
        let (glb, draw) = io::encode_glb(&mesh, false)?;
        // Identificador reproducible de la entrada normalizada, no criptográfico.
        let fingerprint = format!(
            "{:016x}",
            glb.iter()
                .fold(0xcbf29ce484222325u64, |h, &v| (h ^ u64::from(v))
                    .wrapping_mul(0x100000001b3))
        );
        let info = SourceInfo {
            name,
            sample: None,
            density: None,
            seed: None,
            input_file_bytes: None,
            glb_bytes: glb.len() as u64,
            render_vertices: draw.render_vertices,
            draw,
            diagonal: mesh.bounds().diag(),
            load_ms,
            analysis_ms,
            topology: analysis.topology.clone(),
            features: analysis.features.clone(),
            warnings: mesh.warnings.clone(),
            fingerprint,
        };
        Ok(Self {
            #[cfg(target_arch = "wasm32")]
            normalized: Some(glb),
            path: None,
            mesh,
            analysis,
            info,
        })
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub draw: io::DrawStats,
    /// Coste compartido de la secuencia de colapsos, una sola vez por lote.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<crate::search::Trace>,
    pub atlas_size: Option<u32>,
    pub bake_ms: f64,
    pub version: &'static str,
    pub platform: String,
    pub threads: usize,
    pub source: SourceInfo,
    pub method: Option<Method>,
    pub parameters: Params,
    pub protocol: Protocol,
    pub steps: Steps,
    pub result: Topology,
    pub result_glb_bytes: usize,
    pub render_vertices: usize,
    pub reconstruction_ms: f64,
    pub evaluation_ms: f64,
    pub glb_ms: f64,
    pub scores: Scores,
    pub within_budget: bool,
    pub observed_pass: bool,
    pub matched_to: Option<Method>,
}

pub struct Trial {
    pub normalized: Option<Vec<u8>>,
    pub mesh: Mesh,
    pub evaluation: Evaluation,
    pub report: Report,
}
impl Report {
    pub fn passes(&self) -> bool {
        self.observed_pass
            && (self.protocol.bound_cells == 0
                || self.scores.envelope.verdict == metrics::Verdict::Within)
            && self.search.as_ref().is_none_or(|t| t.accepted)
    }
}

impl Trial {
    /// Para GLB se escribe exactamente el buffer cuyo tamaño se midió.
    pub fn save(&self, path: &Path) -> Result<u64> {
        if let Some(data) = &self.normalized
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("glb"))
        {
            if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(dir)?;
            }
            fs::write(path, data)?;
            return Ok(data.len() as u64);
        }
        io::save(path, &self.mesh)
    }
}

pub fn run(src: &Source, method: Method, p: Params, protocol: Protocol) -> Result<Trial> {
    run_with_atlas(src, method, p, protocol, None)
}
pub fn run_with_atlas(
    src: &Source,
    method: Method,
    p: Params,
    protocol: Protocol,
    atlas: Option<u32>,
) -> Result<Trial> {
    Batch::default().run(src, method, p, protocol, atlas)
}

/// Cuando se piden varios techos sobre la misma entrada se reutilizan los
/// prefijos de una secuencia. Una ejecución convencional sigue midiendo el
/// trabajo completo de una reducción independiente.
#[derive(Default)]
pub struct Batch {
    id: String,
    history: Option<reconstruct::History>,
    pub shared_ms: Option<f64>,
}

impl Batch {
    pub fn prepare(src: &Source, method: Method, low: Params) -> Result<Self> {
        low.validate()?;
        let reserve = matches!(
            method,
            Method::Exchange | Method::Peak | Method::Prune | Method::Contour | Method::Align
        );
        if !matches!(
            method,
            Method::Guard
                | Method::Polish
                | Method::Exchange
                | Method::Peak
                | Method::Prune
                | Method::Contour
                | Method::Orient
                | Method::Align
        ) || reserve && (!src.info.topology.clean() || src.info.topology.boundary_edges > 0)
        {
            return Ok(Self::default());
        }
        let time = Instant::now();
        let budget = if reserve {
            (low.budget * 9 / 10).saturating_sub(2).max(1)
        } else {
            low.budget
        };
        let history = reconstruct::History::new(&src.mesh, &src.analysis, Params { budget, ..low });
        Ok(Self {
            id: src.info.fingerprint.clone(),
            history: Some(history),
            shared_ms: Some(ms(time)),
        })
    }

    pub fn run(
        &self,
        src: &Source,
        method: Method,
        p: Params,
        protocol: Protocol,
        atlas: Option<u32>,
    ) -> Result<Trial> {
        protocol.validate()?;
        let time = Instant::now();
        let history = self
            .history
            .as_ref()
            .filter(|_| self.id == src.info.fingerprint);
        let product =
            reconstruct::build_with_history(&src.mesh, &src.analysis, method, p, history)?;
        let reconstruction_ms = ms(time);
        let mut trial = finish(src, method, p, protocol, atlas, product, reconstruction_ms)?;
        trial.report.shared_ms = self.shared_ms;
        Ok(trial)
    }
}

pub(crate) fn finish(
    src: &Source,
    method: Method,
    p: Params,
    protocol: Protocol,
    atlas: Option<u32>,
    mut product: reconstruct::Product,
    reconstruction_ms: f64,
) -> Result<Trial> {
    let mut bake_ms = 0.;
    if let Some(size) = atlas {
        let time = Instant::now();
        product.mesh = reconstruct::bake::atlas(&src.mesh, &src.analysis, &product.mesh, size)?;
        product.steps.notes.append(&mut product.mesh.warnings);
        bake_ms = ms(time);
    }
    let mut trial = measure(
        src,
        product.mesh,
        Some(method),
        p,
        protocol,
        product.steps,
        reconstruction_ms,
    )?;
    trial.report.atlas_size = atlas;
    trial.report.bake_ms = bake_ms;
    Ok(trial)
}
pub fn measure(
    src: &Source,
    mut mesh: Mesh,
    method: Option<Method>,
    p: Params,
    protocol: Protocol,
    steps: Steps,
    reconstruction_ms: f64,
) -> Result<Trial> {
    p.validate()?;
    let time = Instant::now();
    // Los GLB escriben posiciones f32. Una cota sobre posiciones temporales
    // f64 puede fallar en el archivo si se trabaja lejos del origen. Conservar
    // los originales para OBJ y el horneado diferido. Las mallas externas se
    // miden en la precisión que realmente tienen al importarlas.
    let full_precision = if method.is_some() {
        let packed = mesh.p.iter().map(|p| p.as_vec3().as_dvec3()).collect();
        let positions = std::mem::replace(&mut mesh.p, packed);
        let count = mesh.f.len();
        let msg = "La precisión de posición del GLB fusionaría vértices o anularía caras. Centra el modelo cerca del origen y revisa sus dimensiones.";
        mesh = mesh.finish().context(msg)?;
        anyhow::ensure!(
            positions.len() == mesh.p.len() && mesh.f.len() == count,
            msg
        );
        Some(positions)
    } else {
        None
    };
    let evaluation = metrics::evaluate(
        &src.mesh,
        &src.analysis,
        &mesh,
        p.limit(&src.mesh),
        protocol,
    )?;
    if let Some(positions) = full_precision {
        mesh.p = positions;
    }
    let evaluation_ms = ms(time);
    let time = Instant::now();
    let (bytes, draw) = io::encode_glb(&mesh, true)?;
    let glb_ms = ms(time);
    let render_vertices = draw.render_vertices;
    let scores = evaluation.scores.clone();
    let within_budget = mesh.f.len() <= p.budget;
    let observed_pass = within_budget
        && scores.observed_within_tolerance
        && scores.topology_compatible
        && src.info.topology.clean()
        && evaluation.topology.clean();
    let report = Report {
        draw,
        shared_ms: None,
        search: None,
        atlas_size: None,
        bake_ms: 0.,
        version: env!("CARGO_PKG_VERSION"),
        platform: if cfg!(target_arch = "wasm32") {
            "web-wasm32".into()
        } else {
            format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
        },
        threads: rayon::current_num_threads(),
        source: src.info.clone(),
        method,
        parameters: p,
        protocol,
        steps,
        result: evaluation.topology.clone(),
        result_glb_bytes: bytes.len(),
        render_vertices,
        reconstruction_ms,
        evaluation_ms,
        glb_ms,
        scores,
        within_budget,
        observed_pass,
        matched_to: None,
    };
    Ok(Trial {
        normalized: Some(bytes),
        mesh,
        evaluation,
        report,
    })
}

pub fn write_reports(dir: &Path, reports: &[Report]) -> Result<()> {
    fs::create_dir_all(dir)?;
    fs::write(dir.join("report.json"), serde_json::to_vec_pretty(reports)?)?;
    let mut csv = String::from(
        "source,source_id,method,matched_to,budget,input_tris,triangles,vertices,render_vertices,input_glb_bytes,result_glb_bytes,rebuild_ms,evaluate_ms,hausdorff_pct,chamfer_pct,normal_deg,silhouette_loss_pct,volume_change_pct,boundary_loops,genus,nonmanifold_edges,nonmanifold_vertices,intersections,topology_compatible,within_budget,tolerance_pct,observed_pass,envelope,albedo_mae_pct,input_render_vertices,input_clean,result_clean,components,boundary_edges,shading_normal_deg,atlas_size,bake_ms,route,shared_ms,search_ms,search_pass,input_file_bytes\n",
    );
    for r in reports {
        let t = &r.result;
        let s = &r.scores;
        let value = |x: Option<usize>| x.map(|n| n.to_string()).unwrap_or_default();
        let fields = vec![
            csv_text(&r.source.name),
            r.source.fingerprint.clone(),
            r.method.map_or("external".into(), Method::id),
            r.matched_to.map_or(String::new(), Method::id),
            r.parameters.budget.to_string(),
            r.source.topology.triangles.to_string(),
            t.triangles.to_string(),
            t.vertices.to_string(),
            r.render_vertices.to_string(),
            r.source.glb_bytes.to_string(),
            r.result_glb_bytes.to_string(),
            format!("{:.3}", r.reconstruction_ms),
            format!("{:.3}", r.evaluation_ms),
            format!("{:.8}", s.hausdorff_pct),
            format!("{:.8}", s.chamfer_pct),
            format!("{:.6}", s.normal_deg),
            format!("{:.6}", s.silhouette_loss_pct),
            s.volume_change_pct
                .map(|v| format!("{v:.6}"))
                .unwrap_or_default(),
            t.boundary_loops.to_string(),
            value(t.genus),
            t.nonmanifold_edges.to_string(),
            t.nonmanifold_vertices.to_string(),
            t.intersections.to_string(),
            s.topology_compatible.to_string(),
            r.within_budget.to_string(),
            r.parameters.tolerance_pct.to_string(),
            r.observed_pass.to_string(),
            format!("{:?}", s.envelope.verdict),
            s.albedo_mae_pct
                .map(|v| format!("{v:.6}"))
                .unwrap_or_default(),
            r.source.render_vertices.to_string(),
            r.source.topology.clean().to_string(),
            r.result.clean().to_string(),
            t.components.to_string(),
            t.boundary_edges.to_string(),
            format!("{:.6}", s.shading_normal_deg),
            r.atlas_size.map_or(String::new(), |size| size.to_string()),
            format!("{:.3}", r.bake_ms),
            csv_text(&r.steps.route),
            r.shared_ms.map_or(String::new(), |v| format!("{v:.3}")),
            r.search
                .as_ref()
                .map_or_else(String::new, |s| format!("{:.3}", s.elapsed_ms)),
            r.search
                .as_ref()
                .map_or_else(String::new, |s| s.accepted.to_string()),
            r.source
                .input_file_bytes
                .map_or_else(String::new, |n| n.to_string()),
        ];
        writeln!(csv, "{}", fields.join(","))?;
    }
    fs::write(dir.join("report.csv"), csv)?;
    Ok(())
}

/// El menor recuento *medido* para un mismo protocolo. Los pares de control
/// con presupuesto reajustado se excluyen del barrido de límites comunes.
pub fn write_frontier(dir: &Path, reports: &[Report], silhouette: f64, normals: f64) -> Result<()> {
    use std::collections::BTreeMap;
    let mut groups = BTreeMap::<(String, String), Vec<&Report>>::new();
    for r in reports.iter().filter(|r| r.matched_to.is_none()) {
        groups
            .entry((
                r.source.fingerprint.clone(),
                r.method.map_or("external".into(), Method::id),
            ))
            .or_default()
            .push(r);
    }
    let mut csv = String::from(
        "source,source_id,method,trial_count,max_hausdorff_pct,max_silhouette_pct,max_normal_deg,status,budget,triangles,vertices,render_vertices,glb_bytes,hausdorff_pct,chamfer_pct,silhouette_loss_pct,normal_deg,albedo_mae_pct,envelope\n",
    );
    for ((id, method), rows) in groups {
        let first = rows[0];
        let name = csv_text(&first.source.name);
        write!(
            csv,
            "{name},{id},{method},{},{},{silhouette},{normals},",
            rows.len(),
            first.parameters.tolerance_pct
        )?;
        let best = rows
            .iter()
            .filter(|r| {
                r.passes()
                    && r.result.clean()
                    && r.source.topology.clean()
                    && r.result.triangles < r.source.topology.triangles
                    && r.scores.normal_deg <= normals
                    && r.scores.silhouette_loss_pct <= silhouette
            })
            .min_by_key(|r| (r.result.triangles, r.render_vertices, r.parameters.budget));
        if let Some(r) = best {
            let s = &r.scores;
            writeln!(
                csv,
                "observed,{},{},{},{},{},{:.8},{:.8},{:.6},{:.6},{},{:?}",
                r.parameters.budget,
                r.result.triangles,
                r.result.vertices,
                r.render_vertices,
                r.result_glb_bytes,
                s.hausdorff_pct,
                s.chamfer_pct,
                s.silhouette_loss_pct,
                s.normal_deg,
                s.albedo_mae_pct
                    .map(|v| format!("{v:.6}"))
                    .unwrap_or_default(),
                s.envelope.verdict
            )?;
        } else {
            let reason = if first.source.topology.clean() {
                "none_observed"
            } else {
                "invalid_input_topology"
            };
            writeln!(csv, "{reason},,,,,,,,,,,")?;
        }
    }
    fs::write(dir.join("frontier.csv"), csv)?;
    Ok(())
}

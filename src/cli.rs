use crate::{
    experiment::{self, Report, Source, Trial},
    io,
    metrics::Protocol,
    reconstruct::{Method, Params, Steps, bake},
    samples::{self, Sample},
};
use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand};
use std::path::{Path, PathBuf};

pub(crate) fn help_text(es: &'static str, en: &'static str) -> &'static str {
    if spanish_locale() { es } else { en }
}

pub(crate) fn spanish_locale() -> bool {
    ["MOLDE_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|s| !s.is_empty())
        .is_some_and(|s| s.to_ascii_lowercase().starts_with("es"))
}

#[derive(Parser)]
#[command(
    version,
    about = help_text("Molde · Optimización de escenas GLB y reconstrucción de mallas", "Molde · GLB scene optimization and mesh reconstruction")
)]
pub struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = help_text("Compara el GLB propuesto con dos controles de meshoptimizer sin reajustar el objetivo.", "Compare a candidate GLB with two meshoptimizer baselines at a fixed target."))]
    #[cfg(not(target_arch = "wasm32"))]
    SceneCompare {
        input: std::path::PathBuf,
        candidate: std::path::PathBuf,
        #[arg(long)]
        report: std::path::PathBuf,
        #[arg(long, default_value_t = 448)]
        resolution: usize,
        #[arg(long, default_value_t = 0.65)]
        threshold: f64,
        #[arg(help = help_text("Partes iguales por intervalo para las tres alternativas (2, 4, 8 o 16).", "Equal subdivisions per interval for all three variants (2, 4, 8 or 16)."))]
        #[arg(long, default_value_t = 2)]
        subdivisions: u8,
    },
    #[command(about = help_text("Vuelve a deformar los dos GLB en todas sus claves y mide las dos superficies.", "Deform both GLBs at every keyframe and measure the two surfaces."))]
    #[cfg(not(target_arch = "wasm32"))]
    AuditMotion {
        input: std::path::PathBuf,
        candidate: std::path::PathBuf,
        #[arg(long)]
        report: std::path::PathBuf,
        #[arg(long, default_value_t = 0.65)]
        threshold: f64,
        #[arg(help = help_text("Añade el punto medio entre cada par de tiempos consecutivos.", "Add the midpoint between each consecutive pair of times."))]
        #[arg(long)]
        midpoints: bool,
        #[arg(help = help_text("Partes iguales por intervalo de claves (1, 2, 4, 8 o 16). Incluye los extremos.", "Uniform subdivisions per keyframe interval (1, 2, 4, 8 or 16). Includes endpoints."))]
        #[arg(long, conflicts_with = "midpoints")]
        subdivisions: Option<u8>,
    },
    #[command(about = help_text("Reduce un GLB sin aplanar los nodos. Conserva esqueletos, gestos y clips compatibles.", "Simplify a GLB without flattening its scene graph. Preserve supported rigs, morph targets and clips."))]
    #[cfg(not(target_arch = "wasm32"))]
    Scene {
        input: PathBuf,
        output: PathBuf,
        #[arg(long)]
        report: Option<PathBuf>,
        #[arg(help = help_text("JSON con mesh, primitive e indices que se deben conservar en sus posiciones originales.", "JSON with mesh, primitive and indices whose original positions must be preserved."))]
        #[arg(long)]
        pins: Option<PathBuf>,
        #[command(flatten)]
        config: crate::scene::Config,
    },
    #[command(about = help_text("Busca la reducción más pequeña que cumpla los umbrales entre las ensayadas.", "Find the smallest tested reduction that meets the quality thresholds."))]
    Optimize {
        input: PathBuf,
        #[arg(long)]
        method: Option<Method>,
        #[arg(long, default_value_t = 12000)]
        budget: usize,
        #[arg(long, default_value_t = 6)]
        rounds: usize,
        #[arg(long, default_value_t = 1.)]
        max_silhouette: f64,
        #[arg(long, default_value_t = 15.)]
        max_normal: f64,
        #[arg(help = help_text("Contrasta QEM controlado con la segunda estrategia de ajuste.", "Compare guarded QEM with the second fitting strategy."))]
        #[arg(long)]
        alternate: bool,
        #[arg(long)]
        atlas: Option<u32>,
        #[command(flatten)]
        options: Options,
        #[arg(long, short, default_value = "out/optimal")]
        out: PathBuf,
    },
    #[command(about = help_text("Genera niveles de detalle independientes y los mide contra el original.", "Generate separate detail levels and measure each against the original."))]
    Lod {
        input: PathBuf,
        #[arg(long)]
        method: Option<Method>,
        #[arg(
            long,
            value_delimiter = ',',
            default_value = "near,balanced,mobile,distant"
        )]
        levels: Vec<crate::lod::Level>,
        #[arg(long)]
        keep_uv: bool,
        #[arg(long, default_value_t = 16384)]
        samples: usize,
        #[arg(long, default_value_t = 0)]
        bound_cells: usize,
        #[arg(long, short, default_value = "out/lod")]
        out: PathBuf,
    },
    #[command(about = help_text("Compara los GLB renderizados desde ocho vistas fijas a varias escalas.", "Compare rendered GLBs from eight fixed viewpoints at multiple scales."))]
    #[cfg(not(target_arch = "wasm32"))]
    Views {
        input: PathBuf,
        #[arg(required = true, num_args=1..)]
        candidates: Vec<PathBuf>,
        #[arg(help = help_text("Tamaños que dividan el doble del mayor. El máximo es 1024.", "Sizes must divide twice the largest size. The maximum is 1024."))]
        #[arg(long, value_delimiter = ',', default_value = "128,256,512")]
        sizes: Vec<usize>,
        #[arg(long, short, default_value = "out/views")]
        out: PathBuf,
    },
    #[command(about = help_text("Fotograma PNG en CPU, sin ventana ni contexto gráfico.", "Render a PNG on the CPU without a window or graphics context."))]
    Render {
        input: PathBuf,
        output: PathBuf,
        #[arg(long, value_enum, default_value = "solid")]
        mode: crate::render::Mode,
        #[arg(help = help_text("Original contra el que se mide el error y se fija la escala de cámara.", "Reference mesh for the distance error and camera scale."))]
        #[arg(long)]
        reference: Option<PathBuf>,
        #[arg(long, default_value_t = 0.3)]
        error: f64,
        #[arg(long, default_value_t = 960)]
        width: usize,
        #[arg(long, default_value_t = 760)]
        height: usize,
        #[arg(long, default_value_t = 36.)]
        yaw: f32,
        #[arg(long, default_value_t = 32.)]
        pitch: f32,
        #[arg(help = help_text("Aumento de cámara. El centro es relativo al recuadro de la malla en pantalla.", "Camera zoom. The center is relative to the projected mesh bounds."))]
        #[arg(long, default_value_t = 1.)]
        zoom: f32,
        #[arg(long, default_value_t = 0.5)]
        center_x: f32,
        #[arg(long, default_value_t = 0.5)]
        center_y: f32,
    },
    #[command(about = help_text("Abre la ventana. Admite una ruta inicial.", "Open the desktop window with an optional input file."))]
    Gui { file: Option<PathBuf> },
    #[command(about = help_text("Captura la ventana real con datos calculados y la cierra al terminar.", "Capture the desktop window after processing and then close it."))]
    #[cfg(feature = "desktop")]
    Snapshot {
        output: PathBuf,
        #[arg(long)]
        input: Option<PathBuf>,
        #[arg(long, default_value = "flange")]
        sample: Sample,
        #[arg(long, default_value = "solid")]
        mode: crate::render::Mode,
        #[arg(long, default_value = "mold")]
        method: Method,
        #[arg(long, default_value_t = 1200)]
        budget: usize,
        #[arg(long, default_value_t = 0.3)]
        error: f64,
        #[arg(long, default_value_t = 1440.)]
        width: f32,
        #[arg(long, default_value_t = 940.)]
        height: f32,
        #[arg(long)]
        details: bool,
        #[arg(long)]
        front: bool,
        #[arg(long)]
        atlas: Option<u32>,
        #[arg(long, default_value = "qem")]
        against: Method,
    },
    #[command(about = help_text("Produce un GLB u OBJ de prueba.", "Generate a test GLB or OBJ."))]
    Generate {
        sample: Sample,
        output: PathBuf,
        #[arg(long, default_value_t = 32)]
        density: usize,
        #[arg(long,default_value_t=samples::SEED)]
        seed: u64,
    },
    #[command(about = help_text("Muestra un análisis JSON.", "Show a JSON analysis."))]
    Inspect { input: PathBuf },
    #[command(about = help_text("Evalúa un resultado existente frente al original.", "Evaluate an existing result against the original."))]
    Evaluate {
        input: PathBuf,
        result: PathBuf,
        #[command(flatten)]
        options: Options,
        #[arg(short, long, default_value = "out/eval")]
        out: PathBuf,
    },
    #[command(about = help_text("Compara métodos con una malla local y escribe GLB, CSV y JSON.", "Compare methods on a local mesh and write GLB, CSV and JSON files."))]
    Compare {
        input: PathBuf,
        #[command(flatten)]
        sweep: Sweep,
    },
    #[command(about = help_text("Ejecuta la misma comparación sobre modelos sintéticos con semilla fija.", "Run the same comparison on synthetic models with a fixed seed."))]
    Bench {
        #[arg(
            long,
            value_delimiter = ',',
            default_value = "box,rounded,console,cabinet,flange,washer,sphere,relief"
        )]
        cases: Vec<Sample>,
        #[arg(long, default_value_t = 32)]
        density: usize,
        #[arg(long,default_value_t=samples::SEED)]
        model_seed: u64,
        #[command(flatten)]
        sweep: Sweep,
    },
    #[command(about = help_text("Genera un atlas nuevo de color, normales tangentes y metal/rugosidad.", "Bake a new base color, tangent normal and metallic/roughness atlas."))]
    Bake {
        input: PathBuf,
        result: PathBuf,
        output: PathBuf,
        #[arg(long, default_value_t = 1024)]
        size: u32,
    },
}

#[derive(Args, Clone)]
struct Options {
    #[arg(help = help_text("Porcentaje de la diagonal del original.", "Percentage of the original bounding box diagonal."))]
    #[arg(long, default_value_t = 0.3)]
    error: f64,
    #[arg(long, default_value_t = 0.7)]
    edges: f64,
    #[arg(long, default_value_t = 0.55)]
    detail: f64,
    #[arg(help = help_text("Muestras de área por cada sentido, además de todos los vértices y centros.", "Area samples per direction, in addition to vertices and face centers."))]
    #[arg(long, default_value_t = 12000)]
    samples: usize,
    #[arg(long, default_value_t = 99473)]
    seed: u64,
    #[arg(long, default_value_t = 256)]
    resolution: usize,
    #[arg(help = help_text("Presupuesto de celdas para acotar el error continuo. Cero usa solo muestras.", "Cell budget for the continuous distance bound. Zero uses sampling only."))]
    #[arg(long, default_value_t = 0)]
    bound_cells: usize,
}
impl Options {
    fn params(&self, budget: usize) -> Params {
        Params {
            budget,
            tolerance_pct: self.error,
            edges: self.edges,
            detail: self.detail,
        }
    }
    fn protocol(&self) -> Protocol {
        Protocol {
            samples: self.samples,
            seed: self.seed,
            resolution: self.resolution,
            bound_cells: self.bound_cells,
        }
    }
}
#[derive(Args)]
struct Sweep {
    #[arg(help = help_text("Si se indica, hornea todas las salidas antes de medirlas, de 128 a 4096 px.", "Bake all outputs before measuring, from 128 to 4096 px."))]
    #[arg(long)]
    atlas: Option<u32>,
    #[command(flatten)]
    options: Options,
    #[arg(long, value_delimiter = ',', default_value = "1200")]
    budget: Vec<usize>,
    #[arg(long, value_delimiter = ',', default_value = "mold,hybrid,qem")]
    methods: Vec<Method>,
    #[arg(long, short, default_value = "out/comparison")]
    out: PathBuf,
    #[arg(help = help_text("Ejecuta también QEM al número real de caras de cada candidato.", "Also run QEM at the actual face count of each candidate."))]
    #[arg(long)]
    matched: bool,
    #[arg(help = help_text("Solo guarda los informes.", "Only write reports."))]
    #[arg(long)]
    reports_only: bool,
    #[arg(help = help_text("Para frontier.csv, pérdida media máxima de silueta en porcentaje.", "Maximum mean silhouette loss in percent for frontier.csv."))]
    #[arg(long, default_value_t = 1.)]
    max_silhouette: f64,
    #[arg(help = help_text("Para frontier.csv, diferencia media máxima de normales en grados.", "Maximum mean normal difference in degrees for frontier.csv."))]
    #[arg(long, default_value_t = 5.)]
    max_normal: f64,
}

fn print(r: &Report) {
    println!(
        "{:<24} {:<9} {:>7} → {:>7}  H {:>8.4}%  C {:>8.4}%  Δsil {:>7.4}%  N {:>6.2}°  {:>8.1} ms  {}{}",
        r.source.name,
        r.method.map_or("external".into(), Method::id),
        r.parameters.budget,
        r.result.triangles,
        r.scores.hausdorff_pct,
        r.scores.chamfer_pct,
        r.scores.silhouette_loss_pct,
        r.scores.normal_deg,
        r.reconstruction_ms,
        if r.passes() {
            if r.search.is_some() {
                "Objetivos de búsqueda cumplidos"
            } else if r.scores.envelope.verdict == crate::metrics::Verdict::Within {
                "Cota geométrica verificada"
            } else {
                "Margen geométrico observado"
            }
        } else if r.scores.envelope.verdict == crate::metrics::Verdict::Unresolved {
            "Cota sin resolver"
        } else {
            "Revisar"
        },
        r.matched_to
            .map_or(String::new(), |m| format!(" (par de {})", m.id()))
    );
}
fn record(
    trial: Trial,
    dir: &Path,
    cfg: &Sweep,
    reports: &mut Vec<Report>,
    source: &Source,
) -> Result<()> {
    print(&trial.report);
    if !cfg.reports_only {
        let suffix = trial
            .report
            .matched_to
            .map_or(String::new(), |m| format!("_for_{}", m.id()));
        let path = dir.join(format!(
            "{}{}.glb",
            trial.report.method.unwrap().id(),
            suffix
        ));
        if let Some(input) = source.path.as_deref() {
            io::protect(input, &path)?;
        }
        trial.save(&path)?;
    }
    reports.push(trial.report);
    Ok(())
}
fn execute(source: &Source, folder: &Path, cfg: &Sweep, reports: &mut Vec<Report>) -> Result<()> {
    let protocol = cfg.options.protocol();
    protocol.validate()?;
    ensure!(
        (0.0..=100.).contains(&cfg.max_silhouette) && (0.0..=180.).contains(&cfg.max_normal),
        "Umbrales de silueta o de normales inválidos"
    );
    for &budget in &cfg.budget {
        let dir = folder.join(budget.to_string());
        let params = cfg.options.params(budget);
        params.validate()?;
        for &method in &cfg.methods {
            let trial = experiment::run_with_atlas(source, method, params, protocol, cfg.atlas)
                .with_context(|| format!("{} · {} · {budget}", source.info.name, method.label()))?;
            let n = trial.mesh.f.len();
            record(trial, &dir, cfg, reports, source)?;
            for baseline in [Method::Qem, Method::Update] {
                if !cfg.matched
                    || method == baseline
                    || n > budget
                    || n == budget && cfg.methods.contains(&baseline)
                    || baseline == Method::Update && !cfg.methods.contains(&baseline)
                {
                    continue;
                }
                let mut reference = experiment::run_with_atlas(
                    source,
                    baseline,
                    Params {
                        budget: n,
                        ..params
                    },
                    protocol,
                    cfg.atlas,
                )?;
                reference.report.matched_to = Some(method);
                record(reference, &dir, cfg, reports, source)?;
            }
        }
        experiment::write_reports(&cfg.out, reports)?;
        experiment::write_frontier(&cfg.out, reports, cfg.max_silhouette, cfg.max_normal)?;
    }
    Ok(())
}

pub fn main() -> Result<()> {
    match Cli::parse().command.unwrap_or(Command::Gui { file: None }) {
        #[cfg(not(target_arch = "wasm32"))]
        Command::Views {
            input,
            candidates,
            sizes,
            out,
        } => {
            crate::appearance::compare(&input, &candidates, &sizes, &out)?;
        }
        Command::Render {
            input,
            output,
            mode,
            reference,
            error,
            width,
            height,
            yaw,
            pitch,
            zoom,
            center_x,
            center_y,
        } => {
            io::protect(&input, &output)?;
            if let Some(path) = &reference {
                io::protect(path, &output)?;
            }
            ensure!(
                output
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("png")),
                "Se espera una salida PNG"
            );
            use crate::render::*;
            ensure!(
                (32..=4096).contains(&width) && (32..=4096).contains(&height),
                "Tamaño PNG fuera del intervalo 32–4096"
            );
            let m = io::load(&input)?;
            // Una referencia fotográfica solo fija el encuadre. Evitar el
            // análisis, la BVH y la recodificación GLB para una foto normal.
            let source = reference.as_deref().map(io::load).transpose()?;
            let orig = source.as_ref().unwrap_or(&m);
            ensure!(
                (0.05..=100.).contains(&zoom)
                    && (0.0..=1.).contains(&center_x)
                    && (0.0..=1.).contains(&center_y)
                    && yaw.is_finite()
                    && pitch.is_finite()
                    && error.is_finite()
                    && error >= 0.,
                "Cámara o tolerancia inválida"
            );
            let cam = Camera {
                yaw: yaw.to_radians(),
                pitch: pitch.to_radians(),
                zoom,
                ..Default::default()
            };
            let mut view = View::fit(orig, cam, width, height);
            view.center_on(orig, glam::Vec2::new(center_x, center_y));
            let limit = orig.bounds().diag() * error * 0.01;
            let ev = if mode == Mode::Heat {
                let src = source
                    .as_ref()
                    .context("El mapa de error requiere --reference")?;
                Some(crate::metrics::evaluate(
                    orig,
                    &crate::analysis::Analysis::new(src),
                    &m,
                    limit,
                    Protocol::default(),
                )?)
            } else {
                None
            };
            let regions =
                (mode == Mode::Regions).then(|| crate::analysis::Analysis::new(&m).planes);
            let frame = render(
                &m,
                view,
                &Display {
                    mode,
                    heat: ev.as_ref().map(|e| &e.result_heat),
                    limit,
                    planes: regions.as_deref(),
                    result: source.is_some(),
                    ..Default::default()
                },
            );
            if let Some(dir) = output.parent() {
                std::fs::create_dir_all(dir)?;
            }
            frame.save_with_format(&output, image::ImageFormat::Png)?;
            println!("{}", output.display());
        }
        Command::Generate {
            sample,
            output,
            density,
            seed,
        } => {
            let m = samples::generate(sample, density, seed)?;
            let bytes = io::save(&output, &m)?;
            println!(
                "{} · {} triángulos · {} bytes",
                output.display(),
                m.f.len(),
                bytes
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        Command::SceneCompare {
            input,
            candidate,
            report,
            resolution,
            threshold,
            subdivisions,
        } => {
            crate::scene::budget::run(
                &input,
                &candidate,
                &report,
                resolution,
                threshold,
                subdivisions,
            )?;
        }
        #[cfg(not(target_arch = "wasm32"))]
        Command::AuditMotion {
            input,
            candidate,
            report,
            threshold,
            midpoints,
            subdivisions,
        } => {
            let steps = subdivisions.unwrap_or(if midpoints { 2 } else { 1 });
            crate::scene::audit::run(&input, &candidate, &report, threshold, steps)?;
        }
        #[cfg(not(target_arch = "wasm32"))]
        Command::Scene {
            input,
            output,
            report,
            pins,
            config,
        } => {
            crate::scene::run(&input, &output, report.as_deref(), pins.as_deref(), config)?;
        }
        Command::Inspect { input } => println!(
            "{}",
            serde_json::to_string_pretty(&Source::file(&input)?.info)?
        ),
        Command::Optimize {
            input,
            method,
            budget,
            rounds,
            max_silhouette,
            max_normal,
            alternate,
            atlas,
            options,
            out,
        } => {
            let src = Source::file(&input)?;
            let method = method.unwrap_or_else(|| crate::lod::suggested_method(&src));
            let goal = crate::search::Goal {
                rounds,
                max_silhouette,
                max_normal,
                alternate,
            };
            let trial = crate::search::optimize(
                &src,
                method,
                options.params(budget),
                options.protocol(),
                atlas,
                goal,
            )?;
            let trace = trial.report.search.as_ref().unwrap();
            for probe in &trace.probes {
                println!(
                    "{:12} {:>7} → {:>7}  H {:>7.4}%  Δsil {:>7.4}%  N {:>6.2}°  {}",
                    probe.method.id(),
                    probe.budget,
                    probe.triangles,
                    probe.hausdorff_pct,
                    probe.silhouette_loss_pct,
                    probe.normal_deg,
                    if probe.accepted { "Dentro" } else { "Revisar" }
                );
            }
            let name = if trace.accepted {
                "resultado.glb"
            } else {
                "revisar.glb"
            };
            let path = out.join(name);
            io::protect(&input, &path)?;
            trial.save(&path)?;
            println!(
                "{} candidatos · {:.0} ms de búsqueda · {}",
                trace.probes.len(),
                trace.elapsed_ms,
                path.display()
            );
            let accepted = trace.accepted;
            experiment::write_reports(&out, &[trial.report])?;
            ensure!(
                accepted,
                "Ninguna reducción ensayada cumple todos los límites. Se ha guardado un candidato de revisión."
            );
        }
        Command::Lod {
            input,
            method,
            levels,
            keep_uv,
            samples,
            bound_cells,
            out,
        } => {
            let source = Source::file(&input)?;
            let method = method.unwrap_or_else(|| crate::lod::suggested_method(&source));
            let protocol = Protocol {
                samples,
                bound_cells,
                ..Protocol::default()
            };
            let settings = Params::default();
            let export = crate::lod::Export {
                method,
                keep_uv,
                edges: settings.edges,
                detail: settings.detail,
                protocol,
            };
            let rows = export.write(&source, &levels, &out)?;
            if let Some(t) = rows.first().and_then(|r| r.shared_ms) {
                println!("Colapsos compartidos entre niveles · {t:.1} ms");
            }
            for row in rows {
                print(&row);
            }
        }
        Command::Compare { input, sweep } => {
            execute(&Source::file(&input)?, &sweep.out, &sweep, &mut vec![])?
        }
        Command::Bench {
            cases,
            density,
            model_seed,
            sweep,
        } => {
            let mut reports = vec![];
            for sample in cases {
                let src = Source::example(sample, density, model_seed)?;
                let dir = sweep.out.join(sample.id());
                if !sweep.reports_only {
                    io::save(&dir.join("original.glb"), &src.mesh)?;
                }
                execute(&src, &dir, &sweep, &mut reports)?;
            }
        }
        Command::Evaluate {
            input,
            result,
            options,
            out,
        } => {
            let src = Source::file(&input)?;
            let m = io::load(&result)?;
            let params = options.params(m.f.len());
            let trial = experiment::measure(
                &src,
                m,
                None,
                params,
                options.protocol(),
                Steps {
                    route: result
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string(),
                    ..Default::default()
                },
                0.,
            )?;
            print(&trial.report);
            experiment::write_reports(&out, &[trial.report])?;
        }
        Command::Bake {
            input,
            result,
            output,
            size,
        } => {
            io::protect(&input, &output)?;
            io::protect(&result, &output)?;
            ensure!(
                output
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("glb")),
                "El atlas requiere una salida GLB"
            );
            let src = Source::file(&input)?;
            let low = io::load(&result)?;
            let m = bake::atlas(&src.mesh, &src.analysis, &low, size)?;
            let bytes = io::save(&output, &m)?;
            println!("{} · {} bytes", output.display(), bytes);
            for warning in m.warnings {
                println!("{warning}");
            }
        }
        Command::Gui { file } => {
            #[cfg(feature = "desktop")]
            crate::desktop::launch(file, None)?;
            #[cfg(not(feature = "desktop"))]
            {
                let _ = file;
                anyhow::bail!(
                    "Usa compare, bench, inspect o generate con la versión de línea de comandos"
                );
            }
        }
        #[cfg(feature = "desktop")]
        Command::Snapshot {
            output,
            input,
            sample,
            mode,
            method,
            budget,
            error,
            width,
            height,
            details,
            front,
            atlas,
            against,
        } => {
            if let Some(path) = &input {
                io::protect(path, &output)?;
            }
            ensure!(
                output
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("png")),
                "Se espera una salida PNG"
            );
            let params = Params {
                budget,
                tolerance_pct: error,
                ..Default::default()
            };
            params.validate()?;
            crate::desktop::launch(
                input,
                Some(crate::desktop::Capture {
                    output,
                    sample,
                    mode,
                    method,
                    params,
                    size: [width, height],
                    details,
                    front,
                    atlas,
                    against,
                }),
            )?;
        }
    }
    Ok(())
}

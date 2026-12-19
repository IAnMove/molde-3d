//! Ventana nativa y ejecución asíncrona. Las mallas son inmutables entre trabajos.
mod language;
use language::{english, tr_ui};

macro_rules! localized_format {
    ($original:literal, $translated:literal $(, $arg:expr)* $(,)?) => {
        if english() {
            format!($translated $(, $arg)*)
        } else {
            format!($original $(, $arg)*)
        }
    };
}

mod controls;
mod layout;
mod panes;
#[cfg(test)]
mod tests;
mod widgets;
use crate::{
    experiment::{self, Source, Trial},
    io,
    metrics::Protocol,
    reconstruct::{Method, Params, bake},
    render::{self, Camera, Mode},
    samples::{SEED, Sample},
};
use anyhow::{Context as _, Result};
use eframe::egui::*;
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
    time::Duration,
};

#[derive(Clone)]
enum Asset {
    File(PathBuf),
    Demo(Sample),
}

pub struct Capture {
    pub atlas: Option<u32>,
    pub against: Method,
    pub front: bool,
    pub output: PathBuf,
    pub sample: Sample,
    pub mode: Mode,
    pub method: Method,
    pub params: Params,
    pub size: [f32; 2],
    pub details: bool,
}

enum Message {
    Loaded(Arc<Source>, Vec<Arc<Trial>>, Params, Method),
    Trials(Vec<Arc<Trial>>),
    Saved(String),
}
struct Job {
    title: String,
    rx: mpsc::Receiver<Result<Message>>,
    started: std::time::Instant,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Examples,
    Method,
    Profiles,
    Export,
    View,
}
#[derive(Default)]
struct Cache {
    key: Option<panes::Key>,
    texture: Option<TextureHandle>,
}
struct App {
    optimize: bool,
    goal: crate::search::Goal,
    against: Method,
    atlas: Option<u32>,
    src: Option<Arc<Source>>,
    trials: Vec<Arc<Trial>>,
    selected: usize,
    method: Method,
    params: Params,
    mode: Mode,
    protocol: Protocol,
    match_qem: bool,
    grid: bool,
    linked: bool,
    camera: [Camera; 2],
    cache: [Cache; 2],
    generation: u64,
    job: Option<Job>,
    notice: String,
    failure: Option<String>,
    details: bool,
    menu: Option<(Menu, Rect)>,
    capture: Option<Capture>,
    settled: u32,
    show_config: bool,
}
impl App {
    fn new(ctx: &Context, file: Option<PathBuf>, capture: Option<Capture>) -> Self {
        widgets::style(ctx);
        let sample = capture.as_ref().map_or(Sample::Flange, |x| x.sample);
        let mode = capture.as_ref().map_or(Mode::Solid, |x| x.mode);
        let method = capture.as_ref().map_or(Method::Mold, |x| x.method);
        let params = capture.as_ref().map_or_else(Params::default, |x| x.params);
        let mut app = Self {
            optimize: false,
            goal: Default::default(),
            against: capture.as_ref().map_or(Method::Qem, |c| c.against),
            atlas: capture.as_ref().and_then(|c| c.atlas),
            src: None,
            trials: vec![],
            selected: 0,
            params,
            method,
            mode,
            protocol: Protocol::default(),
            match_qem: true,
            grid: true,
            linked: true,
            camera: [Camera::default(); 2],
            cache: Default::default(),
            generation: 0,
            job: None,
            notice: String::new(),
            failure: None,
            details: false,
            menu: None,
            capture,
            settled: 0,
            show_config: false,
        };
        app.load(ctx, file.map_or(Asset::Demo(sample), Asset::File));
        app
    }
    fn start(
        &mut self,
        ctx: &Context,
        title: &str,
        work: impl FnOnce() -> Result<Message> + Send + 'static,
    ) {
        if self.job.is_some() {
            return;
        }
        self.menu = None;
        self.failure = None;
        self.notice.clear();
        let (tx, rx) = mpsc::channel();
        let context = ctx.clone();
        self.job = Some(Job {
            title: title.into(),
            rx,
            started: std::time::Instant::now(),
        });
        std::thread::spawn(move || {
            let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                .unwrap_or_else(|_| {
                    Err(anyhow::anyhow!(tr_ui(
                        "El proceso se interrumpió. El original sigue disponible."
                    )))
                });
            let _ = tx.send(answer);
            context.request_repaint();
        });
    }
    fn load(&mut self, ctx: &Context, asset: Asset) {
        let compare = self.match_qem.then_some(self.against);
        let atlas = self.atlas;
        let protocol = self.protocol;
        let params = self.params;
        let method = self.method;
        let testing = self.capture.is_some();
        let demo = matches!(asset, Asset::Demo(_));
        self.start(ctx, tr_ui("Analizando la malla"), move || {
            let src = Arc::new(match asset {
                Asset::File(path) => Source::file(&path)?,
                Asset::Demo(sample) => Source::example(sample, 32, SEED)?,
            });
            let method = if testing {
                method
            } else {
                crate::lod::suggested_method(&src)
            };
            let mut params = if testing { params } else { Params::default() };
            if !testing && !demo {
                params.budget = (src.mesh.f.len() / 3)
                    .clamp(12, 12000)
                    .min(src.mesh.f.len());
            }
            let trials = if testing || demo {
                compute(
                    &src,
                    params,
                    method,
                    compare,
                    protocol,
                    if demo && !testing { None } else { atlas },
                    None,
                )?
            } else {
                vec![]
            };
            Ok(Message::Loaded(src, trials, params, method))
        });
    }
    fn process(&mut self, ctx: &Context) {
        let Some(src) = self.src.clone() else {
            return;
        };
        let method = self.method;
        let p = self.params;
        let compare = self.match_qem.then_some(self.against);
        let protocol = self.protocol;
        let atlas = self.atlas;
        let search = self.optimize.then_some(self.goal);
        self.start(
            ctx,
            if self.optimize {
                tr_ui("Buscando el menor recuento conforme")
            } else {
                tr_ui("Reconstruyendo y midiendo")
            },
            move || {
                Ok(Message::Trials(compute(
                    &src, p, method, compare, protocol, atlas, search,
                )?))
            },
        );
    }
    fn update_job(&mut self, ctx: &Context) {
        let Some(job) = &self.job else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(80));
        let answer = match job.rx.try_recv() {
            Ok(x) => x,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!(tr_ui("No se recibió el resultado"))),
        };
        self.job = None;
        match answer {
            Err(e) => self.failure = Some(format!("{e:#}")),
            Ok(Message::Saved(msg)) => self.notice = msg,
            Ok(Message::Loaded(src, trials, p, method)) => {
                self.reset_camera();
                if let Some(sample) = src.info.sample {
                    let mut cam = Camera::default();
                    match sample {
                        Sample::Console => {
                            cam.pitch = 0.93;
                            cam.yaw = 0.39;
                        }
                        Sample::Cabinet => {
                            cam.pitch = 0.32;
                            cam.yaw = 0.48;
                        }
                        Sample::Relief => {
                            cam.pitch = 0.50;
                            cam.yaw = 0.88;
                        }
                        _ => {}
                    }
                    self.camera = [cam; 2];
                }
                if self.capture.as_ref().is_some_and(|x| x.front) {
                    self.camera = [Camera {
                        yaw: 0.,
                        pitch: 0.,
                        ..Default::default()
                    }; 2];
                }
                if self.capture.is_none()
                    && (src.mesh.textured()
                        || matches!(src.info.sample, Some(Sample::Console | Sample::Cabinet)))
                {
                    self.mode = Mode::Textured;
                } else if self.capture.is_none() {
                    self.mode = Mode::Solid;
                }
                if self.capture.is_none() {
                    self.optimize = false;
                    self.atlas = crate::lod::Level::Balanced.preset(&src).atlas;
                    if src.mesh.textured() && src.info.sample.is_none() {
                        self.camera = [Camera {
                            yaw: 0.,
                            pitch: 0.,
                            ..Default::default()
                        }; 2];
                    }
                }
                self.src = Some(src);
                self.params = p;
                self.method = method;
                self.set_results(trials);
                self.details = self.capture.as_ref().is_some_and(|x| x.details);
            }
            Ok(Message::Trials(trials)) => self.set_results(trials),
        }
        ctx.request_repaint();
    }
    fn select(&mut self, id: usize) {
        self.selected = id;
        self.generation += 1;
    }
    fn set_results(&mut self, data: Vec<Arc<Trial>>) {
        self.trials = data;
        self.select(0);
    }
    fn trial(&self) -> Option<&Arc<Trial>> {
        self.trials.get(self.selected)
    }
    fn reset_camera(&mut self) {
        self.camera = [Camera::default(); 2];
    }
    fn open(&mut self, ctx: &Context) {
        if self.job.is_some() {
            return;
        }
        if let Some(path) = rfd::FileDialog::new()
            .set_title(tr_ui("Abrir un modelo 3D"))
            .add_filter(tr_ui("Mallas"), &["obj", "stl", "ply", "glb", "gltf"])
            .pick_file()
        {
            self.load(ctx, Asset::File(path));
        }
    }
    fn save_levels(&mut self, ctx: &Context) {
        let Some(src) = self.src.clone() else {
            return;
        };
        if self.job.is_some() {
            return;
        }
        let Some(folder) = rfd::FileDialog::new()
            .set_title(tr_ui(
                "Crear una carpeta para cuatro niveles GLB y sus informes",
            ))
            .pick_folder()
        else {
            return;
        };
        let export = crate::lod::Export {
            method: self.method,
            protocol: self.protocol,
            keep_uv: self.atlas.is_none(),
            edges: self.params.edges,
            detail: self.params.detail,
        };
        self.start(ctx,tr_ui("Generando cuatro niveles desde el original"),move||{
            let stem=std::path::Path::new(&src.info.name).file_stem().unwrap_or_default().to_string_lossy();
            let mut n=1usize;
            let path=loop{
                let name=if n==1{format!("{stem}_LOD")}else{format!("{stem}_LOD_{n}")};
                let path=folder.join(name);
                match std::fs::create_dir(&path){
                    Ok(())=>break path,
                    Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{n+=1;}
                    Err(e)=>return Err(e.into())
                }
            };
            let rows=export.write(&src,&crate::lod::Level::ALL,&path)?;
            let count=rows.iter().filter(|r|!r.passes()).count();
            if count!=0{
                anyhow::bail!(localized_format!("Se han guardado cuatro niveles en {}. Revisa {count} que no cumplen los objetivos. Consulta report.json.", "Four levels saved to {}. Review the {count} outside your targets in report.json.",path.display()));
            }
            Ok(Message::Saved(localized_format!("Cuatro niveles en {}", "Four levels in {}",path.display())))
        });
    }

    fn save(&mut self, ctx: &Context, ext: &str, atlas: bool) {
        let (Some(src), Some(trial)) = (self.src.clone(), self.trial().cloned()) else {
            return;
        };
        if self.job.is_some() {
            return;
        }
        let stem = src
            .info
            .name
            .rsplit_once('.')
            .map_or(src.info.name.as_str(), |(stem, _)| stem);
        let label = if atlas {
            "atlas".to_owned()
        } else {
            trial.report.method.unwrap_or(self.method).id()
        };
        let Some(mut file) = rfd::FileDialog::new()
            .set_title(tr_ui("Exportar resultado"))
            .add_filter(ext.to_uppercase(), &[ext])
            .set_file_name(format!("{stem}_{label}.{ext}"))
            .save_file()
        else {
            return;
        };
        if file
            .extension()
            .is_none_or(|x| !x.eq_ignore_ascii_case(ext))
        {
            file.set_extension(ext);
        }
        let report = ext == "json";
        let reports: Vec<_> = self.trials.iter().map(|t| t.report.clone()).collect();
        self.start(
            ctx,
            if atlas {
                tr_ui("Horneando el atlas en CPU")
            } else {
                tr_ui("Escribiendo archivo")
            },
            move || {
                if let Some(path) = &src.path {
                    io::protect(path, &file)?;
                }
                if report {
                    std::fs::write(&file, serde_json::to_vec_pretty(&reports)?)?;
                } else if atlas {
                    let baked = bake::atlas(&src.mesh, &src.analysis, &trial.mesh, 2048)?;
                    io::save(&file, &baked)?;
                } else {
                    trial.save(&file)?;
                }
                Ok(Message::Saved(localized_format!(
                    "Guardado en {}",
                    "Saved to {}",
                    file.display()
                )))
            },
        );
    }
    fn toggle_menu(&mut self, kind: Menu, rect: Rect) {
        self.menu = if self.menu.is_some_and(|(m, _)| m == kind) {
            None
        } else {
            Some((kind, rect))
        };
    }
    fn snapshot(&mut self, ctx: &Context) {
        let Some(capture) = &self.capture else {
            return;
        };
        if self.job.is_some() {
            return;
        }
        if let Some(message) = &self.failure {
            eprintln!("{message}");
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        self.settled += 1;
        if self.settled == 4 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::default()));
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| {
                if let Event::Screenshot { image, .. } = e {
                    Some(image.clone())
                } else {
                    None
                }
            })
        });
        if let Some(image) = image {
            let pixels: Vec<u8> = image
                .pixels
                .iter()
                .flat_map(|p| p.to_srgba_unmultiplied())
                .collect();
            let [w, h] = image.size;
            let file = &capture.output;
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            match image::save_buffer(file, &pixels, w as u32, h as u32, image::ColorType::Rgba8) {
                Ok(()) => println!("{} · {w} × {h}", file.display()),
                Err(e) => eprintln!("{e}"),
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if self.settled > 180 {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        ctx.request_repaint_after(Duration::from_millis(20));
    }
}

fn compute(
    src: &Source,
    p: Params,
    method: Method,
    compare: Option<Method>,
    protocol: Protocol,
    atlas: Option<u32>,
    search: Option<crate::search::Goal>,
) -> Result<Vec<Arc<Trial>>> {
    let first = if let Some(goal) = search {
        crate::search::optimize(src, method, p, protocol, atlas, goal)?
    } else {
        experiment::run_with_atlas(src, method, p, protocol, atlas)?
    };
    let method = first.report.method.unwrap_or(method);
    let target = first.mesh.f.len().min(p.budget);
    let mut list = vec![Arc::new(first)];
    if let Some(reference) = compare.filter(|&x| x != method) {
        match experiment::run_with_atlas(
            src,
            reference,
            Params {
                budget: target,
                ..p
            },
            protocol,
            atlas,
        ) {
            Ok(mut b) => {
                b.report.matched_to = Some(method);
                list.push(Arc::new(b));
            }
            Err(e) => {
                Arc::get_mut(&mut list[0])
                    .unwrap()
                    .report
                    .steps
                    .notes
                    .push(localized_format!(
                        "{} sin resultado. {e}",
                        "{} returned no result. {e}",
                        tr_ui(reference.label())
                    ))
            }
        }
    }
    Ok(list)
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.update_job(ctx);
        if self.job.is_none()
            && !self.details
            && !self.show_config
            && self.failure.is_none()
            && self.menu.is_none()
        {
            if let Some(path) =
                ctx.input(|x| x.raw.dropped_files.first().and_then(|f| f.path.clone()))
            {
                self.load(ctx, Asset::File(path));
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
                self.open(ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
                self.save(ctx, "glb", false);
            }
            if !ctx.wants_keyboard_input() {
                if ctx.input(|i| i.key_pressed(Key::F)) {
                    self.reset_camera();
                }
                if ctx.input(|i| i.key_pressed(Key::Enter)) {
                    self.process(ctx);
                }
            }
        }
        self.layout(ctx);
        self.snapshot(ctx);
    }
}

pub fn launch(file: Option<PathBuf>, capture: Option<Capture>) -> Result<()> {
    language::initialize();
    let size = capture.as_ref().map_or([1440., 920.], |c| c.size);
    let output = capture.as_ref().map(|c| c.output.clone());
    let viewport = ViewportBuilder::default()
        .with_inner_size(size)
        .with_min_inner_size([990., 680.])
        .with_title(tr_ui("Molde  ·  Reconstrucción 3D"))
        .with_active(capture.is_none())
        .with_icon(widgets::icon_data());
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Molde",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(&cc.egui_ctx, file, capture)))),
    )
    .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    if let Some(path) = output {
        std::fs::metadata(path).context(tr_ui("No se guardó la captura"))?;
    }
    Ok(())
}

//! Ruta de escenas. A diferencia del análisis estático, aquí no se aplican
//! las transformaciones a la geometría ni se descarta la jerarquía.
pub mod audit;
#[cfg(not(target_arch = "wasm32"))]
pub mod budget;
mod contract;
mod coverage;
mod focus;
pub use focus::Focus;
mod flat;
mod footprint;
mod format;
mod pose;
mod quality;
mod shading;
mod simplify;
mod stitch;
#[cfg(test)]
mod tests;
mod texture;

use anyhow::{Context, Result, ensure};
use format::{Data, Pack, id, list, split, view};
use pose::{Clip, Motion};
use serde::Serialize;
use serde_json::Value as V;
use simplify::{Part, Record};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{fs, io::Write, path::Path};
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

#[derive(clap::ValueEnum, Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Strategy {
    #[value(help = crate::cli::help_text("Controla además el cambio de la silueta durante cada contracción.", "Also check silhouette changes during each edge collapse."))]
    Adaptive,
    #[value(help = crate::cli::help_text("Sigue el error de cada punto y comprueba cada posible contacto en reposo.", "Track pointwise error and check potential contacts at rest."))]
    Guarded,
    #[value(help = crate::cli::help_text("QEM con condición de enlace y seguimiento de los apoyos geométricos en las poses.", "QEM with the link condition and tracked surface anchors across control poses."))]
    Tracked,
    #[value(help = crate::cli::help_text("QEM por aristas con condición de enlace y control de las costuras.", "Edge-based QEM with the link condition and seam protection."))]
    Link,
    #[value(help = crate::cli::help_text("meshoptimizer con atributos y bloqueos locales.", "meshoptimizer with attributes and local locks."))]
    Meshopt,
}

#[derive(clap::Args, Debug, Clone, Copy, Serialize)]
pub struct Config {
    #[arg(long, value_enum,default_value_t=Strategy::Adaptive)]
    pub strategy: Strategy,
    #[arg(help = crate::cli::help_text("Fracción inicial de caras por superficie. Se permiten más si lo exige la calidad.", "Initial share of triangles to keep per surface. Quality checks can retain more."))]
    #[arg(long, default_value_t = 0.16)]
    pub ratio: f64,
    #[arg(long, help = crate::cli::help_text("Busca menos caras con los mismos límites de calidad usando el historial adaptativo.", "Search for fewer triangles under the same quality limits using adaptive collapse history."))]
    pub auto: bool,
    #[arg(long, help = crate::cli::help_text("Límite opcional del lado mayor en texturas RGB de hasta 4096 px. Puede perder detalle.", "Optional maximum edge for RGB textures up to 4096 px. Can lose detail."))]
    pub texture_limit: Option<u32>,
    #[arg(help = crate::cli::help_text("Desviación bidireccional muestreada en reposo, en % de la diagonal.", "Sampled bidirectional rest error as a percentage of the bounding box diagonal."))]
    #[arg(long, default_value_t = 0.4)]
    pub error: f64,
    #[arg(help = crate::cli::help_text("Máxima desviación transportada a poses de control, en % de la diagonal de cada pose.", "Maximum deviation in control poses as a percentage of the diagonal of each pose."))]
    #[arg(long, default_value_t = 0.65)]
    pub motion_error: f64,
    #[arg(long, default_value_t = 1.)]
    pub max_silhouette: f64,
    #[arg(long, default_value_t = 15.)]
    pub max_normal: f64,
    #[arg(long, default_value_t = 384)]
    pub resolution: usize,
    #[arg(help = crate::cli::help_text("Poses equidistantes por clip, además de la pose inicial.", "Equally spaced poses per clip in addition to the initial pose."))]
    #[arg(long, default_value_t = 7)]
    pub frames: usize,
    #[arg(help = crate::cli::help_text("Comprueba cada intervalo y repite desde el original añadiendo poses que fallaron.", "Check each interval and retry from the original with failed poses added."))]
    #[arg(long)]
    pub refine_motion: bool,
    #[arg(help = crate::cli::help_text("Partes iguales por intervalo de claves al verificar (2, 4, 8 o 16).", "Uniform subdivisions per keyframe interval during verification (2, 4, 8 or 16)."))]
    #[arg(long, default_value_t = 2, requires = "refine_motion")]
    pub motion_subdivisions: u8,
    #[arg(help = crate::cli::help_text("Si el mismo punto baricéntrico falla, mide la distancia al triángulo deformado.", "If a barycentric point fails, measure distance to the deformed triangle."))]
    #[arg(long)]
    pub reproject: bool,
    #[arg(help = crate::cli::help_text("Reparación opcional en objetos rígidos. Abertura entre bordes en % de la diagonal.", "Optional repair for rigid objects. Gap as a percentage of the diagonal."))]
    #[arg(long, default_value_t = 0.)]
    pub seam_gap: f64,
    #[arg(help = crate::cli::help_text("Una segunda pasada encuentra parejas que dependían de una unión previa.", "A second pass finds pairs made possible by the first stitch."))]
    #[arg(long, default_value_t = 1)]
    pub seam_rounds: usize,
    #[arg(help = crate::cli::help_text("Reconstruye normales por cara si todas las de entrada son planas y geométricas.", "Rebuild per-face normals when all input normals are flat and geometric."))]
    #[arg(long)]
    pub rebuild_flat: bool,
    #[arg(help = crate::cli::help_text("Genera normales suaves desde el original para superficies rígidas reducidas sin normales. Puede suavizar aristas duras.", "Generate smooth normals from the source for reduced rigid surfaces with missing normals. May soften sharp edges."))]
    #[arg(long)]
    pub smooth_missing: bool,
    #[arg(long, value_name="MESH:PRIMITIVE:VERTEX:RADIUS_PCT", help = crate::cli::help_text("Prioriza una zona alrededor de un vértice del GLB original. Radio en porcentaje de la diagonal de la superficie.", "Prioritize a region around a vertex of the source GLB. Radius is a percentage of the surface diagonal."))]
    pub focus: Option<Focus>,
    #[arg(help = crate::cli::help_text("Fija la envolvente convexa en XZ local que usan las colisiones verticales.", "Lock the convex local XZ footprint used for vertical collisions."))]
    #[arg(long)]
    pub preserve_footprint: bool,
    #[arg(help = crate::cli::help_text("Desvío local de un borde de UV, en píxeles de un atlas de referencia de 1024.", "Local UV boundary deviation in pixels on a 1024 px reference atlas."))]
    #[arg(long)]
    pub uv_seam: Option<f64>,
    #[arg(long, default_value_t = 48)]
    pub min_faces: usize,
}

#[derive(Serialize, Debug)]
pub struct Report {
    pub config: Config,
    pub triangles_in: usize,
    pub triangles_out: usize,
    pub vertices_in: usize,
    pub vertices_out: usize,
    pub bytes_in: usize,
    pub bytes_out: usize,
    pub pruned_accessors: usize,
    pub resized_images: Vec<texture::Resize>,
    pub duration_ms: f64,
    pub meshes: usize,
    pub nodes: usize,
    pub skins: usize,
    pub bones: usize,
    pub targets: usize,
    pub images: usize,
    pub materials: usize,
    pub animation_channels: usize,
    clips: Vec<Clip>,
    pub pose_count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub motion_checks: Vec<audit::Audit>,
    pub verified: bool,
    parts: Vec<Record>,
}
fn check_scene(doc: &V, bin: &[u8], out: &V, result: &[u8]) -> Result<()> {
    for name in [
        "asset",
        "nodes",
        "scene",
        "scenes",
        "materials",
        "samplers",
        "cameras",
        "textures",
        "extensions",
        "extensionsUsed",
        "extensionsRequired",
        "extras",
    ] {
        ensure!(doc[name] == out[name], "Cambió la sección {name}")
    }
    // Accessor numbers may move when unused data is removed. Compare their
    // decoded values and all other fields, including interpolation and targets.
    let verify = |original: &mut V, actual: &V| -> Result<()> {
        ensure!(
            Data::access(doc, bin, id(original)?)? == Data::access(out, result, id(actual)?)?,
            "Datos de esqueleto o animación diferentes al reabrir el GLB"
        );
        *original = actual.clone();
        Ok(())
    };
    let mut animations = doc["animations"].clone();
    for (ai, anim) in animations.as_array_mut().into_iter().flatten().enumerate() {
        for (si, sampler) in anim
            .get_mut("samplers")
            .and_then(V::as_array_mut)
            .into_iter()
            .flatten()
            .enumerate()
        {
            for key in ["input", "output"] {
                verify(
                    &mut sampler[key],
                    &out["animations"][ai]["samplers"][si][key],
                )?;
            }
        }
    }
    ensure!(
        animations == out["animations"],
        "Cambió la sección animations"
    );
    let mut skins = doc["skins"].clone();
    for (si, skin) in skins.as_array_mut().into_iter().flatten().enumerate() {
        if let Some(i) = skin.get_mut("inverseBindMatrices") {
            verify(i, &out["skins"][si]["inverseBindMatrices"])?;
        }
    }
    ensure!(skins == out["skins"], "Cambió la sección skins");
    ensure!(
        list(&doc["images"]).len() == list(&out["images"]).len(),
        "Faltan imágenes"
    );
    for (a, b) in list(&doc["images"]).iter().zip(list(&out["images"])) {
        if a["bufferView"].is_null() {
            ensure!(a == b, "Imagen embebida alterada")
        } else {
            ensure!(
                a["mimeType"] == b["mimeType"]
                    && view(doc, bin, id(&a["bufferView"])?)?
                        == view(out, result, id(&b["bufferView"])?)?,
                "Los datos de imagen han cambiado"
            )
        }
    }
    ensure!(
        list(&doc["meshes"]).len() == list(&out["meshes"]).len(),
        "Faltan mallas"
    );
    for (a, b) in list(&doc["meshes"]).iter().zip(list(&out["meshes"])) {
        for k in ["name", "weights", "extensions", "extras"] {
            ensure!(a[k] == b[k], "Cambió una propiedad de la malla")
        }
        ensure!(
            list(&a["primitives"]).len() == list(&b["primitives"]).len(),
            "Faltan superficies"
        );
        for (u, v) in list(&a["primitives"]).iter().zip(list(&b["primitives"])) {
            for k in ["mode", "material", "extensions", "extras"] {
                ensure!(u[k] == v[k], "Cambió una propiedad de superficie")
            }
        }
    }
    Ok(())
}

/// Referencias externas a una tabla concreta de vértices antes de la importación.
#[derive(serde::Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Pins {
    pub mesh: usize,
    pub primitive: usize,
    pub indices: Vec<u32>,
}

pub fn optimize(input: &[u8], params: Config) -> Result<(Vec<u8>, Report)> {
    optimize_pinned(input, params, None)
}

pub fn optimize_pinned(
    input: &[u8],
    params: Config,
    pins: Option<&Pins>,
) -> Result<(Vec<u8>, Report)> {
    optimize_observed(input, params, pins, &mut |_, _, _| {})
}

/// El progreso refleja trabajo real. La verificación puede requerir otro
/// intento, así que las cuentas corresponden a una fase y no al proceso entero.
pub fn optimize_observed(
    input: &[u8],
    params: Config,
    pins: Option<&Pins>,
    notify: &mut dyn FnMut(&'static str, usize, usize),
) -> Result<(Vec<u8>, Report)> {
    let start = Instant::now();
    ensure!(
        params
            .texture_limit
            .is_none_or(|v| matches!(v, 512 | 1024 | 2048)),
        "Invalid texture limit"
    );
    let mut extra = Vec::new();
    let mut history = Vec::new();
    loop {
        // Nunca encadenamos dos decimaciones. Una pose fallida se convierte en
        // restricción de la siguiente ejecución sobre los datos originales.
        notify("reduce", history.len() + 1, 0);
        let (bytes, mut report) = attempt(input, params, &extra, pins, notify)?;
        if params.refine_motion && report.skins > 0 {
            let check = audit::sampled(
                input,
                &bytes,
                params.motion_error,
                params.motion_subdivisions,
                notify,
            )?;
            let outside = check.exceeded;
            let previous = extra.len();
            if outside > 0 {
                for p in check.violations() {
                    if !extra.contains(&p) {
                        extra.push(p);
                    }
                    if extra.len() == previous + 32 {
                        break;
                    }
                }
            }
            history.push(check);
            if outside > 0 {
                ensure!(
                    history.len() <= 3 && extra.len() > previous,
                    "Quedan {outside} poses fuera del margen. No se exportó esta variante. Prueba con menor --error o con mayor --ratio."
                );
                continue;
            }
        }
        let bytes = if let Some(limit) = params.texture_limit {
            notify("textures", 0, 0);
            let (updated, images) = texture::optimize(bytes, limit)?;
            report.resized_images = images;
            report.bytes_out = updated.len();
            updated
        } else {
            bytes
        };
        report.motion_checks = history;
        notify("done", report.triangles_in, report.triangles_out);
        report.duration_ms = start.elapsed().as_secs_f64() * 1000.;
        return Ok((bytes, report));
    }
}

fn attempt(
    input: &[u8],
    params: Config,
    extra: &[(usize, f32)],
    pins: Option<&Pins>,
    notify: &mut dyn FnMut(&'static str, usize, usize),
) -> Result<(Vec<u8>, Report)> {
    ensure!(
        params.ratio > 0.
            && params.ratio <= 1.
            && (0.0..=100.).contains(&params.error)
            && (0.0..=100.).contains(&params.max_silhouette)
            && (0.0..=100.).contains(&params.motion_error)
            && matches!(params.motion_subdivisions, 2 | 4 | 8 | 16)
            && (0.0..=params.error).contains(&params.seam_gap)
            && (1..=6).contains(&params.seam_rounds)
            && (0.0..=180.).contains(&params.max_normal)
            && (2..=64).contains(&params.frames)
            && (64..=2048).contains(&params.resolution)
            && params.uv_seam.is_none_or(|v| (0.0..=1024.).contains(&v))
            && params.min_faces >= 1,
        "Parámetros de optimización de escena fuera de rango"
    );
    let start = Instant::now();
    let (doc, bin) = split(input)?;
    ensure!(
        !params.auto || params.strategy == Strategy::Adaptive,
        "--auto requires --strategy adaptive"
    );
    if let Some(focus) = params.focus {
        focus.validate(&doc, params.strategy)?;
    }
    if let Some(p) = pins {
        ensure!(
            params.seam_gap == 0.,
            "No se puede coser una superficie con referencias externas"
        );
        ensure!(
            !p.indices.is_empty()
                && p.mesh < list(&doc["meshes"]).len()
                && p.primitive < list(&doc["meshes"][p.mesh]["primitives"]).len(),
            "La superficie o la lista de anclajes no es válida"
        );
    }
    let motion = Motion::read(&doc, bin, params.frames, extra)?;
    let mut output = Pack::new(&doc)?;
    let mut changes = Vec::new();
    let mut moved = None;
    let total_parts = list(&doc["meshes"])
        .iter()
        .map(|m| list(&m["primitives"]).len())
        .sum();
    for (mi, m) in list(&doc["meshes"]).iter().enumerate() {
        let prims = list(&m["primitives"]);
        for pi in 0..prims.len() {
            notify("surface", changes.len() + 1, total_parts);
            let mut part = Part::read(&doc, bin, mi, pi)
                .with_context(|| format!("Malla {mi}, superficie {pi}"))?;
            if let Some(f) = params.focus.filter(|f| f.mesh == mi && f.primitive == pi) {
                ensure!(
                    part.indices.contains(&f.vertex),
                    "Focus vertex is not used by this primitive"
                );
            }
            let single = list(&doc["meshes"]).len() == 1 && prims.len() == 1;
            let flat_normals = if params.rebuild_flat
                && pins.is_none()
                && params.strategy == Strategy::Adaptive
                && prims.len() == 1
                && flat::eligible(&part)?
                && (single || flat::independent(&part))
            {
                part.attrs.remove("NORMAL")
            } else {
                None
            };
            let adjusted = if single {
                stitch::select(&mut part, &motion, &params)?
            } else {
                None
            };
            let mut plan = if let Some(plan) = adjusted {
                moved = Some(part.positions.clone());
                plan
            } else {
                let fixed = pins
                    .filter(|p| p.mesh == mi && p.primitive == pi)
                    .map_or(&[][..], |p| p.indices.as_slice());
                part.select(mi, pi, prims.len() > 1, &motion, &params, fixed)?
            };
            if let Some(data) = flat_normals {
                part.attrs.insert("NORMAL".to_string(), data);
                if plan.record.triangles_out < plan.record.triangles_in
                    && !flat::compact(&part, &mut plan)?
                {
                    // Una malla indexada puede crecer al separar sus esquinas.
                    // En ese caso mantenemos su representación de partida.
                    moved = None;
                    part = Part::read(&doc, bin, mi, pi)?;
                    plan = part.select(
                        mi,
                        pi,
                        false,
                        &motion,
                        &Config {
                            ratio: 1.,
                            ..params
                        },
                        &[],
                    )?;
                }
            }
            part.write(&mut output, &plan)?;
            if params.smooth_missing
                && pins.is_none()
                && let Some(data) = shading::transfer(&part, &plan)
            {
                let accessor = output.set(None, data)?;
                output.doc["meshes"][mi]["primitives"][pi]["attributes"]["NORMAL"] =
                    serde_json::json!(accessor);
                plan.record.generated_normals = true;
            }
            changes.push(plan);
        }
    }
    ensure!(!changes.is_empty(), "El fichero no contiene geometría");
    let reduced = changes
        .iter()
        .any(|c| c.record.triangles_out < c.record.triangles_in);
    let pruned_accessors = if reduced { output.prune_unused()? } else { 0 };
    let bytes = if reduced {
        output.finish(&doc, bin)?
    } else {
        input.to_vec()
    };
    notify("verify", 0, 0);
    let (reopened, buffer) = split(&bytes)?;
    check_scene(&doc, bin, &reopened, buffer)?;
    for plan in &changes {
        let mi = plan.record.mesh;
        let pi = plan.record.primitive;
        let mut before = Part::read(&doc, bin, mi, pi)?;
        let footprint = params
            .preserve_footprint
            .then(|| footprint::outline(&quality::surface(&before.positions, &before.indices)));
        if let Some(p) = moved.take() {
            stitch::set_positions(&mut before, p);
        }
        let mut after = Part::read(&reopened, buffer, mi, pi)?;
        if plan.record.generated_normals {
            let (_, actual) = after.attrs.remove("NORMAL").context("Atributo omitido")?;
            ensure!(
                shading::transfer(&before, plan).is_some_and(|expected| expected == actual),
                "Las normales transferidas no coinciden con el original"
            );
        }
        if let Some(outline) = footprint {
            ensure!(
                outline == footprint::outline(&quality::surface(&after.positions, &after.indices)),
                "Ha cambiado la envolvente XZ"
            );
        }
        before.verify(&after, plan)?;
    }
    let parts = changes.into_iter().map(|p| p.record).collect::<Vec<_>>();
    let report = Report {
        config: params,
        triangles_in: parts.iter().map(|r| r.triangles_in).sum(),
        triangles_out: parts.iter().map(|r| r.triangles_out).sum(),
        vertices_in: parts.iter().map(|r| r.vertices_in).sum(),
        vertices_out: parts.iter().map(|r| r.vertices_out).sum(),
        targets: parts.iter().map(|r| r.targets).sum(),
        bytes_in: input.len(),
        bytes_out: bytes.len(),
        pruned_accessors,
        resized_images: Vec::new(),
        meshes: list(&doc["meshes"]).len(),
        nodes: list(&doc["nodes"]).len(),
        skins: motion.skins,
        bones: motion.bones,
        materials: list(&doc["materials"]).len(),
        images: list(&doc["images"]).len(),
        animation_channels: motion.clips.iter().map(|a| a.channels).sum(),
        clips: motion.clips,
        pose_count: motion.frames.len(),
        motion_checks: Vec::new(),
        verified: true,
        parts,
        duration_ms: start.elapsed().as_secs_f64() * 1000.,
    };
    Ok((bytes, report))
}
fn save(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?
    }
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .with_context(|| format!("Elige otra ruta para {}", path.display()))?;
    f.write_all(data)?;
    f.flush()?;
    Ok(())
}
pub fn run(
    input: &Path,
    output: &Path,
    report: Option<&Path>,
    pins: Option<&Path>,
    params: Config,
) -> Result<()> {
    ensure!(
        !output.try_exists()?,
        "La salida ya existe. Usa una carpeta nueva para conservar los originales."
    );
    if let Some(path) = report {
        ensure!(
            path != output && !path.try_exists()?,
            "El informe necesita una ruta nueva"
        )
    }
    let pins: Option<Pins> = pins
        .map(fs::read)
        .transpose()?
        .as_deref()
        .map(serde_json::from_slice)
        .transpose()?;
    let (data, summary) = optimize_pinned(&fs::read(input)?, params, pins.as_ref())?;
    save(output, &data)?;
    let json = serde_json::to_string_pretty(&summary)?;
    if let Some(path) = report {
        save(path, json.as_bytes())?;
        println!(
            "{} → {} triángulos · {} clips · {} formas · {:.0} ms",
            summary.triangles_in,
            summary.triangles_out,
            summary.clips.len(),
            summary.targets,
            summary.duration_ms
        )
    } else {
        println!("{json}")
    }
    Ok(())
}

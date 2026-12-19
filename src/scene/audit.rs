//! Auditoría independiente del orden de las contracciones. Se vuelven a
//! deformar los dos GLB y se mide la distancia a la superficie en cada
//! instante de clave. No se asigna un vértice a su homólogo en reposo.
use super::Instant;
use super::{
    check_scene,
    format::{list, split},
    pose::Motion,
    quality::surface,
    save,
    simplify::Part,
};
use crate::{
    mesh::{Mesh, centroid},
    spatial::{Bvh, closest},
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{collections::HashMap, fs, path::Path};

#[derive(Serialize, Debug, Default)]
struct Peak {
    clip: Option<usize>,
    seconds: f32,
    error_pct: f64,
    mesh: usize,
    primitive: usize,
    skin: usize,
    reverse: bool,
}
#[derive(Serialize, Default, Debug)]
pub struct Audit {
    pub frames: usize,
    pub clips: usize,
    pub points: u64,
    /// Muestras de distancia cero porque conservan su posición, huesos y pesos.
    pub exact_points: u64,
    pub pairs: usize,
    pub max_pct: f64,
    pub threshold: f64,
    pub exceeded: usize,
    pub midpoints: bool,
    pub subdivisions: u8,
    pub duration_ms: f64,
    peaks: Vec<Peak>,
}

impl Audit {
    pub(super) fn violations(&self) -> impl Iterator<Item = (usize, f32)> + '_ {
        self.peaks
            .iter()
            .filter(|p| p.error_pct > self.threshold)
            .filter_map(|p| p.clip.map(|ci| (ci, p.seconds)))
    }
}

// Los dos archivos ya tienen la misma jerarquía, matrices de enlace y clips.
// Si la fila que interviene en la deformación es la misma, la posición animada
// es idéntica en cada pose. La equivalencia vale solo para el mismo skin.
fn correspondence(a: &Part, b: &Part) -> Result<(Vec<u32>, Vec<u32>)> {
    let mut ids = HashMap::new();
    let mut map = |part: &Part| -> Result<Vec<u32>> {
        let skin = part.skin.as_ref().context("Superficie sin esqueleto")?;
        Ok(part
            .positions
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let key = (
                    p.map(f32::to_bits),
                    skin.joint[i],
                    skin.weight[i].map(f32::to_bits),
                );
                let id = ids.len() as u32;
                *ids.entry(key).or_insert(id)
            })
            .collect())
    };
    Ok((map(a)?, map(b)?))
}

/// Un triángulo cualquiera de destino da una cota superior para un punto.
/// Si basta para saber que el punto no es el peor, evitamos buscar de nuevo.
/// Si no basta, calculamos su vecino más próximo en la BVH de esa pose.
struct Probes {
    vertices: Vec<u32>,
    faces: Vec<usize>,
    exact: usize,
    face_cache: Vec<usize>,
    last_worst: usize,
    ready: bool,
}
impl Probes {
    fn new(m: &Mesh, own: &[u32], other: &Mesh, peer: &[u32]) -> Self {
        let mut common = vec![false; own.len() + peer.len()];
        let mut shared_faces = std::collections::HashSet::with_capacity(other.f.len());
        for &face in &other.f {
            let key = face.map(|v| peer[v as usize]);
            for id in key {
                common[id as usize] = true;
            }
            shared_faces.insert(key);
        }
        let mut used = vec![false; m.p.len()];
        for &idx in m.f.iter().flatten() {
            used[idx as usize] = true;
        }
        let all = used.iter().filter(|&&u| u).count() + m.f.len();
        let vertices = used
            .iter()
            .enumerate()
            .filter(|(i, used)| **used && !common[own[*i] as usize])
            .map(|(i, _)| i as u32)
            .collect::<Vec<_>>();
        // Solo descartamos centroides si el orden de suma también coincide.
        let faces =
            m.f.iter()
                .enumerate()
                .filter_map(|(i, &f)| {
                    (!shared_faces.contains(&f.map(|v| own[v as usize]))).then_some(i)
                })
                .collect::<Vec<_>>();
        let count = vertices.len() + faces.len();
        Self {
            vertices,
            faces,
            exact: all - count,
            face_cache: vec![0; count],
            last_worst: 0,
            ready: false,
        }
    }
    fn maximum(&mut self, src: &Mesh, dst: &Mesh, tree: &Bvh) -> Result<f64> {
        if self.face_cache.is_empty() {
            return Ok(0.);
        }
        let mut max = 0.;
        let previous = self.last_worst;
        let n = self.vertices.len();
        for index in
            std::iter::once(previous).chain((0..self.face_cache.len()).filter(|&i| i != previous))
        {
            let p = if index < n {
                src.p[self.vertices[index] as usize]
            } else {
                centroid(src.tri(self.faces[index - n]))
            };
            if self.ready {
                let (q, _) = closest(p, dst.tri(self.face_cache[index]));
                if q.distance_squared(p) <= max {
                    continue;
                }
            }
            let hit = tree
                .filtered(dst, p, |_| true)
                .context("Superficie deformada sin vecinos finitos")?;
            self.face_cache[index] = hit.face;
            if hit.d2 > max {
                max = hit.d2;
                self.last_worst = index;
            }
        }
        self.ready = true;
        Ok(max.sqrt())
    }
}

pub(super) fn sampled(
    a: &[u8],
    b: &[u8],
    threshold: f64,
    subdivisions: u8,
    notify: &mut dyn FnMut(&'static str, usize, usize),
) -> Result<Audit> {
    let start = Instant::now();
    ensure!(
        (0.0..=100.0).contains(&threshold),
        "Margen de movimiento fuera de rango"
    );
    let (doc, bin) = split(a)?;
    let (other, raw) = split(b)?;
    check_scene(&doc, bin, &other, raw)?;
    let motion = Motion::all_keys(&doc, bin, subdivisions)?;
    let total = motion
        .mesh_skins
        .iter()
        .map(|(&mi, skins)| list(&doc["meshes"][mi]["primitives"]).len() * skins.len())
        .sum::<usize>()
        * motion.frames.len();
    let stride = total.div_ceil(96).max(1);
    notify("poses", 0, total);
    ensure!(
        !motion.frames.is_empty(),
        "El fichero no tiene vinculación a huesos"
    );
    let mut result = Audit {
        frames: motion.frames.len(),
        clips: motion.clips.len(),
        threshold,
        midpoints: subdivisions > 1,
        subdivisions,
        ..Audit::default()
    };
    let mut peaks: Vec<_> = motion
        .frames
        .iter()
        .map(|frame| Peak {
            clip: frame.clip,
            seconds: frame.seconds,
            ..Peak::default()
        })
        .collect();
    for (&mi, skins) in &motion.mesh_skins {
        for pi in 0..list(&doc["meshes"][mi]["primitives"]).len() {
            let src = Part::read(&doc, bin, mi, pi)?;
            let dst = Part::read(&other, raw, mi, pi)?;
            let sw = src.skin.as_ref().context("Faltan pesos de origen")?;
            let dw = dst.skin.as_ref().context("Faltan pesos de destino")?;
            let mut x = surface(&src.positions, &src.indices);
            let mut y = surface(&dst.positions, &dst.indices);
            let mut tree_x = Bvh::new(&x);
            let mut tree_y = Bvh::new(&y);
            let (own, peer) = correspondence(&src, &dst)?;
            let mut forward = Probes::new(&x, &own, &y, &peer);
            let mut backward = Probes::new(&y, &peer, &x, &own);
            let exact = (forward.exact + backward.exact) as u64;
            for &skin in skins {
                for (frame, peak) in motion.frames.iter().zip(&mut peaks) {
                    let matrices = &frame.palette[skin];
                    x.p = sw.pose(&src.positions, matrices)?;
                    y.p = dw.pose(&dst.positions, matrices)?;
                    if !backward.face_cache.is_empty() {
                        tree_x.refit(&x);
                    }
                    if !forward.face_cache.is_empty() {
                        tree_y.refit(&y);
                    }
                    let diag = x.bounds().diag().max(1e-12);
                    let f = forward.maximum(&x, &y, &tree_y)?;
                    let g = backward.maximum(&y, &x, &tree_x)?;
                    let value = f.max(g) / diag * 100.;
                    ensure!(value.is_finite(), "Error de pose no finito");
                    if value > peak.error_pct {
                        peak.error_pct = value;
                        peak.mesh = mi;
                        peak.primitive = pi;
                        peak.skin = skin;
                        peak.reverse = g > f;
                    }
                    result.exact_points += exact;
                    result.points +=
                        (forward.face_cache.len() + backward.face_cache.len()) as u64 + exact;
                    result.pairs += 1;
                    if result.pairs.is_multiple_of(stride) || result.pairs == total {
                        notify("poses", result.pairs, total);
                    }
                }
            }
        }
    }
    ensure!(result.points > 0, "Sin superficies vinculadas");
    peaks.sort_by(|a, b| b.error_pct.total_cmp(&a.error_pct));
    result.max_pct = peaks[0].error_pct;
    result.exceeded = peaks.iter().filter(|p| p.error_pct > threshold).count();
    let mut retained = std::collections::BTreeSet::new();
    peaks.retain(|p| retained.insert(p.clip) || p.error_pct > threshold);
    result.peaks = peaks;
    result.duration_ms = start.elapsed().as_secs_f64() * 1000.;
    Ok(result)
}
pub fn run(
    original: &Path,
    candidate: &Path,
    report: &Path,
    threshold: f64,
    subdivisions: u8,
) -> Result<()> {
    ensure!(!report.try_exists()?, "El informe de poses ya existe");
    let data = sampled(
        &fs::read(original)?,
        &fs::read(candidate)?,
        threshold,
        subdivisions,
        &mut |_, _, _| {},
    )?;
    save(report, &serde_json::to_vec_pretty(&data)?)?;
    println!(
        "{} poses · {:.5}% máximo · {} fuera del margen",
        data.frames, data.max_pct, data.exceeded
    );
    Ok(())
}

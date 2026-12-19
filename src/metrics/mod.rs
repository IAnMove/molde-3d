mod bound;
pub(crate) mod silhouette;
use crate::tangent::Tangents;
use crate::{
    analysis::{Analysis, Graph, Topology},
    mesh::*,
    samples::Rng,
    spatial::Bvh,
};
use anyhow::{Result, ensure};
pub use bound::{Bound, Verdict, Witness, verify};
use rayon::prelude::*;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Protocol {
    pub samples: usize,
    pub seed: u64,
    pub resolution: usize,
    pub bound_cells: usize,
}
impl Default for Protocol {
    fn default() -> Self {
        Self {
            samples: 12000,
            seed: 99473,
            resolution: 256,
            bound_cells: 0,
        }
    }
}
impl Protocol {
    pub fn validate(self) -> Result<()> {
        ensure!(
            (32..=10_000_000).contains(&self.samples),
            "Muestras por sentido fuera del intervalo 32–10000000"
        );
        ensure!(
            (32..=4096).contains(&self.resolution),
            "Resolución fuera del intervalo 32–4096"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Scores {
    pub hausdorff: f64,
    pub hausdorff_pct: f64,
    pub original_to_result: f64,
    pub result_to_original: f64,
    pub chamfer: f64,
    pub chamfer_pct: f64,
    pub normal_deg: f64,
    pub normal_p95_deg: f64,
    /// Diferencia angular de la normal interpolada, incluidos mapas si existen.
    pub shading_normal_deg: f64,
    /// MAE en RGB sRGB sin iluminar. Se excluye alfa.
    pub albedo_mae_pct: Option<f64>,
    pub silhouette_loss_pct: f64,
    pub silhouette_per_view_pct: Vec<f64>,
    pub volume_change_pct: Option<f64>,
    pub envelope: Bound,
    pub topology_compatible: bool,
    pub observed_within_tolerance: bool,
}
#[derive(Clone, Debug)]
pub struct Heat {
    /// Distancias por vértice y pico interior por cara, en unidades originales.
    pub vertices: Vec<f32>,
    pub centers: Vec<f32>,
}
#[derive(Clone, Debug)]
pub struct Evaluation {
    pub planes: Vec<usize>,
    pub topology: Topology,
    pub scores: Scores,
    pub source_heat: Heat,
    pub result_heat: Heat,
}

struct Directed {
    // Índice en la malla opuesta. Solo se conserva si hay una segunda
    // pasada de verificación continua sobre las dos mismas mallas.
    opposite: Vec<usize>,
    location: Witness,
    shading_angle: f64,
    maximum: f64,
    mean: f64,
    angles: Vec<f64>,
    albedo: Option<f64>,
    heat: Heat,
}

fn color(m: &Mesh, face: usize, bary: glam::DVec3) -> glam::DVec3 {
    let s = &m.surface[face];
    let mat = &m.materials[s.mat as usize];
    let pixel = if let (Some(t), Some([a, b, c])) = (&mat.albedo, s.uv) {
        t.sample(a * bary.x as f32 + b * bary.y as f32 + c * bary.z as f32)
    } else {
        [255; 4]
    };
    glam::DVec3::from_array(std::array::from_fn(|i| {
        let c = pixel[i] as f64 / 255.;
        let linear = if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        };
        let linear = (linear * mat.base[i] as f64).clamp(0., 1.);
        if linear < 0.0031308 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1. / 2.4) - 0.055
        }
    }))
}

/// Inversión de la CDF de áreas con estratos de masa uniforme, independiente de la valencia.
pub fn samples(m: &Mesh, count: usize, seed: u64) -> Vec<(usize, glam::DVec3)> {
    let mut total = 0.;
    let cdf: Vec<_> = (0..m.f.len())
        .map(|i| {
            total += m.area(i);
            total
        })
        .collect();
    let mut rng = Rng(seed);
    let mut f = 0;
    (0..count)
        .map(|k| {
            let x = total * ((k as f64 + rng.random()) / count as f64);
            while f + 1 < cdf.len() && x > cdf[f] {
                f += 1;
            }
            let [a, b, c] = m.tri(f);
            let s = rng.random().sqrt();
            let t = rng.random();
            (f, a * (1. - s) + b * s * (1. - t) + c * s * t)
        })
        .collect()
}

fn directed(
    m: &Mesh,
    t: &Mesh,
    index: &Bvh,
    protocol: Protocol,
    from: &Tangents,
    to: &Tangents,
    reverse: bool,
) -> Directed {
    let vertices: Vec<_> =
        m.p.par_iter()
            .map(|&p| index.nearest(t, p).d2.sqrt())
            .collect();
    let queries = (0..m.f.len())
        .into_par_iter()
        .map(|i| index.nearest(t, centroid(m.tri(i))));
    let (mut centers, opposite): (Vec<f64>, Vec<usize>) = if protocol.bound_cells == 0 {
        (queries.map(|h| h.d2.sqrt()).collect(), Vec::new())
    } else {
        queries.map(|h| (h.d2.sqrt(), h.face)).unzip()
    };
    let colored = m.textured() || t.textured() || m.materials.len() > 1 || t.materials.len() > 1;
    let probes = samples(m, protocol.samples, protocol.seed);
    let measurements: Vec<_> = probes
        .par_iter()
        .map(|&(i, p)| {
            let h = index.nearest(t, p);
            let n = m.normal(i).dot(t.normal(h.face)).clamp(-1., 1.);
            let (_, bary) = crate::spatial::closest(p, m.tri(i));
            let shading = from
                .shading(m, i, bary)
                .dot(to.shading(t, h.face, h.bary))
                .clamp(-1., 1.);
            let delta = if colored {
                (color(m, i, bary) - color(t, h.face, h.bary))
                    .abs()
                    .element_sum()
                    / 3.
            } else {
                0.
            };
            (
                h.d2.sqrt(),
                n.acos().to_degrees(),
                delta,
                shading.acos().to_degrees(),
            )
        })
        .collect();
    let (mut face, mut point) = (0, centroid(m.tri(0)));
    let mut maximum = centers[0];
    for (i, &d) in centers.iter().enumerate() {
        if d > maximum {
            maximum = d;
            face = i;
            point = centroid(m.tri(i));
        }
    }
    for (&(i, p), &(d, ..)) in probes.iter().zip(&measurements) {
        centers[i] = centers[i].max(d);
        if d > maximum {
            maximum = d;
            face = i;
            point = p;
        }
    }
    if let Some((id, &d)) = vertices
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        && d > maximum
    {
        maximum = d;
        point = m.p[id];
        face =
            m.f.iter()
                .position(|f| f.contains(&(id as u32)))
                .expect("vértice referenciado");
    }
    let location = Witness::new(reverse, face, point, index.nearest(t, point), m);
    let mean = measurements.iter().map(|x| x.0).sum::<f64>() / protocol.samples as f64;
    let albedo = colored
        .then(|| 100. * measurements.iter().map(|x| x.2).sum::<f64>() / protocol.samples as f64);
    let shading_angle = measurements.iter().map(|x| x.3).sum::<f64>() / protocol.samples as f64;
    let angles = measurements.into_iter().map(|x| x.1).collect();
    Directed {
        opposite,
        location,
        maximum,
        mean,
        angles,
        albedo,
        shading_angle,
        heat: Heat {
            vertices: vertices.into_iter().map(|d| d as f32).collect(),
            centers: centers.into_iter().map(|d| d as f32).collect(),
        },
    }
}

pub fn evaluate(
    source: &Mesh,
    analysis: &Analysis,
    result: &Mesh,
    limit: f64,
    protocol: Protocol,
) -> Result<Evaluation> {
    protocol.validate()?;
    ensure!(limit.is_finite() && limit >= 0., "Tolerancia inválida");
    let index = Bvh::new(result);
    let (a, b) = rayon::join(|| Tangents::new(source), || Tangents::new(result));
    let ((mut fwd, mut rev), ((topology, planes), views)) = rayon::join(
        || {
            rayon::join(
                || directed(source, result, &index, protocol, &a, &b, false),
                || directed(result, source, &analysis.bvh, protocol, &b, &a, true),
            )
        },
        || {
            rayon::join(
                || {
                    let g = Graph::build(result);
                    let planes =
                        crate::analysis::detect(result, &g, &crate::fit::detect(result, &g).curved)
                            .0;
                    (g.inspect(result, &index), planes)
                },
                || silhouette::losses(source, result, protocol.resolution),
            )
        },
    );
    ensure!(
        !views.is_empty(),
        "No se pudo rasterizar ninguna silueta. Aumenta la resolución."
    );
    let mut envelope = bound::verify_cached(
        (source, &analysis.bvh, &fwd.opposite),
        (result, &index, &rev.opposite),
        limit,
        protocol.bound_cells,
        fwd.maximum.max(rev.maximum),
    );
    let hausdorff = envelope.witness;
    if let Some(location) = envelope.location {
        let direction = if location.reverse { &mut rev } else { &mut fwd };
        direction.heat.centers[location.face] = hausdorff as f32;
        direction.maximum = hausdorff;
    } else {
        envelope.location = Some(if fwd.maximum >= rev.maximum {
            fwd.location
        } else {
            rev.location
        });
    }
    let chamfer = (fwd.mean + rev.mean) * 0.5;
    fwd.angles.extend(rev.angles);
    let normal_deg = fwd.angles.iter().sum::<f64>() / fwd.angles.len() as f64;
    let quantile = (fwd.angles.len() * 95).div_ceil(100) - 1;
    let normal_p95_deg = *fwd
        .angles
        .select_nth_unstable_by(quantile, f64::total_cmp)
        .1;
    let volume_change_pct = analysis
        .topology
        .volume
        .zip(topology.volume)
        .filter(|(v, _)| *v > 0.)
        .map(|(a, b)| 100. * (b - a) / a);
    let scale = 100. / source.bounds().diag();
    let scores = Scores {
        hausdorff,
        hausdorff_pct: hausdorff * scale,
        original_to_result: fwd.maximum,
        result_to_original: rev.maximum,
        chamfer,
        chamfer_pct: chamfer * scale,
        normal_deg,
        normal_p95_deg,
        shading_normal_deg: 0.5 * (fwd.shading_angle + rev.shading_angle),
        albedo_mae_pct: fwd.albedo.zip(rev.albedo).map(|(x, y)| (x + y) * 0.5),
        silhouette_loss_pct: views.iter().sum::<f64>() / views.len() as f64,
        silhouette_per_view_pct: views,
        volume_change_pct,
        envelope,
        topology_compatible: analysis.topology.compatible(&topology),
        observed_within_tolerance: hausdorff <= limit,
    };
    Ok(Evaluation {
        topology,
        planes,
        scores,
        source_heat: fwd.heat,
        result_heat: rev.heat,
    })
}

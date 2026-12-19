//! Ajuste geométrico por normales. Se fija la correspondencia durante
//! un paso y se vuelve a proyectar al empezar el siguiente.
use super::{Params, Steps, guard::Contours, transfer};
use crate::{
    analysis::{Analysis, Graph},
    mesh::*,
    metrics::{self, Verdict},
    spatial::Bvh,
};
use glam::DVec3;
use rayon::prelude::*;

#[derive(Clone, Copy, Default)]
struct Term {
    rhs: DVec3,
    mass: f64,
}

#[derive(Clone, Copy, Default)]
struct Target {
    sum: DVec3,
    weight: f64,
    peak: f64,
    offset: [DVec3; 3],
    scale: [f64; 3],
}

impl Target {
    fn add(&mut self, n: DVec3, other: DVec3, residual: DVec3, bary: DVec3) {
        self.peak = self.peak.max(residual.length());
        let dot = n.dot(other);
        // Evitar que el reverso de una lámina próxima domine la media
        // y dar más peso a correspondencias de orientación coherente.
        if dot <= 0.0 {
            return;
        }
        let w = dot / ((n - other).length_squared() + 0.01).sqrt();
        self.sum += other * w;
        self.weight += w;
        for i in 0..3 {
            self.offset[i] += residual * bary[i];
            self.scale[i] += bary[i];
        }
    }
}

/// Si h_i es la función baricéntrica de la esquina i, la derivada de la
/// normal unitaria al mover el vértice una distancia vectorial s es
/// -grad(h_i) * (n · s). La suma ponderada permite resolver en paralelo
/// por cara y acumular en un orden fijo incluso con varios hilos.
fn gradients([x, y, z]: Points, n: DVec3, area2: f64) -> [DVec3; 3] {
    [z - y, x - z, y - x].map(|v| n.cross(v) / area2)
}

fn update(
    src: &Mesh,
    a: &Analysis,
    seed: &Mesh,
    current: &mut Mesh,
    probes: &[(usize, DVec3)],
    local: &[f64],
    weights: (f64, f64),
) {
    let (limit, anchor) = weights;
    let index = Bvh::new(current);
    let mut faces = vec![Target::default(); current.f.len()];
    let (to_low, to_high) = rayon::join(
        || {
            probes
                .par_iter()
                .map(|&(_, q)| index.nearest(current, q))
                .collect::<Vec<_>>()
        },
        || {
            metrics::samples(current, probes.len(), 219071)
                .into_par_iter()
                .map(|(i, q)| {
                    let hit = a.bvh.nearest(src, q);
                    let weights = crate::spatial::closest(q, current.tri(i)).1;
                    (i, hit.face, hit.point - q, weights)
                })
                .collect::<Vec<_>>()
        },
    );
    let norms: Vec<_> = (0..current.f.len()).map(|i| current.normal(i)).collect();
    for (&(j, q), h) in probes.iter().zip(to_low) {
        faces[h.face].add(norms[h.face], a.graph.normals[j], q - h.point, h.bary);
    }
    for (i, j, r, b) in to_high {
        faces[i].add(norms[i], a.graph.normals[j], r, b);
    }

    let mut fit = vec![Term::default(); current.p.len()];
    let mut freeze = vec![false; current.p.len()];
    for (i, face) in faces.iter().enumerate() {
        let ids = current.f[i].map(|x| x as usize);
        if face.peak > limit * 0.78 {
            for id in ids {
                freeze[id] = true;
            }
        }
        let n = norms[i];
        let tri = current.tri(i);
        let area2 = cross(tri).length();
        if face.weight == 0. || area2 <= 0. {
            continue;
        }
        let grad = gradients(tri, n, area2);
        for (k, v) in ids.into_iter().enumerate() {
            let g = grad[k];
            let t = &mut fit[v];
            let fixed = anchor / area2;
            t.rhs += n * (fixed * n.dot(face.offset[k]) - g.dot(face.sum));
            t.mass += g.length_squared() * face.weight + fixed * face.scale[k];
        }
    }
    for (i, t) in fit.into_iter().enumerate() {
        let x = seed.p[i];
        if freeze[i] || t.mass <= 0. {
            continue;
        }
        let max_move = (0.18 * limit).min(0.10 * local[i]);
        let step = (t.rhs / t.mass * 0.56).clamp_length_max(0.45 * max_move);
        current.p[i] = x + (current.p[i] - x + step).clamp_length_max(max_move);
    }
}

/// Evalúa las dos superficies con muestras ajenas al ajuste y al informe.
/// La media de distancias limita movimientos que alinean normales y
/// simultáneamente esconden pequeñas desviaciones de posición.
fn quality(src: &Mesh, a: &Analysis, low: &Mesh, index: &Bvh) -> (f64, f64) {
    let count = (low.f.len() * 5).clamp(8192, 72000);
    let direction = |m: &Mesh, t: &Mesh, tree: &Bvh, seed: u64| {
        let measures: Vec<_> = metrics::samples(m, count, seed)
            .into_par_iter()
            .map(|(i, x)| {
                let h = tree.nearest(t, x);
                (
                    m.normal(i).dot(t.normal(h.face)).clamp(-1., 1.).acos(),
                    h.d2.sqrt(),
                )
            })
            .collect();
        measures
            .into_iter()
            .fold((0., 0.), |(n, d), (a, b)| (n + a, d + b))
    };
    let (n, d) = direction(src, low, index, 133819);
    let (k, r) = direction(low, src, &a.bvh, 537517);
    ((n + k) / (2 * count) as f64, (d + r) / (2 * count) as f64)
}

/// Recorre los abanicos completos. Una propuesta puede revelar una parte
/// oculta de la malla, por eso se mantiene el número de capas por píxel.
fn screen(src: &Mesh, seed: &Mesh, current: &mut Mesh) -> Contours {
    let graph = Graph::build(seed);
    let mut views = Contours::new(src, seed, 1.);
    let proposed = std::mem::replace(&mut current.p, seed.p.clone());
    for (v, target) in proposed.into_iter().enumerate() {
        if current.p[v] == target {
            continue;
        }
        let fan = &graph.vertex_faces[v];
        let old = fan.iter().map(|&i| current.tri(i));
        let new = fan.iter().map(|&i| {
            current.f[i].map(|idx| {
                if idx as usize == v {
                    target
                } else {
                    current.p[idx as usize]
                }
            })
        });
        if views.accept(old, new) {
            current.p[v] = target;
        }
    }
    views
}

const ANCHOR: f64 = 14.;

pub(super) fn fit(src: &Mesh, a: &Analysis, seed: Mesh, p: Params, log: &mut Steps) -> Mesh {
    if !a.topology.clean()
        || a.topology.boundary_edges != 0
        || src.surface.iter().any(|s| s.mat != src.surface[0].mat)
        || seed.f.len() < 6
        || seed.f.len() > 80_000
        || p.tolerance_pct <= 0.
    {
        log.notes.push("Ajuste de normales omitido. Requiere una entrada cerrada, limpia y de un material, tolerancia positiva y una malla reducida de 6 a 80.000 caras.".into());
        return seed;
    }
    let mut base = seed.clone();
    for x in &mut base.p {
        *x = x.as_vec3().as_dvec3();
    }
    if (0..base.f.len()).any(|i| cross(base.tri(i)).length_squared() == 0.) {
        log.notes
            .push("La precisión del GLB impide ajustar las normales de esta malla.".into());
        return seed;
    }
    let Some(mut out) = adjust(src, a, &base, p, log, ANCHOR, true) else {
        return seed;
    };
    // La malla ha cambiado de posición. Las UV y las normales de destino
    // se vuelven a muestrear antes de crear el atlas opcional.
    transfer::transfer(src, a, &mut out, false);
    log.route.push_str(" · normales geométricas");
    out
}

fn adjust(
    src: &Mesh,
    a: &Analysis,
    seed: &Mesh,
    p: Params,
    log: &mut Steps,
    anchor: f64,
    filter: bool,
) -> Option<Mesh> {
    let limit = p.limit(src);
    let mut current = seed.clone();
    let mut local = vec![f64::INFINITY; seed.p.len()];
    for (j, &f) in seed.f.iter().enumerate() {
        let area2 = cross(seed.tri(j)).length();
        let mut altitude = f64::INFINITY;
        for [u, v] in edges(f) {
            let i = u as usize;
            altitude = altitude.min(area2 / seed.p[i].distance(seed.p[v as usize]));
        }
        for v in f {
            local[v as usize] = local[v as usize].min(altitude);
        }
    }
    let probes = metrics::samples(src, (seed.f.len() * 14).clamp(8192, 145000), 726747);
    for _ in 0..4 {
        update(src, a, seed, &mut current, &probes, &local, (limit, anchor));
    }
    // Redondear antes de medir. Una posición que cambia al escribir el
    // GLB puede hacer que se incumpla la tolerancia.
    for x in &mut current.p {
        *x = x.as_vec3().as_dvec3();
    }
    let views = filter.then(|| screen(src, seed, &mut current));
    let before_index = Bvh::new(seed);
    let mut restored = 0;
    for _ in 0..10 {
        let low = Bvh::new(&current);
        // Deshacer solo las caras conflictivas. Se vuelve a construir
        // el índice porque sus vecinas también cambian al restituirlas.
        let damaged: Vec<usize> = (0..current.f.len())
            .into_par_iter()
            .filter(|&i| {
                let tri = current.tri(i);
                let before = cross(seed.tri(i));
                let after = cross(tri);
                if after.dot(before) <= 0.5 * before.length_squared()
                    || after.normalize_or_zero().dot(before.normalize_or_zero()) < 0.94
                {
                    return true;
                }
                low.has_contact(&current, i)
            })
            .collect();
        if !damaged.is_empty() {
            let mut touched = false;
            for f in damaged {
                for v in current.f[f] {
                    let id = v as usize;
                    let old = seed.p[id].as_vec3().as_dvec3();
                    touched |= current.p[id] != old;
                    current.p[id] = old;
                }
                restored += 1;
            }
            if !touched {
                break;
            }
            continue;
        }
        let check = metrics::verify(src, &a.bvh, &current, &low, limit, 6000000, 0.);
        if check.verdict == Verdict::Within {
            if a.topology
                .compatible(&Graph::build(&current).inspect(&current, &low))
            {
                if let Some(v) = &views {
                    let change = v.final_change(&current);
                    if change > 0 {
                        log.notes.push(
                            "Se deshizo el ajuste de normales por empeorar el contorno de trabajo."
                                .into(),
                        );
                        return None;
                    }
                    let (old_n, old_d) = quality(src, a, seed, &before_index);
                    let (new_n, new_d) = quality(src, a, &current, &low);
                    if new_n >= old_n || new_d > 1.03 * old_d + limit * 1e-6 {
                        log.notes.push("Se conservó la malla anterior al comprobar las normales y la distancia media en muestras independientes.".into());
                        return None;
                    }
                    log.notes.push(format!("Ajuste en 16 vistas. Movimientos rechazados por silueta, {}. Variación de píxeles discordantes, {change:+}.",v.rejected));
                }
                log.notes.push(format!(
                    "Ajuste de normales verificado. Parches restituidos por precaución, {restored}."
                ));
                return Some(current);
            }
            break;
        }
        if check.verdict != Verdict::Exceeded {
            break;
        }
        let Some(w) = check.location else {
            break;
        };
        let face = if w.reverse {
            w.face
        } else {
            before_index.nearest(seed, DVec3::from_array(w.point)).face
        };
        let mut touched = false;
        for &v in &current.f[face] {
            let i = v as usize;
            let old = seed.p[i].as_vec3().as_dvec3();
            touched |= current.p[i] != old;
            current.p[i] = old;
        }
        if !touched {
            break;
        }
        restored += 1;
    }
    log.notes.push(format!(
        "Se descartó el ajuste de normales. Parches restituidos antes de la validación final, {restored}."
    ));
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        experiment::Source,
        metrics::Protocol,
        reconstruct::{Method, build},
    };
    use std::{env, fs, path::Path};
    #[test]
    fn normal_derivative_matches_finite_differences() {
        let tri = [DVec3::new(0.1, -0.1, 1.), DVec3::X, DVec3::Y];
        let n = cross(tri).normalize();
        let delta = DVec3::new(0.3, -0.9, 0.2);
        for (i, g) in gradients(tri, n, cross(tri).length())
            .into_iter()
            .enumerate()
        {
            let mut other = tri;
            other[i] += delta * 1e-6;
            let difference = (cross(other).normalize() - n) * 1e6;
            assert!(difference.distance(-g * n.dot(delta)) < 1e-6);
        }
    }

    #[test]
    #[ignore = "Necesita un modelo de referencia local"]
    fn measure_orientation() {
        let source = Source::file(Path::new(&env::var("MOLDE_MODEL").unwrap())).unwrap();
        let jobs = env::var("MOLDE_SEEDS").unwrap();
        let dir = env::var("MOLDE_AUDIT").unwrap();
        fs::create_dir_all(&dir).unwrap();
        let mut results = vec![];
        for job in jobs.split(',') {
            let mut fields = job.split('_');
            let method = match fields.next().unwrap() {
                "p" => Method::Polish,
                "c" => Method::Contour,
                "a" => Method::Prune,
                _ => Method::Peak,
            };
            let budget = fields.next().unwrap().parse().unwrap();
            let detail = fields.next().unwrap().parse::<f64>().unwrap() / 100.;
            let p = Params {
                budget,
                detail,
                ..Params::default()
            };
            let m = &source.mesh;
            let a = &source.analysis;
            let mut seed = build(m, a, method, p).unwrap().mesh;
            for x in &mut seed.p {
                *x = x.as_vec3().as_dvec3();
            }
            for alpha in [0., 1., 8., 24., ANCHOR] {
                let mut log = Steps::default();
                let candidate = if alpha == 0. {
                    seed.clone()
                } else {
                    adjust(m, a, &seed, p, &mut log, alpha, alpha == ANCHOR)
                        .unwrap_or_else(|| seed.clone())
                };
                let protocol = Protocol {
                    samples: 75321,
                    bound_cells: 6000000,
                    seed: 917075,
                    resolution: 768,
                };
                let eval = metrics::evaluate(m, a, &candidate, p.limit(m), protocol).unwrap();
                let sc = eval.scores;
                println!(
                    "{job} k={alpha:>4.0} {:>5} H={:.5}  C={:.5}  N={:.4}  S={:.4}  {:?} {:?}",
                    candidate.f.len(),
                    sc.hausdorff_pct,
                    sc.chamfer_pct,
                    sc.normal_deg,
                    sc.silhouette_loss_pct,
                    sc.envelope.verdict,
                    log.notes
                );
                results.push(serde_json::json!({"source":source.info.fingerprint,"job":job,"alpha":alpha,"protocol":protocol,"scores":sc,"topology":eval.topology,"notes":log.notes}));
                fs::write(
                    Path::new(&dir).join("normal.json"),
                    serde_json::to_string_pretty(&results).unwrap(),
                )
                .unwrap();
            }
        }
    }
}

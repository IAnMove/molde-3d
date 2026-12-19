//! Corrige desviaciones muy localizadas sin añadir vértices. Cada paso toca
//! el abanico completo de los vértices desplazados, incluyendo el dorso de las
//! láminas próximas en la prueba de colisión.
use super::*;

struct Loss {
    peak: f64,
    mean: f64,
}
impl Loss {
    fn score(&self) -> f64 {
        self.peak + 1.5 * self.mean
    }
}
/// Busca picos entre las sondas fijas. Si las tres esquinas caben en la
/// envolvente de una misma cara de la fuente, se puede omitir esa celda.
/// Se guardan coordenadas baricéntricas para seguir a esos testigos cuando
/// se desplazan los vértices. Este recorrido limitado no certifica el error.
fn inspect_triangle(
    s: &Surface<'_>,
    tri: Points,
    threshold: f64,
    steps: usize,
    cell: &mut Cell,
) -> Option<DVec3> {
    let mut work = Vec::with_capacity(steps.min(24));
    work.push(tri);
    let mut worst = threshold;
    let mut witness = None;
    for j in 0..steps {
        let Some(t) = work.get(j).copied() else {
            break;
        };
        let center = centroid(t);
        let hit = s.analysis.bvh.nearest(s.mesh, center);
        let target = s.mesh.tri(hit.face);
        if t.iter()
            .all(|&x| x.distance_squared(closest(x, target).0) <= threshold)
        {
            continue;
        }
        let (k, d2) = (0..3)
            .map(|k| (k, t[k].distance_squared(t[(k + 1) % 3])))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        let [a, b, c] = [t[k], t[(k + 1) % 3], t[(k + 2) % 3]];
        let mid = (a + b) * 0.5;
        let edge = s.analysis.bvh.nearest(s.mesh, mid);
        for (x, h) in [(center, hit), (mid, edge)] {
            if h.d2 > worst {
                worst = h.d2;
                witness = Some(closest(x, tri).1);
                cell.observe(x, h.point);
            }
        }
        if d2 > threshold * 0.008 && work.len() < steps {
            work.push([a, mid, c]);
            work.push([mid, b, c]);
        }
    }
    witness
}

fn loss(
    s: &Surface<'_>,
    m: &Mesh,
    ring: &[usize],
    samples: &[DVec3],
    probes_extra: &[Option<DVec3>],
    stop: f64,
) -> Option<Loss> {
    let patch: Vec<_> = ring.iter().map(|&i| m.tri(i)).collect();
    let mut peak = 0.0_f64;
    let mut sum = 0.;
    let mut count = 0;
    for &p in samples {
        let d2 = patch
            .iter()
            .map(|&t| closest(p, t).0.distance_squared(p))
            .fold(f64::INFINITY, f64::min);
        if d2 >= stop {
            return None;
        }
        peak = peak.max(d2);
        sum += d2;
        count += 1;
    }
    for (&tri, &id) in patch.iter().zip(ring) {
        let extra = probes_extra[id].map(|b| tri[0] * b.x + tri[1] * b.y + tri[2] * b.z);
        for p in probes(tri).into_iter().chain(tri).chain(extra) {
            let d2 = s.analysis.bvh.nearest(s.mesh, p).d2;
            if d2 >= stop {
                return None;
            }
            peak = peak.max(d2);
            sum += d2;
            count += 1;
        }
    }
    Some(Loss {
        peak,
        mean: sum / count as f64,
    })
}

fn sweep(s: &Surface<'_>, m: &mut Mesh, edge_weight: f64, threshold: f64) -> usize {
    let index = Bvh::new(m);
    let mut cells = s.assign(m, &index);
    let steps = (1_550_000 / m.f.len()).clamp(5, 384);
    let extras: Vec<_> = cells
        .par_iter_mut()
        .enumerate()
        .map(|(i, c)| {
            for x in m.tri(i) {
                c.observe(x, s.project(x));
            }
            if threshold > 0. {
                inspect_triangle(s, m.tri(i), threshold, steps, c)
            } else {
                None
            }
        })
        .collect();
    let order = order(&cells);
    let top = cells[order[0]].peak;
    if top <= s.mesh.bounds().diag().powi(2) * 1e-20 {
        return 0;
    }
    let graph = Graph::build(m);
    let mut changes = PatchSet::new(&index, m.f.len());
    let mut accepted = 0;
    let mut used = vec![false; m.p.len()];
    let max_edits = (m.f.len() / 160).clamp(5, 48);
    for i in order.into_iter().take(max_edits * 8) {
        if accepted >= max_edits || cells[i].peak < (0.24 * top).max(threshold) {
            break;
        }
        let ids = m.f[i].map(|v| v as usize);
        if ids.iter().any(|&v| used[v]) {
            continue;
        }
        let mut ring: Vec<_> = ids
            .iter()
            .flat_map(|&id| graph.vertex_faces[id].iter().copied())
            .collect();
        ring.sort_unstable();
        ring.dedup();
        if ring.len() > 40 || ring.iter().any(|&j| changes.touched[j]) {
            continue;
        }
        let samples: Vec<_> = ring
            .iter()
            .flat_map(|&q| cells[q].targets.iter().copied())
            .collect();
        let stride = samples.len().div_ceil(4800).max(1);
        let mut targets: Vec<_> = samples.into_iter().step_by(stride).collect();
        targets.push(cells[i].to);
        let faces: Vec<_> = ring.iter().map(|&id| m.f[id]).collect();
        if faces.iter().flatten().any(|&x| used[x as usize]) {
            continue;
        }
        let (_, bary) = closest(cells[i].from, m.tri(i));
        let residual = cells[i].to - cells[i].from;
        let old = ids.map(|id| m.p[id]);
        let cap = ids.map(|v| {
            let mut radius = f64::INFINITY;
            let mut angle = 0f64;
            for &fi in &graph.vertex_faces[v] {
                for (j, &idx) in m.f[fi].iter().enumerate() {
                    if idx as usize != v {
                        radius = radius.min(m.p[v].distance(m.p[idx as usize]));
                    } else {
                        angle = angle.max(graph.angles[fi][j] as f64);
                    }
                }
            }
            radius * 0.24 * (1. - 0.55 * (angle / 90.).min(1.) * edge_weight)
        });
        let Some(initial) = loss(s, m, &ring, &targets, &extras, f64::INFINITY) else {
            continue;
        };
        let mut best = initial.score() * 0.997;
        let mut chosen = None;
        let moves = [
            bary / bary.length_squared(),
            DVec3::ONE,
            DVec3::X,
            DVec3::Y,
            DVec3::Z,
        ];
        let n = if threshold > 0. { 5 } else { 2 };
        for weights in moves.into_iter().take(n) {
            let scales: &[f64] = if threshold > 0. {
                &[0.68, 0.44, 0.23, 0.11, 0.055]
            } else {
                &[0.48, 0.27, 0.12]
            };
            for &scale in scales {
                for j in 0..3 {
                    m.p[ids[j]] = old[j] + (residual * weights[j] * scale).clamp_length_max(cap[j]);
                }
                if !ring.iter().all(|&fi| {
                    let tri = m.tri(fi);
                    let n = cross(tri);
                    n.dot(graph.normals[fi]) > n.length() * 0.89
                        && n.length() > graph.areas[fi] * 0.85
                }) {
                    continue;
                }
                let Some(trial) = loss(s, m, &ring, &targets, &extras, initial.peak * 0.996) else {
                    continue;
                };
                if trial.mean < initial.mean * 1.12
                    && trial.score() < best
                    && changes.clear(m, &ring, &faces)
                {
                    chosen = Some(ids.map(|v| m.p[v]));
                    best = trial.score();
                }
            }
        }
        let final_points = chosen.unwrap_or(old);
        for j in 0..3 {
            m.p[ids[j]] = final_points[j];
        }
        if chosen.is_some() {
            for v in ids {
                used[v] = true;
            }
            changes.apply(m, &ring, &faces);
            accepted += 1;
        }
    }
    accepted
}

pub(super) fn optimize(s: &Surface<'_>, m: &mut Mesh, params: Params) -> usize {
    // No introducir cambios de material sin una correspondencia de borde.
    if s.mesh
        .surface
        .iter()
        .any(|x| x.mat != s.mesh.surface[0].mat)
    {
        return 0;
    }
    let mut total = 0;
    let mut last = m.p.clone();
    let limit = (params.limit(s.mesh) * 0.96).powi(2);
    for phase in 0..6 {
        if phase >= 3 && limit == 0. {
            break;
        }
        let n = sweep(s, m, params.edges, if phase >= 3 { limit } else { 0. });
        if n == 0 {
            if phase >= 3 {
                break;
            }
            continue;
        }
        if !s
            .analysis
            .topology
            .compatible(&Graph::build(m).inspect(m, &Bvh::new(m)))
        {
            m.p = last;
            break;
        }
        total += n;
        last.clone_from(&m.p);
    }
    total
}

/// Examina también el interior de las caras nuevas. El límite de pasos
/// impide que una sola propuesta absorba el presupuesto de toda la malla.
pub(super) fn worst(s: &Surface<'_>, patch: &[Points], stop: f64) -> f64 {
    let mut c = Cell::default();
    for &tri in patch {
        inspect_triangle(s, tri, stop * 0.5, 160, &mut c);
        if c.peak >= stop {
            break;
        }
    }
    c.peak
}

/// Intercambia una pareja de caras de una zona barata por otra en una violación
/// localizada. Se trabaja en una copia. Solo se adopta una propuesta si se logra
/// acotar ambos sentidos y la comprobación topológica completa sigue pasando.
pub(super) fn reassign(
    s: &Surface<'_>,
    m: &mut Mesh,
    params: Params,
    log: &mut Steps,
) -> Result<()> {
    if m.f.len() < 10
        || m.f.len() > params.budget
        || s.mesh
            .surface
            .iter()
            .any(|x| x.mat != s.mesh.surface[0].mat)
    {
        return Ok(());
    }
    // Margen para la conversión a f32 del GLB. El informe verifica de nuevo
    // con el protocolo que haya elegido el usuario.
    let tolerance = params.limit(s.mesh) * 0.9998;
    if tolerance <= 0. {
        return Ok(());
    }
    let cells = (s.mesh.f.len() * 2 + m.f.len() * 180).clamp(150_000, 3_000_000);
    let audit = |low: &Mesh| {
        metrics::verify(
            low,
            &Bvh::new(low),
            s.mesh,
            &s.analysis.bvh,
            tolerance,
            cells,
            0.,
        )
    };
    let mut status = audit(m);
    if status.verdict != metrics::Verdict::Exceeded {
        return Ok(());
    }
    let mut attempt = m.clone();
    let mut tried = 0;
    for round in 1..=6 {
        let Some(w) = status.location else {
            break;
        };
        // En esta llamada se recorrió la malla pequeña en primer lugar.
        let mut from = DVec3::from_array(w.point);
        let mut to = DVec3::from_array(w.nearest);
        if w.reverse {
            std::mem::swap(&mut from, &mut to);
        }
        let a = Analysis::new(&attempt);
        let target = Params {
            budget: attempt.f.len() - 2,
            ..params
        };
        let mut next = guard::reduce(&attempt, &a, target, &mut Steps::default(), false, None)?;
        tried += 1;
        if next.f.len() + 2 != m.f.len() || insert(s, &mut next, m.f.len(), Some((from, to))) != 1 {
            break;
        }
        if !s
            .analysis
            .topology
            .compatible(&Graph::build(&next).inspect(&next, &Bvh::new(&next)))
        {
            break;
        }
        let new_status = audit(&next);
        if new_status.verdict == metrics::Verdict::Within {
            *m = next;
            log.inserted += round;
            log.projected += round;
            log.notes.push(format!("Se alcanzó la tolerancia sin añadir caras. Se intercambiaron {} triángulos guiándose por los puntos fuera del límite.", 2*round));
            return Ok(());
        }
        if new_status.verdict != metrics::Verdict::Exceeded {
            break;
        }
        status = new_status;
        attempt = next;
    }
    log.notes.push(format!(
        "Se descartó la corrección por testigos al no verificar la tolerancia. Intentos realizados, {tried}."
    ));
    Ok(())
}

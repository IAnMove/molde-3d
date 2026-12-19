//! Poda con seguimiento de cobertura en ambos sentidos.
//! La unidad de seguimiento es un triángulo (o una fracción), no una muestra.
//! Ver docs/08-poda.md. La validación externa se hace en metrics::bound.
use super::contours::Contours;
use super::*;
use crate::{
    analysis::Graph,
    metrics::{self, Verdict},
    spatial::{Bvh, closest},
};

const MAX_TILES: usize = if cfg!(target_arch = "wasm32") {
    1_000_000
} else {
    2_500_000
};
const MAX_WORK: usize = 6_000_000;

fn d2(x: DVec3, face: Points) -> f64 {
    x.distance_squared(closest(x, face).0)
}

fn covered(tile: Points, dst: Points, radius2: f64) -> bool {
    tile.iter().all(|&x| d2(x, dst) <= radius2)
}

/// La distancia a UN triángulo es convexa. Los tres extremos admitidos
/// certifican el interior completo. Si no basta, se prueba por mitades.
/// Los cambios de propietario se preparan en un búfer hasta que el parche
/// entero pasa ambas comprobaciones. Un límite de trabajo nunca equivale a éxito.
fn cover(
    tile: Points,
    radius2: f64,
    work: &mut usize,
    depth: u8,
    find: &impl Fn(DVec3) -> (usize, Points),
    assign: &mut impl FnMut(usize, Points) -> bool,
) -> bool {
    if *work == 0 || depth > 34 {
        return false;
    }
    *work -= 1;
    let x = centroid(tile);
    let (face, target) = find(x);
    if covered(tile, target, radius2) {
        return assign(face, tile);
    }
    if d2(x, target) > radius2 {
        return false;
    }
    let mut k = 0;
    for i in [1, 2] {
        if tile[i].distance_squared(tile[(i + 1) % 3]) > tile[k].distance_squared(tile[(k + 1) % 3])
        {
            k = i;
        }
    }
    let [a, b, c] = [tile[k], tile[(k + 1) % 3], tile[(k + 2) % 3]];
    let mid = (a + b) * 0.5;
    cover([a, mid, c], radius2, work, depth + 1, find, assign)
        && cover([mid, b, c], radius2, work, depth + 1, find, assign)
}

fn towards_source(face: Points, src: &Mesh, bvh: &Bvh, radius2: f64, work: &mut usize) -> bool {
    cover(
        face,
        radius2,
        work,
        0,
        &|p| {
            let i = bvh.nearest(src, p).face;
            (i, src.tri(i))
        },
        &mut |_, _| true,
    )
}

struct Covering<'a> {
    src: &'a Mesh,
    index: &'a Bvh,
    seed: &'a Mesh,
    tiles: Vec<Vec<Points>>,
    staged: Vec<(usize, Points)>,
    count: usize,
    radius2: f64,
    drift2: f64,
    cosine: f64,
    contours: Option<Contours>,
    work: usize,
}

impl<'a> Covering<'a> {
    fn new(
        src: &'a Mesh,
        index: &'a Bvh,
        seed: &'a Mesh,
        low: &Bvh,
        radius: f64,
        detail: f64,
    ) -> Option<Self> {
        let radius2 = radius * radius;
        let mut tiles = vec![Vec::new(); seed.f.len()];
        let mut count = 0;
        let mut work = MAX_WORK;
        for i in 0..seed.f.len() {
            if !towards_source(seed.tri(i), src, index, radius2, &mut work) {
                return None;
            }
        }
        let find = |p| {
            let i = low.nearest(seed, p).face;
            (i, seed.tri(i))
        };
        for i in 0..src.f.len() {
            if !cover(src.tri(i), radius2, &mut work, 0, &find, &mut |j, cell| {
                if count >= MAX_TILES {
                    return false;
                }
                tiles[j].push(cell);
                count += 1;
                true
            }) {
                return None;
            }
        }
        Some(Self {
            src,
            index,
            seed,
            tiles,
            count,
            staged: Vec::new(),
            radius2,
            drift2: (radius * (0.72 - 0.62 * detail)).powi(2),
            cosine: (3.0 + 17.0 * (1.0 - detail)).to_radians().cos(),
            contours: None,
            work: MAX_WORK,
        })
    }

    fn accepts(
        &mut self,
        st: &State,
        edge: [u32; 2],
        changed: &[usize],
        patch: &[Proposed],
        position: DVec3,
    ) -> bool {
        if patch.is_empty() || self.work == 0 {
            return false;
        }
        for item in patch {
            // Ángulo contra la cara antes de toda la poda. Así se evitan
            // derivas acumulativas en una secuencia de colapsos aceptados.
            let n = cross(item.points);
            if n.dot(self.seed.normal(item.index)) < self.cosine * n.length() {
                return false;
            }
        }
        let old = |i: usize| st.faces[i].map(|x| st.points[x as usize]);
        if !changed.iter().any(|&i| d2(position, old(i)) <= self.drift2) {
            return false;
        }
        for v in edge {
            if !patch
                .iter()
                .any(|t| d2(st.points[v as usize], t.points) <= self.drift2)
            {
                return false;
            }
        }
        // Una arista larga puede dejar de aproximar el original pese a
        // que se cumpla la distancia en sus vértices.
        if self.index.nearest(self.src, position).d2 > self.radius2 {
            return false;
        }
        let mut work = self.work.min(24_576);
        let before = work;
        let find = |x: DVec3| {
            let mut best = &patch[0];
            let mut dist = d2(x, best.points);
            for item in &patch[1..] {
                let delta = d2(x, item.points);
                if delta < dist {
                    best = item;
                    dist = delta;
                }
            }
            (best.index, best.points)
        };
        let removed = changed.iter().map(|&i| self.tiles[i].len()).sum::<usize>();
        let capacity = MAX_TILES - (self.count - removed);
        let staged = &mut self.staged;
        staged.clear();
        // La colocación final de las caras solo se modifica tras un éxito
        // completo. Se puede abortar en el primer fallo sin hacer rollback.
        let ok = (|| {
            for &i in changed {
                let survivor = patch.iter().find(|f| f.index == i);
                for &tile in &self.tiles[i] {
                    if survivor.is_some_and(|f| covered(tile, f.points, self.radius2)) {
                        if staged.len() >= capacity {
                            return false;
                        }
                        staged.push((i, tile));
                        continue;
                    }
                    if !cover(tile, self.radius2, &mut work, 0, &find, &mut |j, cell| {
                        if staged.len() >= capacity {
                            return false;
                        }
                        staged.push((j, cell));
                        true
                    }) {
                        return false;
                    }
                }
            }
            patch
                .iter()
                .all(|f| towards_source(f.points, self.src, self.index, self.radius2, &mut work))
        })();
        self.work -= before - work;
        if !ok {
            return false;
        }
        // Última condición, antes de confirmar la reasignación. No hay
        // ningún rechazo posible una vez que cambiamos los contadores.
        if let Some(views) = &mut self.contours
            && !views.accept(
                changed.iter().copied().map(old),
                patch.iter().map(|t| t.points),
            )
        {
            return false;
        }
        self.count = self.count - removed + staged.len();
        for &i in changed {
            self.tiles[i].clear();
        }
        for (i, tile) in staged.drain(..) {
            self.tiles[i].push(tile);
        }
        true
    }
}

pub(in crate::reconstruct) fn tighten(
    original: &Mesh,
    a: &Analysis,
    p: Params,
    log: &mut Steps,
    seed: Mesh,
    by_view: bool,
) -> Result<Mesh> {
    let policy = Policy {
        local_detail: if by_view {
            p.detail * p.detail
        } else {
            p.detail
        },
        by_view,
    };
    try_prune(original, a, p, log, seed, true, policy)
}

#[derive(Clone, Copy)]
struct Policy {
    local_detail: f64,
    by_view: bool,
}

fn try_prune(
    original: &Mesh,
    a: &Analysis,
    p: Params,
    log: &mut Steps,
    seed: Mesh,
    allow_repair: bool,
    policy: Policy,
) -> Result<Mesh> {
    let radius = p.limit(original) * 0.9995;
    if !a.topology.clean()
        || a.topology.boundary_edges > 0
        || original
            .surface
            .iter()
            .any(|s| s.mat != original.surface[0].mat)
        || seed.f.len() < 6
        || radius <= original.bounds().diag() * 1e-10
    {
        log.notes.push("Poda omitida. Requiere un sólido cerrado y limpio, un solo material, al menos seis caras y una tolerancia positiva.".into());
        return Ok(seed);
    }
    if seed.f.len() > 80_000 || original.f.len() > MAX_TILES {
        log.notes
            .push("Poda omitida por el tamaño de la malla de partida o de su cobertura.".into());
        return Ok(seed);
    }
    let analysis = Analysis::new(&seed);
    if !a.topology.compatible(&analysis.topology) || !analysis.topology.clean() {
        log.notes
            .push("No se pudo podar con una topología de partida válida.".into());
        return Ok(seed);
    }
    let local_detail = policy.local_detail;
    let Some(mut cov) = Covering::new(original, &a.bvh, &seed, &analysis.bvh, radius, local_detail)
    else {
        if allow_repair
            && seed.f.len() <= p.budget
            && let Some((amended, moved)) =
                crate::reconstruct::exchange::recover(original, a, &seed, radius)
        {
            let extra = amended.f.len() - seed.f.len();
            let mut steps = log.clone();
            steps.inserted += extra / 2;
            steps.projected += extra / 2;
            steps.notes.push(format!(
                "Se recuperó la cobertura previa a la poda con {moved} ajustes locales y {extra} caras temporales."
            ));
            let smaller = try_prune(original, a, p, &mut steps, amended, false, policy)?;
            // Una recuperación sin posterior reducción se descarta. La
            // bifurcación anterior exige que la semilla ya quepa en el techo.
            if smaller.f.len() < seed.f.len() {
                *log = steps;
                return Ok(smaller);
            }
        }
        log.notes.push("Se conservó la malla de partida. No se pudo acotar su distancia completa con la reserva numérica y los recursos de la poda.".into());
        return Ok(seed);
    };
    if policy.by_view {
        cov.contours = Some(Contours::new(original, &seed, p.detail));
    }
    let mut st = State::new(&seed, &analysis, p);
    let mut count = 0;
    while let Some(c) = st.queue.pop() {
        if cov.work == 0 {
            log.notes
                .push("La poda alcanzó el límite de trabajo de las verificaciones locales.".into());
            break;
        }
        if c.edge.map(|x| st.epoch[x as usize]) != c.epoch {
            continue;
        }
        if st.collapse_if(c, |state, changed, patch, pos| {
            cov.accepts(state, c.edge, changed, patch, pos)
        }) {
            count += 1;
        }
    }
    if count == 0 {
        log.notes
            .push("La poda no encontró más colapsos admisibles.".into());
        return Ok(seed);
    }
    let cells = cov.count;
    let view_log = cov.contours.as_ref().map(|v|format!(
        "Poda por silueta en 16 cámaras de trabajo a 384². Se rechazaron {} cambios de contorno. Variación neta del número de píxeles discordantes en el conjunto de vistas {:+}.",
        v.rejected,v.change
    ));
    drop(cov);
    let mut out = original.template();
    out.p = st.points;
    for f in st.faces {
        if f != DEAD {
            out.face(f, Surface::default());
        }
    }
    let mut out = out.finish()?;
    let low = Bvh::new(&out);
    let topology = Graph::build(&out).inspect(&out, &low);
    if out.f.len() + count * 2 != seed.f.len()
        || !topology.clean()
        || !a.topology.compatible(&topology)
        || metrics::verify(
            original,
            &a.bvh,
            &out,
            &low,
            p.limit(original),
            MAX_WORK,
            0.,
        )
        .verdict
            != Verdict::Within
    {
        log.notes
            .push("Se deshizo la poda al no superar la verificación global.".into());
        return Ok(seed);
    }
    if let Some(message) = view_log {
        log.route.push_str(" · poda por silueta");
        log.notes.push(message);
    } else {
        log.route.push_str(" · poda acotada");
    }
    log.notes.push(format!(
        "Se retiraron {} caras tras el ajuste. Se comprobaron {cells} celdas del original y la cobertura inversa. Revisa silueta y normales.",
        count * 2
    ));
    transfer::transfer(original, a, &mut out, false);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Experimento optativo. Dos ramas con la misma semilla de picos,
    /// orden QEM y límites locales. Solo cambia el control en las 16 vistas.
    #[test]
    #[ignore = "Necesita MOLDE_MODEL y MOLDE_AUDIT"]
    fn isolate_contour_filter() -> Result<()> {
        use crate::{
            experiment::Source,
            io,
            metrics::Protocol,
            reconstruct::{self, Method},
        };
        use std::{env, fs, path::PathBuf};
        let src = Source::file(&PathBuf::from(
            env::var_os("MOLDE_MODEL").expect("MOLDE_MODEL"),
        ))?;
        let dir = PathBuf::from(env::var_os("MOLDE_AUDIT").expect("MOLDE_AUDIT"));
        fs::create_dir_all(&dir)?;
        let cap = env::var("MOLDE_CAP")
            .unwrap_or_else(|_| "6000".to_owned())
            .parse::<usize>()?;
        let protocol = Protocol {
            samples: 185317,
            seed: 3265271,
            resolution: 1024,
            bound_cells: 6000000,
        };
        let mut results = vec![];
        for detail in [0.5, 0.55] {
            let p = Params {
                budget: cap,
                detail,
                ..Default::default()
            };
            let seed = reconstruct::build(&src.mesh, &src.analysis, Method::Peak, p)?;
            for by_view in [false, true] {
                let policy = Policy {
                    local_detail: detail * detail,
                    by_view,
                };
                let mut log = seed.steps.clone();
                let candidate = try_prune(
                    &src.mesh,
                    &src.analysis,
                    p,
                    &mut log,
                    seed.mesh.clone(),
                    true,
                    policy,
                )?;
                let encoded = io::encode_glb(&candidate, true)?.0;
                let decoded = io::from_glb(&encoded)?;
                let ev = metrics::evaluate(
                    &src.mesh,
                    &src.analysis,
                    &decoded,
                    p.limit(&src.mesh),
                    protocol,
                )?;
                results.push(serde_json::json!({
                    "source_id":src.info.fingerprint, "parameters":p, "protocol":protocol,
                    "local_detail":policy.local_detail, "contour_filter":by_view,
                    "seed_triangles":seed.mesh.f.len(), "triangles":decoded.f.len(),
                    "scores":ev.scores, "notes":log.notes
                }));
            }
        }
        fs::write(dir.join("pares.json"), serde_json::to_vec_pretty(&results)?)?;
        Ok(())
    }
    #[test]
    fn coverage_requires_one_convex_target_or_valid_parts() {
        let src = [DVec3::ZERO, DVec3::X, DVec3::Y];
        let mid = (DVec3::X + DVec3::Y) * 0.5;
        let split = |x: DVec3| {
            if x.x > x.y {
                (0, [DVec3::ZERO, DVec3::X, mid])
            } else {
                (1, [DVec3::ZERO, mid, DVec3::Y])
            }
        };
        let mut ids = vec![];
        assert!(cover(src, 1e-12, &mut 32, 0, &split, &mut |id, _| {
            ids.push(id);
            true
        }));
        ids.sort();
        assert_eq!(ids, [0, 1]);
        assert!(!cover(src, 1e-12, &mut 1, 0, &split, &mut |_, _| true));
        let moved = |_: DVec3| (0, src.map(|x| x + DVec3::Z));
        assert!(!cover(src, 0.5, &mut 32, 0, &moved, &mut |_, _| true));
    }
}

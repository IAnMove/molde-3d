//! Búsqueda acotada de una malla más pequeña con los objetivos del usuario.
//! Los límites se evalúan sobre el resultado real, incluido el caso de que
//! una estrategia no pueda alcanzar el techo. No se presupone monotonía.
use crate::{
    experiment::{self, Batch, Source, Trial},
    metrics::{Protocol, Verdict},
    reconstruct::{Method, Params, Product},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Goal {
    pub rounds: usize,
    pub max_silhouette: f64,
    pub max_normal: f64,
    /// En las variantes de QEM controlado permite contrastar dos estrategias
    /// de ajuste a partir del mismo historial y descartar regresiones.
    #[serde(default)]
    pub alternate: bool,
}
impl Default for Goal {
    fn default() -> Self {
        Self {
            rounds: 6,
            max_silhouette: 1.,
            max_normal: 15.,
            alternate: false,
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Probe {
    pub budget: usize,
    pub method: Method,
    pub triangles: usize,
    pub hausdorff_pct: f64,
    pub chamfer_pct: f64,
    pub normal_deg: f64,
    pub silhouette_loss_pct: f64,
    pub envelope: Verdict,
    pub clean: bool,
    pub accepted: bool,
    pub reconstruction_ms: f64,
    pub evaluation_ms: f64,
}
#[derive(Clone, Debug, Serialize)]
pub struct Trace {
    pub goal: Goal,
    pub ceiling: usize,
    pub requested: Method,
    pub accepted: bool,
    pub probes: Vec<Probe>,
    pub elapsed_ms: f64,
    pub warnings: Vec<String>,
}

impl Goal {
    fn validate(self) -> Result<()> {
        ensure!((2..=20).contains(&self.rounds), "Elige entre 2 y 20 rondas");
        ensure!(
            (0.0..=100.0).contains(&self.max_silhouette),
            "Margen de silueta inválido"
        );
        ensure!(
            (0.0..=180.0).contains(&self.max_normal),
            "Margen de normales inválido"
        );
        Ok(())
    }
    fn probe(&self, t: &Trial) -> Probe {
        let r = &t.report;
        let s = &r.scores;
        let clean = r.result.clean() && r.source.topology.clean() && s.topology_compatible;
        let accepted = r.observed_pass
            && r.result.triangles < r.source.topology.triangles
            && s.silhouette_loss_pct <= self.max_silhouette
            && s.normal_deg <= self.max_normal
            && (r.protocol.bound_cells == 0 || s.envelope.verdict == Verdict::Within);
        Probe {
            budget: r.parameters.budget,
            method: r.method.unwrap(),
            triangles: r.result.triangles,
            hausdorff_pct: s.hausdorff_pct,
            chamfer_pct: s.chamfer_pct,
            normal_deg: s.normal_deg,
            silhouette_loss_pct: s.silhouette_loss_pct,
            envelope: s.envelope.verdict,
            clean,
            accepted,
            reconstruction_ms: r.reconstruction_ms,
            evaluation_ms: r.evaluation_ms,
        }
    }
    fn prefer(&self, c: &Probe, b: &Probe, p: Params) -> bool {
        if c.accepted != b.accepted {
            return c.accepted;
        }
        if c.clean != b.clean {
            return c.clean;
        }
        if c.accepted && c.triangles != b.triangles {
            return c.triangles < b.triangles;
        }
        let score = |r: &Probe| {
            let h = r.hausdorff_pct / p.tolerance_pct.max(1e-8);
            let s = r.silhouette_loss_pct / self.max_silhouette.max(1e-8);
            let n = r.normal_deg / self.max_normal.max(1e-8);
            let over = (r.triangles as f64 / p.budget as f64 - 1.).max(0.);
            let size = if r.triangles >= p.budget {
                over * 4.
            } else {
                0.
            };
            h.max(s).max(n) + 0.3 * (h + s + n) + size
        };
        score(c) < score(b)
    }
}

/// Desciende rápidamente hasta el primer fallo. Luego explora entre el mejor
/// resultado y el fallo inferior más próximo. Si ya falla el primer intento,
/// ensaya también techos algo menores por las discontinuidades del remallador.
fn next_budget(history: &[Probe], tried: &[usize], initial: usize) -> Option<usize> {
    let smallest = history
        .iter()
        .filter(|x| x.accepted)
        // En la poda el presupuesto construye la semilla. Una semilla de
        // 6.000 puede producir 5.300 y otra de 5.800 acabar con aún menos.
        // Si se usa 5.300 como techo, se pierde esa zona de búsqueda.
        // La elección del ganador siempre considera el recuento final.
        .map(|x| {
            if matches!(x.method, Method::Prune | Method::Contour | Method::Align) {
                x.budget
            } else {
                x.triangles
            }
        })
        .min();
    let candidate = if let Some(high) = smallest {
        if high <= 1 {
            return None;
        }
        let low = tried
            .iter()
            .copied()
            .filter(|&b| b < high)
            .max()
            .unwrap_or(0);
        if high <= low + 1 {
            return None;
        }
        (high + low) / 2
    } else {
        (tried.last().copied().unwrap_or(initial) * 7 / 8).max(1)
    };
    (candidate > 0 && !tried.contains(&candidate)).then_some(candidate)
}

pub fn optimize(
    src: &Source,
    method: Method,
    p: Params,
    protocol: Protocol,
    atlas: Option<u32>,
    goal: Goal,
) -> Result<Trial> {
    p.validate()?;
    protocol.validate()?;
    goal.validate()?;
    let start = Instant::now();
    let ceiling = p.budget.min(src.mesh.f.len());
    let mut trace = Trace {
        goal,
        requested: method,
        ceiling: p.budget,
        accepted: false,
        probes: vec![],
        elapsed_ms: 0.,
        warnings: vec![],
    };
    let mut strategies = vec![method];
    if goal.alternate && src.info.topology.clean() && src.info.topology.boundary_edges == 0 {
        match method {
            Method::Prune => strategies.push(Method::Peak),
            Method::Contour => strategies.push(Method::Prune),
            Method::Align => strategies.push(Method::Orient),
            Method::Orient => strategies.push(Method::Polish),
            Method::Exchange | Method::Peak => strategies.push(Method::Polish),
            Method::Guard | Method::Polish => strategies.push(Method::Exchange),
            _ => {}
        }
    }
    let floor = (ceiling / 40).clamp(4, 1024).min(ceiling);
    let batch = Batch::prepare(src, method, Params { budget: floor, ..p })?;
    let mut target = ceiling;
    let mut best: Option<(Probe, Trial)> = None;
    let mut tried = vec![];
    for _ in 0..goal.rounds {
        tried.push(target);
        for &strategy in &strategies {
            let trial = match batch.run(
                src,
                strategy,
                Params {
                    budget: target,
                    ..p
                },
                protocol,
                None,
            ) {
                Ok(t) => t,
                Err(e) => {
                    trace
                        .warnings
                        .push(format!("{} a {target} caras. {e:#}", strategy.label()));
                    continue;
                }
            };
            let probe = goal.probe(&trial);
            trace.probes.push(probe.clone());
            if best.as_ref().is_none_or(|(b, _)| goal.prefer(&probe, b, p)) {
                best = Some((probe, trial));
            }
        }
        // Un original con defectos no puede pasar el control topológico estricto.
        if !src.info.topology.clean() {
            break;
        }
        let Some(next) = next_budget(&trace.probes, &tried, ceiling) else {
            break;
        };
        target = next;
    }
    let (selected, mut trial) =
        best.with_context(|| format!("Ningún candidato calculable. {}", trace.warnings.join(" ")))?;
    trace.elapsed_ms = start.elapsed().as_secs_f64() * 1000.;
    trace.accepted = selected.accepted;
    if atlas.is_some() {
        // El horneado no puede variar la geometría. Se difiere hasta seleccionar
        // y se vuelven a medir también los atributos de la malla exportable.
        let report = trial.report;
        let product = Product {
            mesh: trial.mesh,
            steps: report.steps,
        };
        trial = experiment::finish(
            src,
            selected.method,
            report.parameters,
            protocol,
            atlas,
            product,
            report.reconstruction_ms,
        )?;
        trial.report.shared_ms = batch.shared_ms;
        trace.accepted = goal.probe(&trial).accepted;
    }
    let text = if trace.accepted {
        format!(
            "Menor resultado conforme entre {} candidatos ensayados. No se garantiza el mínimo global.",
            trace.probes.len()
        )
    } else {
        "Ninguna reducción ensayada satisface todos los objetivos. Se muestra un candidato para revisión.".to_owned()
    };
    trial.report.steps.notes.push(text);
    trial.report.steps.notes.extend(trace.warnings.clone());
    trial.report.search = Some(trace);
    Ok(trial)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pruning_can_explore_seeds_above_the_current_lowest_count() {
        let acceptable = Probe {
            method: Method::Prune,
            budget: 6000,
            triangles: 5300,
            hausdorff_pct: 0.29,
            chamfer_pct: 0.05,
            normal_deg: 14.0,
            silhouette_loss_pct: 0.95,
            envelope: Verdict::Within,
            clean: true,
            accepted: true,
            reconstruction_ms: 0.,
            evaluation_ms: 0.,
        };
        let rejected = Probe {
            budget: 5500,
            triangles: 5500,
            accepted: false,
            envelope: Verdict::Exceeded,
            ..acceptable.clone()
        };
        assert_eq!(
            next_budget(&[acceptable, rejected], &[6000, 5500], 6000),
            Some(5750)
        );
    }
}

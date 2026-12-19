//! Control de presupuesto directo. Ninguna propuesta sin verificar sale a disco.
//! Se mide aunque haya perdido topología para no sesgar los resultados hacia
//! los pocos casos que superen todas las restricciones de producción.
use super::{
    Part, audit, check_scene,
    format::{Data, Pack, list, split},
    quality::{Topology, contacts, surface},
    save,
};
use crate::{
    mesh::{Mesh, centroid, cross},
    spatial::Bvh,
};
use anyhow::{Context, Result, ensure};
use meshopt::{SimplifyOptions as Opt, SimplifyVertex as Flag};
use serde::Serialize;
use std::{fs, path::Path};

#[derive(Serialize)]
struct Measurement {
    method: &'static str,
    triangles: usize,
    requested: usize,
    at_budget: bool,
    topology: Topology,
    preserves_topology: bool,
    contacts: usize,
    max_pct: f64,
    chamfer_pct: f64,
    normal_deg: f64,
    samples: usize,
    silhouette_pct: f64,
    worst_view_pct: f64,
    motion: Option<audit::Audit>,
}

#[derive(Serialize)]
struct Report {
    original: usize,
    target: usize,
    topology: Topology,
    contacts: usize,
    resolution: usize,
    rows: Vec<Measurement>,
}

fn directed(mesh: &Mesh, reference: &Mesh) -> Result<(f64, f64, f64, usize)> {
    let bvh = Bvh::new(reference);
    let mut peak = 0f64;
    let mut sum = 0.;
    let mut angle = 0.;
    let mut samples = 0;
    let mut sampled = vec![false; mesh.p.len()];
    let mut probe = |p: glam::DVec3| -> Result<usize> {
        let hit = bvh
            .filtered(reference, p, |_| true)
            .context("Superficie de referencia no válida")?;
        let d = hit.d2.sqrt();
        peak = peak.max(d);
        sum += d;
        samples += 1;
        Ok(hit.face)
    };
    for (i, f) in mesh.f.iter().enumerate() {
        for &v in f {
            if !std::mem::replace(&mut sampled[v as usize], true) {
                probe(mesh.p[v as usize])?;
            }
        }
        let tri = mesh.tri(i);
        let hit = probe(centroid(tri))?;
        let n = cross(tri).normalize_or_zero();
        let other = cross(reference.tri(hit)).normalize_or_zero();
        angle += n.dot(other).clamp(-1., 1.).acos().to_degrees();
    }
    ensure!(samples > 0 && !mesh.f.is_empty(), "No quedan triángulos");
    Ok((
        peak,
        sum / samples as f64,
        angle / mesh.f.len() as f64,
        samples,
    ))
}

fn read(bytes: &[u8]) -> Result<Part> {
    let (doc, bin) = split(bytes)?;
    ensure!(
        list(&doc["meshes"]).len() == 1 && list(&doc["meshes"][0]["primitives"]).len() == 1,
        "La comparación directa requiere una única primitiva para igualar el presupuesto"
    );
    Part::read(&doc, bin, 0, 0)
}

fn raw(input: &[u8], part: &Part, indices: &[u32]) -> Result<Vec<u8>> {
    let (doc, bin) = split(input)?;
    let mut pack = Pack::new(&doc)?;
    let at = pack.set(part.index_id, Data::indices(indices))?;
    pack.doc["meshes"][0]["primitives"][0]["indices"] = serde_json::json!(at);
    pack.finish(&doc, bin)
}

fn evaluate(
    input: &[u8],
    candidate: &[u8],
    resolution: usize,
    threshold: f64,
    subdivisions: u8,
) -> Result<Report> {
    ensure!(
        matches!(subdivisions, 2 | 4 | 8 | 16),
        "Usa 2, 4, 8 o 16 subdivisiones por intervalo"
    );
    ensure!(
        (64..=2048).contains(&resolution) && (0.0..=100.0).contains(&threshold),
        "Calibración fuera de rango"
    );
    let (doc, bin) = split(input)?;
    let (new, buf) = split(candidate)?;
    check_scene(&doc, bin, &new, buf)?;
    let a = read(input)?;
    let b = read(candidate)?;
    let n = a.indices.len() / 3;
    let target = b.indices.len() / 3;
    ensure!(
        target > 0 && target < n,
        "El modelo propuesto debe tener menos caras"
    );
    let src = surface(&a.positions, &a.indices);
    let topology = Topology::from(&src);
    let mut report = Report {
        original: n,
        target,
        topology,
        contacts: contacts(&src),
        resolution,
        rows: Vec::new(),
    };
    let scale = 100. / src.bounds().diag().max(1e-12);
    let mut measure = |method: &'static str, bytes: &[u8]| -> Result<()> {
        let p = read(bytes)?;
        let dst = surface(&p.positions, &p.indices);
        let triangles = dst.f.len();
        let (h0, d0, n0, k0) = directed(&src, &dst)?;
        let (h1, d1, n1, k1) = directed(&dst, &src)?;
        let current = Topology::from(&dst);
        let motion = if a.skin.is_some() {
            Some(audit::sampled(
                input,
                bytes,
                threshold,
                subdivisions,
                &mut |_, _, _| {},
            )?)
        } else {
            None
        };
        let (silhouette_pct, worst_view_pct) = {
            let losses = crate::metrics::silhouette::losses(&src, &dst, resolution);
            (
                losses.iter().sum::<f64>() / losses.len().max(1) as f64,
                losses.iter().copied().fold(0., f64::max),
            )
        };
        report.rows.push(Measurement {
            method,
            triangles,
            requested: target,
            at_budget: triangles.abs_diff(target) <= 1,
            topology: current,
            preserves_topology: topology.supports(&current),
            contacts: contacts(&dst),
            max_pct: h0.max(h1) * scale,
            chamfer_pct: (d0 + d1) * 0.5 * scale,
            normal_deg: (n0 + n1) * 0.5,
            samples: k0 + k1,
            silhouette_pct,
            worst_view_pct,
            motion,
        });
        Ok(())
    };
    measure("candidate", candidate)?;
    let opts = Opt::RegularizeLight;
    let basic = meshopt::simplify_decoder(&a.indices, &a.positions, target * 3, 1., opts, None);
    ensure!(!basic.is_empty(), "meshoptimizer no devolvió caras");
    measure("meshopt", &raw(input, &a, &basic)?)?;
    let mut flags = vec![Flag::None; a.positions.len()];
    let (fields, weights) = a.features(&mut flags)?;
    if !weights.is_empty() {
        let ids = meshopt::simplify_with_attributes_and_locks_decoder(
            &a.indices,
            &a.positions,
            &fields,
            &weights,
            weights.len() * 4,
            &flags,
            target * 3,
            1.,
            opts,
            None,
        );
        ensure!(
            !ids.is_empty(),
            "meshoptimizer no devolvió caras con atributos"
        );
        measure("meshopt_attributes", &raw(input, &a, &ids)?)?;
    }
    Ok(report)
}

pub fn run(
    original: &Path,
    candidate: &Path,
    report: &Path,
    resolution: usize,
    threshold: f64,
    subdivisions: u8,
) -> Result<()> {
    ensure!(!report.try_exists()?, "Usa otra ruta para el informe");
    let result = evaluate(
        &fs::read(original)?,
        &fs::read(candidate)?,
        resolution,
        threshold,
        subdivisions,
    )?;
    save(report, &serde_json::to_vec_pretty(&result)?)?;
    println!(
        "{} caras de partida · {} solicitadas · {} mediciones",
        result.original,
        result.target,
        result.rows.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{
        Strategy, optimize,
        tests::{config, fixture},
    };
    #[test]
    fn runs_three_matched_controls_without_exporting_unsafe_results() {
        let input = fixture();
        let (out, stats) = optimize(&input, config(Strategy::Adaptive)).unwrap();
        let r = evaluate(&input, &out, 128, 1., 8).unwrap();
        assert_eq!(r.rows.len(), 3);
        assert!(
            r.rows
                .iter()
                .all(|m| m.requested == stats.triangles_out
                    && m.motion.as_ref().unwrap().frames == 18)
        );
        assert!(r.rows[0].at_budget && r.rows[0].preserves_topology);
    }
}

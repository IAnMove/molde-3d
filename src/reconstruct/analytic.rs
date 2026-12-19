use super::{Params, Steps, transfer};
use crate::{
    analysis::{Analysis, Graph},
    fit::{Block, Cylinder, Solid},
    mesh::*,
    spatial::Bvh,
};
use anyhow::Result;
use glam::{DMat3, DVec2, DVec3};
use std::{
    collections::BTreeMap,
    f64::consts::{FRAC_PI_2, PI, TAU},
};

pub(super) fn fit(m: &Mesh, a: &Analysis, p: Params, log: &mut Steps) -> Result<Option<Mesh>> {
    if a.topology.boundary_edges > 0 || !a.topology.clean() {
        return Ok(None);
    }
    let mut out = m.template();
    if a.fits.solids.iter().all(Option::is_some) && a.topology.genus == Some(0) {
        let solids: Vec<_> = a.fits.solids.iter().flatten().copied().collect();
        let levels = resolution(&solids, p, m);
        for (&solid, &n) in solids.iter().zip(&levels) {
            let block = match solid {
                Solid::Block(block) => block,
                Solid::Sphere { center, radius } => Block {
                    origin: center,
                    half: DVec3::splat(radius),
                    radius,
                    basis: DMat3::IDENTITY,
                },
            };
            if n == 0 {
                round_shell(
                    &mut out,
                    Block {
                        radius: 0.,
                        ..block
                    },
                    1,
                );
            } else {
                round_shell(&mut out, block, n);
            }
        }
        log.route = "Ajuste de cajas, biseles y esferas".into();
        log.regions = solids.len();
    } else if a.topology.components == 1
        && a.topology.genus == Some(1)
        && !a.fits.cylinders.is_empty()
    {
        let cylinder = a.fits.cylinders[0];
        let Some(profile) = section(m, cylinder, p) else {
            return Ok(None);
        };
        let max_radius = profile.iter().map(|q| q.x).fold(0., f64::max);
        let max_segments = p.budget.min(m.f.len()) / (profile.len() * 2);
        let tol = p.limit(m) * (0.98 - 0.18 * p.detail);
        let ratio = ((max_radius - tol) / (max_radius + tol)).clamp(0., 1.);
        let need = (PI / ratio.acos()).ceil() as usize;
        let n = need.min(max_segments).max(4);
        lathe(&mut out, cylinder, &profile, n);
        log.route = format!("Perfil de revolución · {n} sectores");
        log.regions = profile.len();
    } else {
        return Ok(None);
    }
    let Ok(mut out) = out.finish() else {
        return Ok(None);
    };
    if out.f.len() > m.f.len() {
        return Ok(None);
    }
    let index = Bvh::new(&out);
    let topology = Graph::build(&out).inspect(&out, &index);
    if !a.topology.compatible(&topology) {
        return Ok(None);
    }
    // No aceptar una sustitución que haga desaparecer salientes ajenos al modelo analítico.
    let max_error = (p.limit(m) * 1.25).clamp(m.bounds().diag() * 0.008, m.bounds().diag() * 0.025);
    if m.p
        .iter()
        .any(|&v| index.nearest(&out, v).d2 > max_error * max_error)
        || out
            .p
            .iter()
            .any(|&v| a.bvh.nearest(m, v).d2 > max_error * max_error)
    {
        log.notes.push(
            "El ajuste analítico no pasó el contraste bidireccional. Se usaron parches.".into(),
        );
        return Ok(None);
    }
    log.seed_triangles = out.f.len();
    log.replaced = log.regions;
    transfer::transfer(m, a, &mut out, true);
    Ok(Some(out))
}

/// Flecha de la peor cara de un octante unitario. Equilibramos el exceso
/// radial de los vértices con el defecto interior de esa cara. Los apoyos
/// de los planos permanecen en la coordenada original en las cajas.
fn offset(n: usize, sphere: bool) -> f64 {
    if n == 0 {
        return 3f64.sqrt() - 1.;
    }
    if n == 1 && !sphere {
        return 1. - 1. / 3f64.sqrt();
    }
    // Estimación asintótica para evitar construir octantes de prueba enormes.
    if n > 32 {
        return 0.43 / (n * n) as f64;
    }
    let sin: Vec<_> = (0..=n)
        .map(|i| (FRAC_PI_2 * i as f64 / n as f64).sin())
        .collect();
    let d = |i: usize, j: usize| DVec3::new(sin[i], sin[j], sin[n - i - j]).normalize();
    let mut support = 1.0f64;
    let mut visit = |a: DVec3, b: DVec3, c: DVec3| {
        let value = (b - a).cross(c - a).normalize().dot(a).abs();
        support = support.min(value);
    };
    for i in 0..n {
        for j in 0..n - i {
            visit(d(i, j), d(i + 1, j), d(i, j + 1));
            if i + j + 2 <= n {
                visit(d(i + 1, j), d(i + 1, j + 1), d(i, j + 1));
            }
        }
    }
    (1. - support) / (1. + support)
}

fn resolution(solids: &[Solid], p: Params, m: &Mesh) -> Vec<usize> {
    let cost = |s: Solid, n: usize| match s {
        Solid::Sphere { .. } => 8 * n * n,
        Solid::Block(b) if b.radius > 0. && n > 0 => 12 + 24 * n + 8 * n * n,
        _ => 12,
    };
    let mut levels: Vec<_> = solids
        .iter()
        .map(|s| usize::from(matches!(s, Solid::Sphere { .. })))
        .collect();
    let mut count = solids
        .iter()
        .zip(&levels)
        .map(|(&s, &n)| cost(s, n))
        .sum::<usize>();
    let threshold = p.limit(m) * (0.98 - 0.15 * p.detail);
    let mut estimates = BTreeMap::new();
    loop {
        let mut worst = threshold;
        let mut next = None;
        for (i, &s) in solids.iter().enumerate() {
            let n = levels[i];
            let diff = cost(s, n + 1) - cost(s, n);
            if count + diff > p.budget.min(m.f.len()) || diff == 0 {
                continue;
            }
            let radius = match s {
                Solid::Sphere { radius, .. } => radius,
                Solid::Block(b) => b.radius,
            };
            let sphere = matches!(s, Solid::Sphere { .. });
            let predicted = radius
                * *estimates
                    .entry((n, sphere))
                    .or_insert_with(|| offset(n, sphere));
            if predicted > worst {
                worst = predicted;
                next = Some((i, diff));
            }
        }
        if let Some((i, diff)) = next {
            levels[i] += 1;
            count += diff;
        } else {
            break;
        }
    }
    levels
}

fn oriented(m: &mut Mesh, points: Points, mut normals: Points) {
    let mut ids = points.map(|p| m.vertex(p));
    if cross(points).dot(normals[0] + normals[1] + normals[2]) < 0. {
        ids.swap(1, 2);
        normals.swap(1, 2);
    }
    m.face(
        ids,
        Surface {
            normals: Some(normals.map(|n| n.as_vec3())),
            ..Default::default()
        },
    );
}

/// Seis planos, doce bandas cilíndricas y ocho octantes. Las tres familias
/// evalúan las mismas coordenadas de borde para poder soldarlas exactamente.
fn round_shell(m: &mut Mesh, b: Block, n: usize) {
    let core = b.half - DVec3::splat(b.radius);
    let sphere = core.max_element() == 0.;
    let r = b.radius;
    let adjusted = r * (1. + offset(n, sphere));
    let sin: Vec<_> = (0..=n)
        .map(|i| (FRAC_PI_2 * i as f64 / n as f64).sin())
        .collect();
    let dir = |a: usize, b: usize, c: usize| {
        let v = DVec3::new(sin[a], sin[b], sin[c]);
        // Suma canónica también para fronteras permutadas entre las bandas y los octantes.
        v / v.length()
    };
    let coord = |sign: DVec3, d: DVec3| {
        let extent = if sphere || d.max_element() < 1. - 1e-12 {
            adjusted
        } else {
            r
        };
        b.origin + b.basis * ((core + d * extent) * sign)
    };
    let normal = |sign: DVec3, d: DVec3| b.basis * (d * sign);
    if !sphere {
        for k in 0..3 {
            let u = (k + 1) % 3;
            let v = (k + 2) % 3;
            for side in [-1., 1.] {
                let mut d = DVec3::ZERO;
                d[k] = 1.;
                let signs = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)].map(|(x, y)| {
                    let mut s = DVec3::ONE;
                    s[k] = side;
                    s[u] = x;
                    s[v] = y;
                    s
                });
                for t in [[0, 1, 2], [0, 2, 3]] {
                    oriented(m, t.map(|i| coord(signs[i], d)), [normal(signs[0], d); 3]);
                }
            }
            if r == 0. {
                continue;
            }
            for su in [-1., 1.] {
                for sv in [-1., 1.] {
                    let mut sign = DVec3::ONE;
                    sign[u] = su;
                    sign[v] = sv;
                    let mut back = sign;
                    back[k] = -1.;
                    let angle = |i: usize| {
                        let mut idx = [0; 3];
                        idx[u] = i;
                        idx[v] = n - i;
                        dir(idx[0], idx[1], idx[2])
                    };
                    for i in 0..n {
                        let q = angle(i);
                        let w = angle(i + 1);
                        let corners = [(sign, q), (sign, w), (back, w), (back, q)];
                        for t in [[0, 1, 2], [0, 2, 3]] {
                            oriented(
                                m,
                                t.map(|j| coord(corners[j].0, corners[j].1)),
                                t.map(|j| normal(corners[j].0, corners[j].1)),
                            );
                        }
                    }
                }
            }
        }
    }
    if r == 0. {
        return;
    }
    for x in [-1., 1.] {
        for y in [-1., 1.] {
            for z in [-1., 1.] {
                let sign = DVec3::new(x, y, z);
                let d = |i, j| dir(i, j, n - i - j);
                let mut emit = |dirs: Points| {
                    oriented(
                        m,
                        dirs.map(|v| coord(sign, v)),
                        dirs.map(|v| normal(sign, v)),
                    )
                };
                for i in 0..n {
                    for j in 0..n - i {
                        emit([d(i, j), d(i + 1, j), d(i, j + 1)]);
                        if i + j + 2 <= n {
                            emit([d(i + 1, j), d(i + 1, j + 1), d(i, j + 1)]);
                        }
                    }
                }
            }
        }
    }
}

fn radial(c: Cylinder, x: DVec3) -> DVec2 {
    let w = x - c.origin;
    let h = c.axis.dot(w);
    DVec2::new((w - c.axis * h).length(), h)
}

/// Sección meridiana. El cruce se identifica por arista de origen. Se interpola
/// radio y altura por separado para no confundir una cuerda facetada con un valle.
fn section(m: &Mesh, c: Cylinder, p: Params) -> Option<Vec<DVec2>> {
    let x = c.axis.any_orthonormal_vector();
    let z = c.axis.cross(x);
    let phi = 0.382914771f64;
    let u = x * phi.cos() + z * phi.sin();
    let v = c.axis.cross(u);
    let mut links = BTreeMap::<[u32; 2], Vec<[u32; 2]>>::new();
    let mut points = BTreeMap::new();
    for &tri in &m.f {
        let mut ids = vec![];
        for [i, j] in edges(tri) {
            let a = m.p[i as usize];
            let b = m.p[j as usize];
            let da = (a - c.origin).dot(v);
            let db = (b - c.origin).dot(v);
            if (da >= 0.) == (db >= 0.) {
                continue;
            }
            let t = da / (da - db);
            if (a.lerp(b, t) - c.origin).dot(u) <= 0. {
                continue;
            }
            let key = edge(i, j);
            points.insert(key, radial(c, a).lerp(radial(c, b), t));
            ids.push(key);
        }
        if ids.is_empty() {
            continue;
        }
        if ids.len() != 2 {
            return None;
        }
        links.entry(ids[0]).or_default().push(ids[1]);
        links.entry(ids[1]).or_default().push(ids[0]);
    }
    if links.values().any(|v| v.len() != 2) {
        return None;
    }
    let start = *links.keys().next()?;
    let mut prev = start;
    let mut curr = start;
    let mut profile = vec![];
    loop {
        profile.push(points[&curr]);
        let next = links[&curr].iter().copied().find(|&q| q != prev)?;
        prev = curr;
        curr = next;
        if curr == start {
            break;
        }
        if profile.len() > links.len() {
            return None;
        }
    }
    if profile.len() != links.len() {
        return None;
    }
    let diag = m.bounds().diag();
    let tol = (p.limit(m) * 0.1 * (1.1 - p.edges)).max(diag * 1e-6);
    let poly = super::charts::simplify_loop(
        &profile.iter().map(|q| q.extend(0.)).collect::<Vec<_>>(),
        tol,
    );
    let mut profile: Vec<_> = poly.iter().map(|&i| profile[i]).collect();
    if profile.len() < 3 || profile.len() > 4096 || profile.iter().any(|q| q.x < diag * 1e-6) {
        return None;
    }
    let signed = (0..profile.len())
        .map(|i| profile[i].perp_dot(profile[(i + 1) % profile.len()]))
        .sum::<f64>();
    if signed < 0. {
        profile.reverse();
    }
    let test = (p.limit(m) * 0.3).clamp(diag * 1e-5, diag * 0.002).powi(2);
    for &x in &m.p {
        let q = radial(c, x);
        if !(0..profile.len()).any(|i| {
            let a = profile[i];
            let e = profile[(i + 1) % profile.len()] - a;
            let t = ((q - a).dot(e) / e.length_squared()).clamp(0., 1.);
            q.distance_squared(a + e * t) <= test
        }) {
            return None;
        }
    }
    Some(profile)
}

fn lathe(out: &mut Mesh, c: Cylinder, profile: &[DVec2], n: usize) {
    let x = c.axis.any_orthonormal_vector();
    let z = c.axis.cross(x);
    let directions: Vec<_> = (0..n)
        .map(|i| {
            let a = i as f64 * TAU / n as f64;
            x * a.cos() + z * a.sin()
        })
        .collect();
    // Radio minimax del polígono regular frente al círculo: igual exceso y defecto.
    let scale = 2. / (1. + (PI / n as f64).cos());
    for i in 0..profile.len() {
        let a = profile[i];
        let b = profile[(i + 1) % profile.len()];
        let d = (b - a).normalize();
        for j in 0..n {
            let k = (j + 1) % n;
            let row = [(a, j), (a, k), (b, k), (b, j)];
            let coords = row.map(|(v, t)| c.origin + c.axis * v.y + directions[t] * (v.x * scale));
            let normals = row.map(|(_, t)| directions[t] * d.y - c.axis * d.x);
            for f in [[0, 1, 2], [0, 2, 3]] {
                oriented(out, f.map(|q| coords[q]), f.map(|q| normals[q]));
            }
        }
    }
}

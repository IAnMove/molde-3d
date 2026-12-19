//! Ensayo opcional para mallas rígidas exportadas con fisuras entre islas UV.
//! Solo se emparejan aristas de frontera con recorrido opuesto y coincidencia
//! recíproca. Las coordenadas de textura y las normales se mantienen por lado.
use super::{
    Config, Strategy,
    pose::Motion,
    quality::{self, Reference, Topology, key},
    simplify::{Part, Plan},
};
use crate::{
    mesh::{Bounds, Mesh, cross, edge},
    spatial::{Bvh, MovingBvh, face_contact},
};
use anyhow::Result;
use glam::DVec3;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Serialize, Debug)]
pub(super) struct Repair {
    pub pairs: usize,
    pub max_shift_pct: f64,
    pub stitched: Topology,
    pub contacts_stitched: usize,
}

#[derive(Clone, Copy)]
struct Side {
    a: u32,
    b: u32,
    normal: DVec3,
}
impl Side {
    fn center(&self, m: &Mesh) -> DVec3 {
        (m.p[self.a as usize] + m.p[self.b as usize]) * 0.5
    }
}

fn root(parent: &mut [u32], mut v: u32) -> u32 {
    while parent[v as usize] != v {
        let w = parent[v as usize];
        parent[v as usize] = parent[w as usize];
        v = parent[v as usize];
    }
    v
}

type Links = [[u32; 2]; 2];

fn candidates(m: &Mesh, limit: f64) -> Vec<Links> {
    let mut edges = HashMap::<[u32; 2], Option<Side>>::new();
    let mut parent = (0..m.p.len() as u32).collect::<Vec<_>>();
    for &f in &m.f {
        let normal = cross(f.map(|v| m.p[v as usize])).normalize_or_zero();
        for j in 0..3 {
            let (a, b) = (f[j], f[(j + 1) % 3]);
            let (u, v) = (root(&mut parent, a), root(&mut parent, b));
            parent[u as usize] = v;
            edges
                .entry(edge(a, b))
                .and_modify(|s| *s = None)
                .or_insert(Some(Side { a, b, normal }));
        }
    }
    let mut sides = edges.into_values().flatten().collect::<Vec<_>>();
    sides.sort_unstable_by_key(|s| (s.a, s.b));
    let cell = |v: DVec3| (v / limit).floor().as_i64vec3().to_array();
    let mut grid = HashMap::<[i64; 3], Vec<usize>>::new();
    let mut best = vec![(f64::INFINITY, usize::MAX); sides.len()];
    for (i, s) in sides.iter().enumerate() {
        let [x, y, z] = cell(s.center(m));
        let [a, b] = [s.a, s.b].map(|v| m.p[v as usize]);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(items) = grid.get(&[x + dx, y + dy, z + dz]) else {
                        continue;
                    };
                    if items.len() > 96 {
                        continue;
                    }
                    for &j in items {
                        let t = sides[j];
                        if s.normal.dot(t.normal) < 0.25
                            || root(&mut parent, s.a) != root(&mut parent, t.a)
                        {
                            continue;
                        }
                        let [c, d] = [t.b, t.a].map(|v| m.p[v as usize]);
                        let cost = (a - c).length_squared().max((b - d).length_squared());
                        let max_gap = limit.min(0.25 * a.distance(b).min(c.distance(d)));
                        if cost > max_gap * max_gap || (b - a).dot(d - c) <= 0. {
                            continue;
                        }
                        if cost < best[i].0 {
                            best[i] = (cost, j);
                        }
                        if cost < best[j].0 {
                            best[j] = (cost, i);
                        }
                    }
                }
            }
        }
        grid.entry([x, y, z]).or_default().push(i);
    }
    let mut pairs = Vec::new();
    for (i, &(cost, j)) in best.iter().enumerate() {
        if j < i && best[j].1 == i {
            let (s, t) = (sides[i], sides[j]);
            pairs.push((cost, [edge(s.a, t.b), edge(s.b, t.a)]));
        }
    }
    pairs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    // No se encadenan soldaduras. Dos vértices distintos comparten posición
    // solo si ambos aceptan a la misma pareja.
    let mut mate = vec![u32::MAX; m.p.len()];
    let mut result = Vec::new();
    for (_, pair) in pairs {
        if pair.iter().all(|&[a, b]| {
            a == b
                || ((mate[a as usize] == u32::MAX || mate[a as usize] == b)
                    && (mate[b as usize] == u32::MAX || mate[b as usize] == a))
        }) {
            for [a, b] in pair {
                if a != b {
                    mate[a as usize] = b;
                    mate[b as usize] = a;
                }
            }
            result.push(pair);
        }
    }
    result
}

fn touches(m: &Mesh, i: usize, j: usize) -> bool {
    let (a, b) = (m.tri(i), m.tri(j));
    // Una unión provisional puede aplastar otra cara. conflicts ya anula
    // esas uniones al comprobar el área. No son triángulos para intersecar.
    if cross(a).length_squared() <= 1e-40 || cross(b).length_squared() <= 1e-40 {
        return false;
    }
    Bounds::of(a).overlap(Bounds::of(b)) && face_contact(m.f[i], a, m.f[j], b)
}

fn conflicts(src: &Mesh, next: &Mesh) -> HashSet<u32> {
    let mut blocked = HashSet::new();
    let tree = MovingBvh::new(&Bvh::new(next));
    let mut counts = HashMap::<[u32; 2], (i32, u32)>::new();
    for (i, &f) in next.f.iter().enumerate() {
        for j in 0..3 {
            let (a, b) = (f[j], f[(j + 1) % 3]);
            let value = counts.entry(edge(a, b)).or_default();
            value.0 += if a < b { 1 } else { -1 };
            value.1 += 1;
        }
        let tri = next.tri(i);
        if tri == src.tri(i) && src.f[i] == f {
            continue;
        }
        let old = cross(src.tri(i));
        let new = cross(tri);
        if new.dot(old) < 0.2 * old.length_squared()
            || new.dot(old) < 0.85 * new.length() * old.length()
            || new.length_squared() <= 1e-40
        {
            blocked.extend(src.f[i]);
            continue;
        }
        tree.query(Bounds::of(tri), |j| {
            if j != i && touches(next, i, j) && !touches(src, i, j) {
                blocked.extend(src.f[i]);
                blocked.extend(src.f[j]);
            }
        });
    }
    for (e, (d, n)) in counts {
        if n > 2 || (n == 2 && d != 0) {
            blocked.extend(e);
        }
    }
    blocked
}

type Shift = Vec<[f32; 3]>;

fn align(source: &Mesh, gap_pct: f64, footprint: bool) -> Option<(Shift, usize, f64)> {
    let bounds = source.bounds();
    let diag = bounds.diag();
    if diag <= 1e-12 || gap_pct < 1e-6 {
        return None;
    }
    let mut ids = HashMap::<[u32; 3], u32>::new();
    let canonical = source
        .p
        .iter()
        .enumerate()
        .map(|(i, p)| *ids.entry(key(p.as_vec3().to_array())).or_insert(i as u32))
        .collect::<Vec<_>>();
    let m = Mesh {
        p: source.p.clone(),
        f: source
            .f
            .iter()
            .map(|f| f.map(|i| canonical[i as usize]))
            .collect(),
        ..Mesh::default()
    };
    let mut pairs = candidates(&m, diag * gap_pct / 100.);
    let mut fixed = HashSet::new();
    if footprint {
        fixed.extend(super::footprint::supports(&m));
    }
    for k in 0..3 {
        let used = m.f.iter().flatten().copied();
        let cmp = |&a: &u32, &b: &u32| m.p[a as usize][k].total_cmp(&m.p[b as usize][k]);
        fixed.insert(used.clone().min_by(cmp)?);
        fixed.insert(used.max_by(cmp)?);
    }
    pairs.retain(|pair| {
        pair.iter()
            .all(|&[a, b]| a == b || !(fixed.contains(&a) && fixed.contains(&b)))
    });
    for _ in 0..8 {
        if pairs.is_empty() {
            return None;
        }
        let mut next = Mesh {
            p: m.p.clone(),
            f: m.f.clone(),
            ..Mesh::default()
        };
        let mut merged = (0..m.p.len() as u32).collect::<Vec<_>>();
        let mut occupied = ids.clone();
        let mut bad = HashSet::new();
        for &[a, b] in pairs.iter().flatten() {
            if a == b || merged[b as usize] == a {
                continue;
            }
            let [u, v] = [a, b].map(|i| m.p[i as usize]);
            let p = if fixed.contains(&a) {
                u
            } else if fixed.contains(&b) {
                v
            } else {
                u.lerp(v, 0.5).as_vec3().as_dvec3()
            };
            let first = *occupied.entry(key(p.as_vec3().to_array())).or_insert(a);
            if first != a && first != b {
                bad.extend([a, b]);
                continue;
            }
            next.p[a as usize] = p;
            next.p[b as usize] = p;
            merged[b as usize] = a;
        }
        for f in &mut next.f {
            *f = f.map(|v| merged[v as usize]);
        }
        bad.extend(conflicts(&m, &next));
        let prev = pairs.len();
        pairs.retain(|pair| pair.iter().flatten().all(|v| !bad.contains(v)));
        if prev == pairs.len() {
            let max =
                m.p.iter()
                    .zip(&next.p)
                    .map(|(a, b)| a.distance(*b))
                    .fold(0., f64::max);
            let output = canonical
                .iter()
                .map(|&v| next.p[v as usize].as_vec3().to_array())
                .collect();
            return Some((output, pairs.len(), max / diag * 100.));
        }
    }
    None
}

pub(super) fn set_positions(part: &mut Part, p: Shift) {
    let data = &mut part.attrs.get_mut("POSITION").unwrap().1;
    data.bytes = p.iter().flatten().flat_map(|x| x.to_le_bytes()).collect();
    part.positions = p;
}

/// Esta rama no interviene en geometría con esqueleto, formas de mezcla,
/// límites entre materiales ni escenas que compartan la superficie.
pub(super) fn select(part: &mut Part, motion: &Motion, cfg: &Config) -> Result<Option<Plan>> {
    if cfg.seam_gap == 0.
        || part.skin.is_some()
        || !part.targets.is_empty()
        || motion.skins != 0
        || cfg.strategy != Strategy::Adaptive
        || part.indices.len() / 3 <= cfg.min_faces
        || cfg.ratio >= 1.
    {
        return Ok(None);
    }
    let src = quality::surface(&part.positions, &part.indices);
    let topology = Topology::from(&src);
    if topology.boundary == 0
        || topology.nonmanifold > 0
        || topology.degenerate > 0
        || topology.duplicate > 0
        || topology.inconsistent > 0
    {
        return Ok(None);
    }
    let Some((mut shift, mut pairs, mut max_shift_pct)) =
        align(&src, cfg.seam_gap, cfg.preserve_footprint)
    else {
        return Ok(None);
    };
    let mut repaired = quality::surface(&shift, &part.indices);
    let mut stitched = Topology::from(&repaired);
    for _ in 1..cfg.seam_rounds {
        let Some((next, added, _)) = align(&repaired, cfg.seam_gap, cfg.preserve_footprint) else {
            break;
        };
        let mesh = quality::surface(&next, &part.indices);
        let total = src
            .p
            .iter()
            .zip(&mesh.p)
            .map(|(a, b)| a.distance(*b))
            .fold(0., f64::max)
            / src.bounds().diag()
            * 100.;
        let top = Topology::from(&mesh);
        if total > cfg.seam_gap
            || top.boundary >= stitched.boundary
            || top.components != topology.components
            || top.duplicate + top.degenerate + top.inconsistent + top.nonmanifold != 0
        {
            break;
        }
        stitched = top;
        pairs += added;
        max_shift_pct = total;
        shift = next;
        repaired = mesh;
    }
    if stitched.boundary >= topology.boundary
        || stitched.components != topology.components
        || stitched.duplicate + stitched.degenerate + stitched.inconsistent + stitched.nonmanifold
            != 0
    {
        return Ok(None);
    }
    let contacts_before = quality::contacts(&src);
    let contacts_stitched = quality::contacts(&repaired);
    if contacts_stitched > contacts_before {
        return Ok(None);
    }
    let mut used = part.indices.clone();
    used.sort_unstable();
    used.dedup();
    let reference = Reference {
        tree: Bvh::new(&src),
        source: src,
        poses: vec![],
        topology: stitched,
        used,
    };
    let original = part.positions.clone();
    set_positions(part, shift);
    for safety in [0.98, 0.86, 0.72] {
        let conservative = Config {
            seam_gap: 0.,
            error: cfg.error * safety,
            max_silhouette: cfg.max_silhouette * safety,
            ..*cfg
        };
        let mut plan = part.select(0, 0, false, motion, &conservative, &[])?;
        if plan.record.triangles_in == plan.record.triangles_out {
            break;
        }
        let indices = plan
            .indices
            .iter()
            .map(|&i| plan.kept[i as usize])
            .collect::<Vec<_>>();
        let check = reference.check_positions(&indices, cfg, Some(&part.positions));
        if check.reason.is_some() {
            continue;
        }
        let r = &mut plan.record;
        r.before = topology;
        r.contacts_before = contacts_before;
        r.repair = Some(Repair {
            pairs,
            max_shift_pct,
            stitched,
            contacts_stitched,
        });
        r.attempts.last_mut().unwrap().metrics = check.stats;
        return Ok(Some(plan));
    }
    set_positions(part, original);
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::dvec3;

    #[test]
    fn refuses_disconnected_strips_and_honours_the_distance_limit() {
        // Dos hojas paralelas muy próximas pertenecen a piezas diferentes.
        let mut m = Mesh::default();
        for z in [0., 1e-5] {
            m.p.extend([
                dvec3(0., 0., z),
                dvec3(1., 0., z),
                dvec3(1., 1., z),
                dvec3(0., 1., z),
            ]);
        }
        m.f = vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
        assert!(align(&m, 0.2, false).is_none());
        assert!(align(&m, 0., false).is_none());
    }

    #[test]
    fn stitches_a_slit_but_keeps_open_perimeter_and_texture_vertices() {
        // Un cuadrado de ancho dos. La mitad de arriba tiene una grieta
        // desde (1,1) hasta el borde superior, con dos extremos UV.
        let m = Mesh {
            p: vec![
                dvec3(0., 0., 0.),
                dvec3(1., 0., 0.),
                dvec3(2., 0., 0.),
                dvec3(0., 1., 0.),
                dvec3(1., 1., 0.),
                dvec3(2., 1., 0.),
                dvec3(0., 2., 0.),
                dvec3(0.9995, 2., 0.),
                dvec3(1.0005, 2., 0.),
                dvec3(2., 2., 0.),
            ],
            f: vec![
                [0, 1, 4],
                [4, 3, 0],
                [1, 2, 5],
                [5, 4, 1],
                [3, 4, 7],
                [7, 6, 3],
                [4, 5, 9],
                [9, 8, 4],
            ],
            ..Mesh::default()
        };
        assert!(align(&m, 0.01, false).is_none());
        let (p, pairs, delta) = align(&m, 0.1, false).unwrap();
        assert_eq!(pairs, 1);
        assert!(delta > 0. && delta < 0.05);
        assert_eq!(p.len(), 10);
        assert_eq!(p[7], p[8]);
        assert!((p[7][0] - 1.).abs() < 0.0006 && p[7][1] == 2.);
        let out = quality::surface(&p, &m.f.into_iter().flatten().collect::<Vec<_>>());
        assert_eq!(Topology::from(&out).boundary, 8);
        assert_eq!(quality::contacts(&out), 0);
    }

    #[test]
    fn collapsed_face_during_trial_never_has_an_opposite_vertex() {
        let t = [DVec3::ZERO, DVec3::X, DVec3::Y];
        assert!(!face_contact(
            [0, 1, 2],
            t,
            [1, 0, 1],
            [DVec3::X, DVec3::ZERO, DVec3::X]
        ));
        assert!(!face_contact([1, 1, 1], t, [0, 1, 2], t));
    }
}

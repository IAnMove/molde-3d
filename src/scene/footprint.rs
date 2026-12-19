//! Conservación de la envolvente convexa en XZ local para colisiones verticales.
//! La decisión se toma sobre vértices referenciados. No depende del orden de
//! las caras ni del número de duplicados en una costura.
use crate::mesh::Mesh;
use glam::DVec2;

fn hull(mut points: Vec<(DVec2, u32)>) -> Vec<u32> {
    points.sort_unstable_by(|a, b| {
        a.0.x
            .total_cmp(&b.0.x)
            .then_with(|| a.0.y.total_cmp(&b.0.y))
            .then_with(|| a.1.cmp(&b.1))
    });
    points.dedup_by(|a, b| a.0 == b.0);
    if points.len() < 3 {
        return points.into_iter().map(|(_, i)| i).collect();
    }
    let mut ids = Vec::new();
    let mut side = Vec::<(DVec2, u32)>::new();
    for _ in 0..2 {
        side.clear();
        for &(q, id) in &points {
            while side.len() >= 2 {
                let b = side[side.len() - 1].0;
                let a = side[side.len() - 2].0;
                if (b - a).perp_dot(q - b) > 0. {
                    break;
                }
                side.pop();
            }
            side.push((q, id));
        }
        side.pop();
        ids.extend(side.iter().map(|p| p.1));
        points.reverse();
    }
    ids
}

fn projected(m: &Mesh) -> Vec<(DVec2, u32)> {
    let mut used = vec![false; m.p.len()];
    let mut points = Vec::new();
    for &i in m.f.iter().flatten() {
        if !std::mem::replace(&mut used[i as usize], true) {
            let v = m.p[i as usize];
            points.push((DVec2::new(v.x, v.z), i));
        }
    }
    points
}

pub(super) fn supports(m: &Mesh) -> Vec<u32> {
    let points = projected(m);
    let mut ids = hull(points.clone());
    // Un importador que cuantiza las posiciones puede exponer puntos
    // interiores muy próximos al contorno. Conservamos también esos apoyos.
    let min = points
        .iter()
        .map(|p| p.0)
        .fold(DVec2::splat(f64::INFINITY), DVec2::min);
    let max = points
        .iter()
        .map(|p| p.0)
        .fold(DVec2::splat(f64::NEG_INFINITY), DVec2::max);
    let grid = (max - min).max(DVec2::splat(1e-30));
    for rounded in [true, false] {
        let q = points
            .iter()
            .map(|&(point, id)| {
                let u = ((point - min) / grid * 65535.).as_vec2();
                ((if rounded { u.round() } else { u.floor() }).as_dvec2(), id)
            })
            .collect();
        ids.extend(hull(q));
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

pub(super) fn outline(m: &Mesh) -> Vec<DVec2> {
    hull(projected(m))
        .into_iter()
        .map(|i| {
            let p = m.p[i as usize];
            DVec2::new(p.x, p.z)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_extremes_even_with_duplicates_and_collinear_points() {
        let points = [
            (0., 0.),
            (1., 0.),
            (0.5, 0.),
            (1., 1.),
            (0., 1.),
            (0., 1.),
            (0.3, 0.3),
        ];
        let ids = hull(
            points
                .iter()
                .enumerate()
                .map(|(i, &(x, y))| (DVec2::new(x, y), i as u32))
                .collect(),
        );
        assert_eq!(ids, vec![0, 1, 3, 4]);
    }
}

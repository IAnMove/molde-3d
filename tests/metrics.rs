use anyhow::Result;
use glam::DVec3;
use molde::{
    analysis::{Analysis, Graph},
    mesh::{Mesh, Surface},
    metrics::{self, Protocol, Verdict},
    samples::{Sample, generate},
    spatial::Bvh,
};

fn sheet(z: f64) -> Result<Mesh> {
    let mut m = Mesh {
        p: vec![DVec3::ZERO, DVec3::X, DVec3::Y, DVec3::X + DVec3::Y]
            .into_iter()
            .map(|p| p + z * DVec3::Z)
            .collect(),
        ..Default::default()
    };
    m.face([0, 1, 2], Surface::default());
    m.face([1, 3, 2], Surface::default());
    m.finish()
}

#[test]
fn parallel_and_reversed_surfaces() -> Result<()> {
    let m = sheet(0.)?;
    let a = Analysis::new(&m);
    let p = Protocol {
        samples: 1111,
        bound_cells: 5000,
        ..Default::default()
    };
    let mut t = sheet(0.125)?;
    let v = metrics::evaluate(&m, &a, &t, 0.13, p)?.scores;
    assert!((v.hausdorff - 0.125).abs() < 1e-10);
    let w = v.envelope.location.expect("coordenadas del peor testigo");
    assert!(
        (DVec3::from_array(w.point).distance(DVec3::from_array(w.nearest)) - v.hausdorff).abs()
            < 1e-10
    );
    assert!(w.face < m.f.len() && w.opposite_face < t.f.len());
    assert!((v.chamfer - 0.125).abs() < 1e-10);
    assert_eq!(v.envelope.verdict, Verdict::Within);
    assert_eq!(v.normal_deg, 0.);
    assert!(v.volume_change_pct.is_none());
    for face in &mut t.f {
        face.swap(1, 2);
    }
    let v = metrics::evaluate(&m, &a, &t, 0.1, p)?.scores;
    assert_eq!(v.envelope.verdict, Verdict::Exceeded);
    assert_eq!(v.normal_deg, 180.);
    Ok(())
}

#[test]
fn equality_and_inconclusive_bound() -> Result<()> {
    let m = generate(Sample::Rounded, 8, 90)?;
    let a = Analysis::new(&m);
    let p = Protocol {
        samples: 2000,
        bound_cells: 1,
        ..Default::default()
    };
    let v = metrics::evaluate(&m, &a, &m, 0.01, p)?.scores;
    assert!(v.hausdorff < 1e-12 && v.chamfer < 1e-12 && v.normal_deg < 1e-5);
    assert_eq!(v.silhouette_loss_pct, 0.);
    assert_eq!(v.silhouette_per_view_pct.len(), 9);
    assert_eq!(v.envelope.verdict, Verdict::Unresolved);
    assert!(v.topology_compatible);
    Ok(())
}
#[test]
fn self_intersection_and_bow_tie() -> Result<()> {
    let mut m = sheet(0.)?;
    m.p.extend([
        DVec3::new(0.2, 0.2, -1.),
        DVec3::new(0.2, 0.2, 1.),
        DVec3::new(0.4, 0.2, 1.),
    ]);
    m.face([4, 5, 6], Surface::default());
    let a = Analysis::new(&m);
    assert_eq!(a.topology.intersections, 1);
    m.f[2] = [0, 4, 5];
    assert_eq!(Graph::build(&m).topology.nonmanifold_vertices, 1);
    m.f[2] = [0, 1, 4];
    m.face([1, 0, 5], Surface::default());
    assert_eq!(Graph::build(&m).topology.nonmanifold_edges, 1);
    Ok(())
}
#[test]
fn nearest_matches_full_search() -> Result<()> {
    let m = generate(Sample::Washer, 7, 0)?;
    let tree = Bvh::new(&m);
    for i in -10..20 {
        let p = DVec3::new(i as f64 * 0.07, 0.12, 0.15);
        let reference = (0..m.f.len())
            .map(|i| molde::spatial::closest(p, m.tri(i)).0.distance_squared(p))
            .fold(f64::INFINITY, f64::min);
        assert!((tree.nearest(&m, p).d2 - reference).abs() < 1e-12);
    }
    Ok(())
}

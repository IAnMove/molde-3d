use anyhow::Result;
use molde::{
    analysis::{Analysis, Graph},
    metrics::{Protocol, evaluate},
    reconstruct::{self, Method, Params},
    samples::{SEED, Sample, generate},
};

#[test]
fn voxel_rebuilds_an_annulus_and_describes_the_risk() -> Result<()> {
    let m = generate(Sample::Flange, 16, SEED)?;
    let a = Analysis::new(&m);
    let params = Params {
        budget: 576,
        ..Params::default()
    };
    let r = reconstruct::build(&m, &a, Method::Voxel, params)?;
    assert!(r.steps.route.starts_with("Vóxeles"));
    assert!(
        r.steps
            .notes
            .iter()
            .any(|note| note.contains("voxelización"))
    );
    assert!(r.mesh.f.len() <= params.budget);
    let output = Analysis::new(&r.mesh);
    assert!(output.topology.clean());
    assert_eq!(output.topology.genus, Some(1));
    assert_eq!(output.topology.boundary_edges, 0);
    Ok(())
}

#[test]
fn planes_to_twelve_triangles() -> Result<()> {
    let m = generate(Sample::Box, 20, SEED)?;
    let a = Analysis::new(&m);
    let params = Params {
        budget: 12,
        ..Default::default()
    };
    for method in [Method::Planar, Method::Charts, Method::Mold] {
        let r = reconstruct::build(&m, &a, method, params)?;
        println!("{method:?} {:?}", r.steps);
        let eval = evaluate(&m, &a, &r.mesh, 0.001, Protocol::default())?;
        assert_eq!(r.mesh.f.len(), 12);
        assert!(eval.scores.hausdorff < 1e-10);
        assert!(eval.scores.topology_compatible);
    }
    Ok(())
}

#[test]
fn solids_and_rotational_profiles() -> Result<()> {
    let p = Params {
        budget: 1500,
        ..Default::default()
    };
    for s in [
        Sample::Washer,
        Sample::Flange,
        Sample::Rounded,
        Sample::Sphere,
        Sample::Console,
        Sample::Cabinet,
    ] {
        let mesh = generate(s, 20, SEED)?;
        let a = Analysis::new(&mesh);
        let result = reconstruct::build(&mesh, &a, Method::Mold, p)?;
        let e = evaluate(
            &mesh,
            &a,
            &result.mesh,
            p.limit(&mesh),
            Protocol {
                samples: 2000,
                ..Default::default()
            },
        )?;
        println!(
            "{s:?} {} -> {} H {:.4}% C {:.4}% {:?} clean {} fit {:?}",
            mesh.f.len(),
            result.mesh.f.len(),
            e.scores.hausdorff_pct,
            e.scores.chamfer_pct,
            result.steps,
            e.topology.clean(),
            a.fits
                .solids
                .iter()
                .map(Option::is_some)
                .collect::<Vec<_>>()
        );
        assert!(e.scores.topology_compatible, "{:?}", e.topology);
        assert!(result.mesh.f.len() <= p.budget, "{s:?}");
        assert!(
            result.steps.route.contains("revolución") || result.steps.route.contains("Ajuste"),
            "{s:?}"
        );
        assert!(e.scores.hausdorff_pct < 1.5);
    }
    Ok(())
}

#[test]
fn adaptive_projection_is_not_qem() -> Result<()> {
    let m = generate(Sample::Relief, 20, SEED)?;
    let a = Analysis::new(&m);
    let p = Params {
        budget: 550,
        tolerance_pct: 0.15,
        ..Default::default()
    };
    let c = reconstruct::build(&m, &a, Method::Charts, p)?;
    let c2 = reconstruct::build(&m, &a, Method::Charts, p)?;
    assert_eq!(c.mesh.f, c2.mesh.f);
    assert_eq!(c.mesh.p, c2.mesh.p);
    let r = reconstruct::build(&m, &a, Method::Hybrid, p)?;
    let b = reconstruct::build(&m, &a, Method::Qem, p)?;
    println!(
        "Parches {:?}, híbrido {:?}, QEM {:?}",
        c.steps, r.steps, b.steps
    );
    for mesh in [&c.mesh, &r.mesh, &b.mesh] {
        let t = Graph::build(mesh).topology;
        assert_eq!(t.boundary_loops, 1);
        assert!(t.triangles <= p.budget);
    }
    assert!(c.steps.inserted > 0);
    assert_ne!(c.mesh.f, b.mesh.f);
    assert!(r.steps.projected > 0);
    Ok(())
}

#[test]
fn does_not_fill_hole_in_planar_annulus() -> Result<()> {
    let m = generate(Sample::Washer, 12, SEED)?;
    let a = Analysis::new(&m);
    assert_eq!(a.features.cylinders, 2);
    assert_eq!(a.features.planar_regions, 2);
    let r = reconstruct::build(&m, &a, Method::Planar, Params::default())?;
    let t = Analysis::new(&r.mesh).topology;
    assert!(t.clean() && t.genus == Some(1));
    assert!(r.mesh.f.len() < m.f.len());
    Ok(())
}

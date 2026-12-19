use anyhow::Result;
use glam::{DMat3, DVec3};
use molde::{
    analysis::Analysis,
    experiment::{self, Source},
    io,
    metrics::{Protocol, evaluate},
    reconstruct::{self, Method, Params, bake},
    samples::{SEED, Sample, generate},
};
use std::fs;

fn protocol() -> Protocol {
    Protocol {
        samples: 2048,
        resolution: 128,
        ..Default::default()
    }
}

#[test]
fn guarded_collapse_keeps_hole_under_odd_budget() -> Result<()> {
    let m = generate(Sample::Washer, 12, SEED)?;
    let a = Analysis::new(&m);
    let params = Params {
        budget: 167,
        ..Default::default()
    };
    let build = || reconstruct::build(&m, &a, Method::Guard, params);
    let r = build()?;
    let t = Analysis::new(&r.mesh).topology;
    assert_eq!(t.triangles, 166);
    assert!(t.clean() && t.genus == Some(1) && t.boundary_edges == 0 && t.volume.is_some());
    let repeat = build()?;
    assert_eq!(r.mesh.f, repeat.mesh.f);
    assert_eq!(r.mesh.p, repeat.mesh.p);
    Ok(())
}

#[test]
fn apply_and_reimport_atlas() -> Result<()> {
    let mut src = Source::example(Sample::Rounded, 16, SEED)?;
    for mat in &mut src.mesh.materials {
        mat.metallic_roughness = None;
        mat.metallic = 0.172;
        mat.roughness = 0.741;
    }
    let params = Params {
        budget: 600,
        ..Default::default()
    };
    let mut low = reconstruct::build(&src.mesh, &src.analysis, Method::Mold, params)?.mesh;
    let before = low.surface.clone();
    let atlas = bake::atlas(&src.mesh, &src.analysis, &low, 256)?;
    assert_eq!(atlas.p, low.p);
    assert_eq!(atlas.f, low.f);
    assert!(atlas.surface.iter().all(|s| s.uv.is_some_and(|u| {
        u.iter()
            .all(|v| v.min_element() >= 0. && v.max_element() <= 1.)
    })));
    assert!(low.surface.iter().zip(&before).all(|(a, b)| a.uv == b.uv));
    assert!(bake::atlas(&src.mesh, &src.analysis, &low, 16).is_err());
    let blob = io::glb(&atlas)?;
    let gltf = gltf::Gltf::from_slice(&blob)?;
    let primitive = gltf.meshes().next().unwrap().primitives().next().unwrap();
    let pos = primitive.get(&gltf::Semantic::Positions).unwrap().count();
    let tangents = primitive
        .reader(|_| gltf.blob.as_deref())
        .read_tangents()
        .unwrap()
        .collect::<Vec<_>>();
    assert_eq!(pos, tangents.len());
    assert!(pos < 3 * low.f.len());
    assert!(
        tangents
            .iter()
            .all(|&[x, y, z, w]| (x * x + y * y + z * z - 1.).abs() < 1e-4 && w.abs() == 1.)
    );
    let dir = std::path::Path::new("target/fixtures/atlas");
    fs::create_dir_all(dir)?;
    let file = dir.join("result.glb");
    fs::write(&file, &blob)?;
    low = io::load(&file)?;
    let mat = &low.materials[low.surface[0].mat as usize];
    assert!(mat.albedo.is_some() && mat.normal.is_some());
    assert!(mat.metallic_roughness.is_none());
    assert_eq!((mat.metallic, mat.roughness), (0.172, 0.741));
    let (_, compact) = io::encode_glb(&atlas, true)?;
    assert_eq!(compact.textures, 2);
    let mut mapped = src.mesh.clone();
    let mut image = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 170, 23, 255]));
    image.put_pixel(1, 0, image::Rgba([255, 15, 235, 255]));
    let idx = mapped.surface[0].mat as usize;
    mapped.materials[idx].metallic_roughness = Some(molde::mesh::Texture::from_png(image)?);
    let textured = bake::atlas(&mapped, &src.analysis, &low, 256)?;
    assert!(textured.materials[0].metallic_roughness.is_some());
    let (_, extended) = io::encode_glb(&textured, true)?;
    assert_eq!(extended.textures, 3);
    assert_eq!(extended.rgba8_bytes - compact.rgba8_bytes, 4 * 256 * 256);
    let scores = evaluate(
        &src.mesh,
        &src.analysis,
        &low,
        params.limit(&src.mesh),
        protocol(),
    )?
    .scores;
    assert!(scores.topology_compatible);
    assert!(scores.albedo_mae_pct.unwrap() < 0.5);
    assert!(scores.shading_normal_deg < 3., "{scores:?}");
    let file = dir.join("result.obj");
    io::save(&file, &low)?;
    let again = io::load(&file)?;
    assert_eq!(low.f.len(), again.f.len());
    assert!(again.textured());
    Ok(())
}

#[test]
fn fit_uses_welded_baseline_and_preserves_connectivity() -> Result<()> {
    let src = Source::example(Sample::Rounded, 12, SEED)?;
    let p = Params {
        budget: 252,
        ..Default::default()
    };
    let baseline = experiment::run(&src, Method::Update, p, protocol())?;
    let trial = experiment::run(&src, Method::Fit, p, protocol())?;
    assert_eq!(baseline.mesh.f, trial.mesh.f);
    assert_eq!(trial.report.steps.seed_triangles, trial.mesh.f.len());
    assert!(trial.report.steps.route.starts_with("QEM libre"));
    assert!(trial.report.result.intersections <= baseline.report.result.intersections);
    Ok(())
}

#[test]
fn imported_oriented_block_is_fitted_without_fixture_metadata() -> Result<()> {
    let mut m = generate(Sample::Rounded, 18, 37)?;
    let r = DMat3::from_rotation_x(0.27) * DMat3::from_rotation_y(0.452);
    for p in &mut m.p {
        *p = r * *p + DVec3::new(1.6, -1.7, 0.2);
    }
    for s in &mut m.surface {
        s.normals = None;
        s.uv = None;
    }
    let path = std::path::Path::new("target/fixtures/tilted/anonymous.glb");
    io::save(path, &m)?;
    let src = Source::file(path)?;
    assert!(src.info.sample.is_none());
    let trial = experiment::run(&src, Method::Mold, Params::default(), protocol())?;
    assert!(
        trial.report.steps.route.starts_with("Ajuste"),
        "{:?}",
        trial.report.steps
    );
    assert!(trial.report.observed_pass, "{:?}", trial.report.scores);
    Ok(())
}

#[test]
fn reports_keep_equal_schema_and_exclude_failed_and_matched_rows() -> Result<()> {
    let src = Source::example(Sample::Box, 7, SEED)?;
    let p = Params {
        budget: 12,
        ..Default::default()
    };
    let mut row = experiment::run(&src, Method::Mold, p, protocol())?.report;
    let mut fail = row.clone();
    fail.method = Some(Method::Charts);
    fail.observed_pass = false;
    let mut matched = row.clone();
    matched.method = Some(Method::Qem);
    matched.matched_to = Some(Method::Mold);
    row.source.name = "=SUM(A1)".to_string();
    let rows = [row, fail, matched];
    let dir = std::path::Path::new("target/fixtures/frontier");
    experiment::write_reports(dir, &rows)?;
    experiment::write_frontier(dir, &rows, 1., 5.)?;
    let csv = fs::read_to_string(dir.join("frontier.csv"))?;
    assert!(
        csv.contains("'=SUM(A1)")
            && csv.contains(",observed,12,12,")
            && csv.contains("none_observed")
    );
    assert_eq!(csv.lines().count(), 3);
    for s in [&csv, &fs::read_to_string(dir.join("report.csv"))?] {
        let columns = |line: &str| {
            1 + line
                .split('"')
                .step_by(2)
                .map(|p| p.matches(',').count())
                .sum::<usize>()
        };
        let n = columns(s.lines().next().unwrap());
        assert!(s.lines().all(|l| columns(l) == n), "{s}");
    }
    Ok(())
}

#[test]
fn cells_are_deterministic_and_measure_invalid_parameters() -> Result<()> {
    let m = generate(Sample::Sphere, 12, 76)?;
    let a = Analysis::new(&m);
    let p = Params {
        budget: 280,
        ..Default::default()
    };
    let trial = reconstruct::build(&m, &a, Method::Cells, p)?;
    let repeat = reconstruct::build(&m, &a, Method::Cells, p)?;
    assert_eq!(trial.mesh.f, repeat.mesh.f);
    assert_eq!(trial.mesh.p, repeat.mesh.p);
    assert!(trial.mesh.f.len() < m.f.len());
    assert!(Analysis::new(&trial.mesh).topology.clean());
    assert!(Params { budget: 0, ..p }.validate().is_err());
    assert!(
        Params {
            tolerance_pct: f64::NAN,
            ..p
        }
        .validate()
        .is_err()
    );
    assert!(
        Protocol {
            resolution: 0,
            ..protocol()
        }
        .validate()
        .is_err()
    );
    Ok(())
}

use anyhow::Result;
use molde::{
    experiment::{self, Batch, Source},
    metrics::Protocol,
    reconstruct::{Method, Params},
    samples::{SEED, Sample},
    search::{self, Goal},
};

fn protocol() -> Protocol {
    Protocol {
        samples: 2048,
        resolution: 128,
        ..Default::default()
    }
}

#[test]
fn shared_prefix_reproduces_independent_computations_in_unsorted_order() -> Result<()> {
    let src = Source::example(Sample::Rounded, 13, 456)?;
    let min = Params {
        budget: 90,
        ..Default::default()
    };
    let batch = Batch::prepare(&src, Method::Exchange, min)?;
    assert!(batch.shared_ms.is_some());
    for (m, n) in [
        (Method::Polish, 321),
        (Method::Exchange, 142),
        (Method::Peak, 142),
        (Method::Prune, 142),
        (Method::Contour, 142),
        (Method::Orient, 320),
        (Method::Align, 320),
        (Method::Guard, 1096),
        (Method::Guard, 90),
    ] {
        let p = Params { budget: n, ..min };
        let separate = experiment::run(&src, m, p, protocol())?;
        if matches!(m, Method::Peak | Method::Prune | Method::Contour) {
            assert!(separate.report.result.clean());
        }
        let shared = batch.run(&src, m, p, protocol(), None)?;
        assert_eq!(separate.mesh.f, shared.mesh.f);
        assert!(separate.mesh.p == shared.mesh.p);
        assert!(separate.normalized == shared.normalized);
        assert_eq!(
            separate.report.scores.hausdorff_pct,
            shared.report.scores.hausdorff_pct
        );
    }
    Ok(())
}

#[test]
fn normals_keep_the_same_connectivity_and_decline_a_zero_tolerance() -> Result<()> {
    let src = Source::example(Sample::Rounded, 12, 73191)?;
    let fine = Protocol {
        samples: 12288,
        resolution: 224,
        bound_cells: 1_500_000,
        ..protocol()
    };
    for (prior, oriented) in [
        (Method::Polish, Method::Orient),
        (Method::Contour, Method::Align),
    ] {
        let p = Params {
            budget: 420,
            tolerance_pct: 1.5,
            ..Params::default()
        };
        let base = experiment::run(&src, prior, p, fine)?;
        let refined = experiment::run(&src, oriented, p, fine)?;
        assert_eq!(base.mesh.f, refined.mesh.f);
        assert_eq!(base.mesh.p.len(), refined.mesh.p.len());
        assert!(refined.report.scores.topology_compatible);
        assert!(refined.report.result.clean());
        if refined.mesh.p != base.mesh.p {
            assert!(refined.report.steps.route.contains("normales geométricas"));
            assert_eq!(
                refined.report.scores.envelope.verdict,
                molde::metrics::Verdict::Within
            );
            assert!(refined.mesh.p.iter().all(|p| p.as_vec3().as_dvec3() == *p));
        }
        let zero = Params {
            tolerance_pct: 0.,
            ..p
        };
        let original = experiment::run(&src, prior, zero, protocol())?;
        let skipped = experiment::run(&src, oriented, zero, protocol())?;
        assert_eq!(original.normalized, skipped.normalized);
        assert!(
            skipped
                .report
                .steps
                .notes
                .iter()
                .any(|s| s.contains("Ajuste de normales omitido"))
        );
    }
    Ok(())
}

#[test]
fn pruning_stays_within_the_original_envelope_and_can_decline() -> Result<()> {
    let src = Source::example(Sample::Rounded, 14, SEED)?;
    let p = Params {
        budget: 1200,
        tolerance_pct: 1.0,
        detail: 0.35,
        ..Default::default()
    };
    let fine = Protocol {
        samples: 12511,
        seed: 41417,
        resolution: 256,
        bound_cells: 1_500_000,
    };
    let baseline = experiment::run(&src, Method::Peak, p, fine)?;
    let smaller = experiment::run(&src, Method::Prune, p, fine)?;
    let contours = experiment::run(&src, Method::Contour, p, fine)?;
    assert!(contours.report.result.clean());
    assert!(contours.report.scores.topology_compatible);
    assert_eq!(
        contours.report.scores.envelope.verdict,
        molde::metrics::Verdict::Within
    );
    assert!(contours.mesh.f.len() < baseline.mesh.f.len());
    assert!(contours.report.steps.route.contains("silueta"));
    assert!(smaller.report.result.clean());
    assert!(smaller.report.scores.topology_compatible);
    assert_eq!(
        smaller.report.scores.envelope.verdict,
        molde::metrics::Verdict::Within
    );
    assert!(
        smaller.mesh.f.len() < baseline.mesh.f.len(),
        "{:?}",
        smaller.report.steps
    );
    let strict = Params {
        tolerance_pct: 0.,
        ..p
    };
    let first = experiment::run(&src, Method::Peak, strict, protocol())?;
    let unchanged = experiment::run(&src, Method::Prune, strict, protocol())?;
    assert_eq!(first.normalized, unchanged.normalized);
    assert!(!unchanged.report.passes());
    Ok(())
}

#[test]
fn generated_positions_are_measured_at_export_precision() -> Result<()> {
    let src = Source::example(Sample::Rounded, 9, SEED)?;
    let first = experiment::run(&src, Method::Mold, Params::default(), protocol())?;
    let mut at_f32 = first.mesh.clone();
    for p in &mut at_f32.p {
        *p = p.as_vec3().as_dvec3();
    }
    let actual = molde::metrics::evaluate(
        &src.mesh,
        &src.analysis,
        &at_f32,
        Params::default().limit(&src.mesh),
        protocol(),
    )?;
    assert_eq!(first.report.scores.hausdorff, actual.scores.hausdorff);
    assert_eq!(first.report.scores.chamfer, actual.scores.chamfer);
    let mut remote = first.mesh.clone();
    for p in &mut remote.p {
        *p += glam::DVec3::splat(1e12);
    }
    // Los vértices del objeto caben en la misma celda de f32. No dar
    // por válido un GLB que quedaría vacío tras reimportarlo.
    let result = experiment::measure(
        &src,
        remote,
        Some(Method::Mold),
        Params::default(),
        protocol(),
        Default::default(),
        0.,
    );
    assert!(
        result
            .err()
            .is_some_and(|e| e.to_string().contains("precisión"))
    );
    Ok(())
}

#[test]
fn search_enforces_more_than_just_distance_and_reports_all_attempts() -> Result<()> {
    let src = Source::example(Sample::Rounded, 15, SEED)?;
    let p = Params {
        budget: 1000,
        tolerance_pct: 0.5,
        ..Default::default()
    };
    let goal = Goal {
        rounds: 5,
        max_normal: 8.,
        max_silhouette: 2.,
        alternate: false,
    };
    let trial = search::optimize(&src, Method::Mold, p, protocol(), Some(256), goal)?;
    let trace = trial.report.search.as_ref().unwrap();
    assert!(trace.accepted, "{trace:?}");
    assert!(trace.probes.len() > 1 && trace.probes.len() <= goal.rounds);
    assert_eq!(
        trace
            .probes
            .iter()
            .filter(|x| x.accepted)
            .map(|p| p.triangles)
            .min(),
        Some(trial.mesh.f.len())
    );
    assert_eq!(trial.report.atlas_size, Some(256));
    let failure = search::optimize(
        &src,
        Method::Mold,
        p,
        protocol(),
        None,
        Goal {
            max_normal: 0.,
            ..goal
        },
    )?;
    assert!(!failure.report.search.unwrap().accepted);
    let unresolved = search::optimize(
        &src,
        Method::Mold,
        p,
        Protocol {
            bound_cells: 1,
            ..protocol()
        },
        None,
        goal,
    )?;
    assert!(!unresolved.report.search.unwrap().accepted);
    let incomplete = experiment::run(
        &src,
        Method::Mold,
        p,
        Protocol {
            bound_cells: 1,
            ..protocol()
        },
    )?;
    assert!(incomplete.report.observed_pass);
    assert!(
        !incomplete.report.passes(),
        "Una cota pedida y sin resolver requiere revisión"
    );
    assert!(
        search::optimize(
            &src,
            Method::Mold,
            p,
            protocol(),
            None,
            Goal { rounds: 1, ..goal }
        )
        .is_err()
    );
    Ok(())
}

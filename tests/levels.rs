use anyhow::Result;
use glam::Vec2;
use image::{Rgba, RgbaImage};
use molde::{
    experiment::{self, Source},
    io,
    lod::Level,
    mesh::Texture,
    metrics::Protocol,
    reconstruct::{self, Method, Params},
    samples::{SEED, Sample},
};

#[test]
fn levels_use_independent_budgets_and_reimport_exact_buffers() -> Result<()> {
    let source = Source::example(Sample::Rounded, 13, SEED)?;
    let blob = io::glb(&source.mesh)?;
    let src = Source::from_glb("rounded.glb".to_string(), &blob)?;
    assert_eq!(src.mesh.f.len(), source.mesh.f.len());
    assert_eq!(src.info.input_file_bytes, Some(blob.len() as u64));
    let input = src.mesh.p.clone();
    let mut budget = src.mesh.f.len();
    let mut error = 0.;
    let mut previous = usize::MAX;
    for level in Level::ALL {
        let p = level.preset(&src);
        assert!(p.params.budget < budget && p.params.tolerance_pct > error);
        assert_eq!(p.atlas, None);
        budget = p.params.budget;
        error = p.params.tolerance_pct;
        let t = experiment::run(
            &src,
            Method::Mold,
            p.params,
            Protocol {
                samples: 2048,
                resolution: 128,
                ..Default::default()
            },
        )?;
        let data = t.normalized.as_ref().unwrap();
        assert_eq!(data.len(), t.report.result_glb_bytes);
        let mesh = io::from_glb(data)?;
        assert_eq!(mesh.f.len(), t.report.result.triangles);
        assert!(mesh.f.len() <= previous);
        previous = mesh.f.len();
        assert!(t.report.scores.topology_compatible);
    }
    assert_eq!(src.mesh.p, input);
    Ok(())
}

#[test]
fn buffer_rejects_external_resources_and_garbage() -> Result<()> {
    let json=br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"https://example.invalid/data.bin","byteLength":3}]}"#;
    let container = gltf::binary::Glb {
        header: gltf::binary::Header {
            magic: *b"glTF",
            version: 2,
            length: 0,
        },
        json: std::borrow::Cow::Borrowed(json),
        bin: None,
    };
    let bytes = container.to_vec()?;
    assert!(io::from_glb(&bytes).is_err());
    assert!(io::from_glb(&[]).is_err());
    assert!(io::from_glb(&bytes[..bytes.len() / 2]).is_err());
    Ok(())
}

#[test]
fn polish_and_exchange_do_not_puncture_a_clean_solid() -> Result<()> {
    let source = Source::example(Sample::Washer, 11, 101)?;
    for method in [Method::Polish, Method::Exchange] {
        let p = Params {
            budget: 255,
            tolerance_pct: 0.6,
            ..Default::default()
        };
        let t = experiment::run(
            &source,
            method,
            p,
            Protocol {
                samples: 2048,
                resolution: 128,
                ..Default::default()
            },
        )?;
        assert!(t.report.result.clean() && t.report.scores.topology_compatible);
        assert!(t.report.result.triangles <= 255);
        assert_eq!(t.report.result.genus, Some(1));
        assert_eq!(t.report.result.boundary_edges, 0);
        let repeated = reconstruct::build(&source.mesh, &source.analysis, method, p)?;
        assert_eq!(t.mesh.f, repeated.mesh.f);
        assert_eq!(t.mesh.p, repeated.mesh.p);
        if method == Method::Exchange {
            assert_eq!(
                t.mesh.f.len(),
                t.report.steps.seed_triangles + 2 * t.report.steps.inserted
            );
        }
    }
    Ok(())
}

#[test]
fn bilinear_sampling_wraps_at_the_seam() -> Result<()> {
    let data = RgbaImage::from_fn(2, 1, |x, _| Rgba([255 * x as u8, 0, 50, 255]));
    let t = Texture::from_png(data)?;
    assert_eq!(t.bilinear(Vec2::new(0.25, 0.5)), [0, 0, 50, 255]);
    assert_eq!(t.bilinear(Vec2::new(-0.25, 0.5)), [255, 0, 50, 255]);
    assert_eq!(t.bilinear(Vec2::ZERO), [128, 0, 50, 255]);
    assert_eq!(t.bilinear(Vec2::ONE), t.bilinear(Vec2::ZERO));
    Ok(())
}

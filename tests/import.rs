use anyhow::Result;
use molde::{
    analysis::Analysis,
    io,
    samples::{self, SEED, Sample},
};
use std::{fs, path::PathBuf};

fn work(name: &str) -> PathBuf {
    let p = PathBuf::from("target").join("fixtures").join(name);
    fs::create_dir_all(&p).unwrap();
    p
}
#[test]
fn topology_of_generated_objects() -> Result<()> {
    for sample in Sample::ALL {
        let m = samples::generate(sample, 10, SEED)?;
        let a = Analysis::new(&m);
        let t = &a.topology;
        println!("{sample:?} {t:?}\n{:?}", a.features);
        assert!(t.clean(), "{sample:?} {t:?}");
        assert_eq!(t.degenerate_removed, 0);
        assert_eq!(
            t.genus,
            Some(usize::from(matches!(
                sample,
                Sample::Washer | Sample::Flange
            )))
        );
        assert_eq!(t.boundary_loops, usize::from(sample == Sample::Relief));
        assert_eq!(t.volume.is_some(), sample != Sample::Relief);
        if sample == Sample::Box {
            assert_eq!(a.features.planar_regions, 6);
            assert!((t.volume.unwrap() - 6.75).abs() < 1e-8);
        }
    }
    Ok(())
}
#[test]
fn obj_glb_roundtrip() -> Result<()> {
    let dir = work("export");
    let m = samples::generate(Sample::Flange, 9, SEED)?;
    for ext in ["glb", "obj"] {
        let file = dir.join(format!("pieza.{ext}"));
        let size = io::save(&file, &m)?;
        assert!(size > 1000);
        let read = io::load(&file)?;
        assert_eq!(m.f.len(), read.f.len());
        assert_eq!(m.p.len(), read.p.len());
        assert!(
            read.surface
                .iter()
                .all(|s| s.uv.is_some() && s.normals.is_some())
        );
        let t = Analysis::new(&read).topology;
        assert!(t.clean() && t.genus == Some(1), "{ext}: {t:?}");
    }
    Ok(())
}
#[test]
fn simple_formats() -> Result<()> {
    let base = work("simple");
    let tri = "solid object\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid object\n";
    fs::write(base.join("t.stl"), tri)?;
    assert_eq!(io::load(&base.join("t.stl"))?.f.len(), 1);
    let ply = "ply\nformat ascii 1.0\nelement vertex 4\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n1 1 0\n0 1 0\n4 0 1 2 3\n";
    fs::write(base.join("plane.ply"), ply)?;
    assert_eq!(io::load(&base.join("plane.ply"))?.f.len(), 2);
    fs::write(
        base.join("polygon.obj"),
        "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 1 1 0\nv 0 2 0\nf 1 2 3 4 5\n",
    )?;
    let m = io::load(&base.join("polygon.obj"))?;
    assert_eq!(m.f.len(), 3);
    assert!(((0..3).map(|i| m.area(i)).sum::<f64>() - 3.).abs() < 1e-8);
    Ok(())
}
#[test]
fn gltf_external_and_mirror() -> Result<()> {
    let base = work("gltf");
    let bytes: Vec<_> = [0f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    fs::write(base.join("model data.bin"), bytes)?;
    let gltf = r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"model%20data.bin","byteLength":36}],
    "bufferViews":[{"buffer":0,"byteLength":36}],"accessors":[{"bufferView":0,"type":"VEC3","count":3,"componentType":5126,"min":[0,0,0],"max":[1,1,0]}],
    "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"nodes":[{"translation":[5,0,0],"children":[1]},{"mesh":0,"scale":[-1,2,1]}],"scenes":[{"nodes":[0]}],"scene":0}"#;
    let path = base.join("model.gltf");
    fs::write(&path, gltf)?;
    let m = io::load(&path)?;
    assert_eq!(m.bounds().min.x, 4.);
    assert_eq!(m.bounds().max.y, 2.);
    assert!(m.normal(0).z > 0.99);
    for uri in [
        "https://example.invalid/mesh.bin",
        "../mesh.bin",
        "file:///tmp/mesh.bin",
    ] {
        fs::write(&path, gltf.replace("model%20data.bin", uri))?;
        assert!(io::load(&path).is_err());
    }
    Ok(())
}

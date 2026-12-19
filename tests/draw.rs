use anyhow::Result;
use image::{Rgba, RgbaImage};
use molde::{
    io,
    mesh::{Mesh, Texture},
    samples::{SEED, Sample, generate},
};

// Los vértices pueden permutarse. Comparar por triángulos orientados,
// conservando los tres atributos de esquina y el material.
fn triangles(m: &Mesh) -> Vec<Vec<u32>> {
    let mut tris = vec![];
    for (i, s) in m.surface.iter().enumerate() {
        let mut row = vec![s.mat];
        for (k, v) in m.tri(i).iter().enumerate() {
            row.extend(v.as_vec3().to_array().map(f32::to_bits));
            if let Some(uv) = s.uv {
                row.extend(uv[k].to_array().map(f32::to_bits));
            }
            if let Some(normals) = s.normals {
                row.extend(normals[k].to_array().map(f32::to_bits));
            }
        }
        tris.push(row);
    }
    tris.sort_unstable();
    tris
}

#[test]
fn export_reorders_opaque_vertices_without_editing_corners() -> Result<()> {
    let mut m = generate(Sample::Rounded, 18, SEED)?;
    let n = m.f.len();
    let mut j = 23usize;
    for i in 0..n {
        j = (j * 7607 + 17) % n;
        m.f.swap(i, j);
        m.surface.swap(i, j);
    }
    let (a, original) = io::encode_glb(&m, false)?;
    let (b, optimized) = io::encode_glb(&m, true)?;
    assert_eq!(original.fifo16_before, original.fifo16_after);
    assert!(optimized.fifo16_after < original.fifo16_before);
    assert_eq!(original.render_vertices, optimized.render_vertices);
    assert_eq!(triangles(&io::from_glb(&a)?), triangles(&io::from_glb(&b)?));
    for mat in &mut m.materials {
        mat.alpha_mode = "BLEND".into();
    }
    assert!(io::encode_glb(&m, true)?.0 == io::glb(&m)?);
    Ok(())
}

#[test]
fn packed_png_is_lossless_for_opaque_and_transparent_texels() -> Result<()> {
    for alpha in [0, 127, 255] {
        let img = RgbaImage::from_fn(11, 7, |x, y| {
            Rgba([(x * y) as u8, x as u8, 73, if x == 0 { alpha } else { 255 }])
        });
        let packed = Texture::from_png(img.clone())?;
        assert_eq!(image::load_from_memory(&packed.encoded)?.into_rgba8(), img);
    }
    Ok(())
}

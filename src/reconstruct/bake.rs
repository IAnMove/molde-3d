//! Transferencia por texel, con tangentes MikkTSpace en ambas mallas.
use super::atlas;
use crate::{analysis::Analysis, mesh::*, spatial::closest, tangent::Tangents};
use anyhow::{Result, ensure};
use glam::{DVec3, Vec2, Vec3};
use image::RgbaImage;
use rayon::prelude::*;

fn texcoords(u: [Vec2; 3], w: DVec3) -> Vec2 {
    u[0] * w.x as f32 + u[1] * w.y as f32 + u[2] * w.z as f32
}
fn byte(x: f32) -> u8 {
    (255. * x.clamp(0., 1.) + 0.5) as u8
}
fn srgb(x: f32) -> f32 {
    if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    }
}
fn linear(x: f32) -> f32 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

struct Pixel {
    base: [u8; 4],
    normal: [u8; 4],
    pbr: [u8; 4],
}

fn shade(
    m: &Mesh,
    index: &Analysis,
    frames: &Tangents,
    point: DVec3,
    n: Vec3,
    t: Vec3,
    b: Vec3,
) -> Pixel {
    let hit = index.bvh.nearest(m, point);
    let s = m.surface[hit.face];
    let mat = &m.materials[s.mat as usize];
    let coords = s.uv.map(|u| texcoords(u, hit.bary));
    let fetch =
        |tex: &Option<Texture>| tex.as_ref().zip(coords).map(|(image, uv)| image.sample(uv));
    let mut color = fetch(&mat.albedo).unwrap_or([255; 4]);
    for (c, &factor) in color.iter_mut().take(3).zip(&mat.base) {
        *c = byte(srgb(linear(*c as f32 / 255.) * factor));
    }
    color[3] = byte(color[3] as f32 / 255. * mat.base[3]);
    let mut high = super::transfer::smooth(m, hit.face, hit.bary, index.graph.normals[hit.face]);
    if let Some(map) = fetch(&mat.normal) {
        let (source_t, source_b) = frames.basis(hit.face, hit.bary, high);
        let [x, y, z, _] = map.map(|v| 2. * v as f32 / 255. - 1.);
        high = ((x * source_t + y * source_b) * mat.normal_scale + z * high).normalize_or_zero();
    }
    let local = Vec3::new(t.dot(high), b.dot(high), n.dot(high)).normalize_or_zero();
    let normal = [
        byte(local.x * 0.5 + 0.5),
        byte(local.y * 0.5 + 0.5),
        byte(local.z * 0.5 + 0.5),
        255,
    ];
    let pbr = fetch(&mat.metallic_roughness).unwrap_or([255; 4]);
    let pbr = [
        255,
        byte(mat.roughness * pbr[1] as f32 / 255.),
        byte(mat.metallic * pbr[2] as f32 / 255.),
        255,
    ];
    Pixel {
        base: color,
        normal,
        pbr,
    }
}

/// Hornea una copia de la geometría. No toca el original ni sobrescribe las UV del usuario.
pub fn atlas(source: &Mesh, index: &Analysis, low: &Mesh, size: u32) -> Result<Mesh> {
    ensure!(
        (128..=4096).contains(&size),
        "El tamaño del atlas debe estar entre 128 y 4096"
    );
    let mut out = low.clone();
    let pad = atlas::unwrap(&mut out, size)?;
    let ((frames, target), owner) = rayon::join(
        || rayon::join(|| Tangents::new(source), || Tangents::for_atlas(&out)),
        || atlas::raster(&out, size, pad),
    );
    let count = (size * size) as usize;
    let mut color = vec![0u8; count * 4];
    let mut normals = vec![0u8; count * 4];
    // Los factores escalares de glTF ocupan dos números. Cuando todos
    // los materiales usados coinciden no hace falta una tercera textura,
    // ni cuantizar esos valores a ocho bits.
    let first = &source.materials[source.surface[0].mat as usize];
    let uniform = source.surface.iter().all(|face| {
        let m = &source.materials[face.mat as usize];
        m.metallic_roughness.is_none()
            && m.metallic == first.metallic
            && m.roughness == first.roughness
    });
    let opaque = source.materials.iter().all(|m| m.alpha_mode == "OPAQUE");
    let texel = |id: usize| {
        let x = id as u32 % size;
        let y = id as u32 / size;
        if owner[id] == atlas::EMPTY {
            return Pixel {
                base: [0, 0, 0, if opaque { 255 } else { 0 }],
                normal: [128, 128, 255, 255],
                pbr: [0, 0, 0, 255],
            };
        }
        let face = owner[id] as usize;
        let q = DVec3::new(x as f64 + 0.5, y as f64 + 0.5, 0.) / size as f64;
        let uv = out.surface[face]
            .uv
            .unwrap()
            .map(|p| p.as_dvec2().extend(0.));
        let (_, w) = closest(q, uv);
        let [a, b, c] = low.tri(face);
        let point = a * w.x + b * w.y + c * w.z;
        let n = super::transfer::smooth(&out, face, w, low.normal(face));
        let (t, h) = target.basis(face, w, n);
        shade(source, index, &frames, point, n, t, h)
    };
    let common = color
        .par_chunks_exact_mut(4)
        .zip(normals.par_chunks_exact_mut(4));
    let pbr = if uniform {
        common.enumerate().for_each(|(id, (col, nor))| {
            let pixel = texel(id);
            col.copy_from_slice(&pixel.base);
            nor.copy_from_slice(&pixel.normal);
        });
        None
    } else {
        let mut pbr = vec![0u8; count * 4];
        common
            .zip(pbr.par_chunks_exact_mut(4))
            .enumerate()
            .for_each(|(id, ((col, nor), mr))| {
                let pixel = texel(id);
                col.copy_from_slice(&pixel.base);
                nor.copy_from_slice(&pixel.normal);
                mr.copy_from_slice(&pixel.pbr);
            });
        Some(pbr)
    };
    let make = |data| Texture::from_png(RgbaImage::from_raw(size, size, data).unwrap());
    let (a, (b, c)) = rayon::join(
        || make(color),
        || rayon::join(|| make(normals), || pbr.map(make).transpose()),
    );
    out.materials = vec![Material {
        name: "Molde Atlas".into(),
        base: [1.; 4],
        albedo: Some(a?),
        normal: Some(b?),
        metallic_roughness: c?,
        roughness: if uniform { first.roughness } else { 1. },
        metallic: if uniform { first.metallic } else { 1. },
        alpha_mode: if opaque {
            "OPAQUE".into()
        } else {
            "BLEND".into()
        },
        ..Default::default()
    }];
    Ok(out)
}

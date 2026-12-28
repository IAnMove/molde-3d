//! Optional, bounded texture pass on an already verified GLB. Keep every
//! non-image view byte-exact, including animation, skin and morph data.
use super::format::{glb, id, list, opaque_refs, split, view};
use anyhow::{Result, ensure};
use image::{ImageFormat, ImageReader, Rgb, RgbImage, codecs::jpeg::JpegEncoder};
use serde::Serialize;
use serde_json::{Value as V, json};
use std::io::Cursor;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Color,
    Data,
    Normal,
    Skip,
}

#[derive(Serialize, Debug)]
pub struct Resize {
    pub image: usize,
    pub before: [u32; 2],
    pub after: [u32; 2],
    pub bytes_in: usize,
    pub bytes_out: usize,
}

fn roles(doc: &V) -> Vec<Option<Role>> {
    let mut roles = vec![None; list(&doc["images"]).len()];
    let mut mark = |info: &V, role| {
        let Ok(texture) = id(&info["index"]) else {
            return;
        };
        let Ok(src) = id(&doc["textures"][texture]["source"]) else {
            return;
        };
        if let Some(slot) = roles.get_mut(src) {
            *slot = Some(match *slot {
                Some(other) if other != role => Role::Skip,
                _ => role,
            });
        }
    };
    for m in list(&doc["materials"]) {
        let pbr = &m["pbrMetallicRoughness"];
        mark(&pbr["baseColorTexture"], Role::Color);
        mark(&m["emissiveTexture"], Role::Color);
        mark(&pbr["metallicRoughnessTexture"], Role::Data);
        mark(&m["occlusionTexture"], Role::Data);
        mark(&m["normalTexture"], Role::Normal);
    }
    roles
}

// Filter colors in linear light and decode vectors before averaging. A box
// filter avoids storing an additional full-resolution floating-point image.
fn shrink(src: &RgbImage, role: Role, limit: u32) -> RgbImage {
    let (w, h) = src.dimensions();
    let scale = w.max(h).div_ceil(limit);
    let (dw, dh) = (w.div_ceil(scale), h.div_ceil(scale));
    let linear: [f32; 256] = std::array::from_fn(|i| {
        let x = i as f32 / 255.;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    });
    let srgb = |x: f32| {
        if x <= 0.0031308 {
            12.92 * x
        } else {
            1.055 * x.powf(1. / 2.4) - 0.055
        }
    };
    RgbImage::from_fn(dw, dh, |x, y| {
        let mut sum = [0f32; 3];
        let mut n = 0f32;
        for v in y * h / dh..(y + 1) * h / dh {
            for u in x * w / dw..(x + 1) * w / dw {
                let rgb = src.get_pixel(u, v).0;
                for i in 0..3 {
                    sum[i] += match role {
                        Role::Color => linear[rgb[i] as usize],
                        Role::Normal => rgb[i] as f32 / 127.5 - 1.,
                        _ => rgb[i] as f32 / 255.,
                    };
                }
                n += 1.;
            }
        }
        let avg = match role {
            Role::Color => sum.map(|v| srgb(v / n)),
            Role::Normal => {
                let dir = glam::Vec3::from_array(sum)
                    .try_normalize()
                    .unwrap_or(glam::Vec3::Z);
                dir.to_array().map(|v| (v + 1.) * 0.5)
            }
            _ => sum.map(|v| v / n),
        };
        Rgb(avg.map(|v| (v * 255.).round() as u8))
    })
}

type Encoded = (Vec<u8>, [u32; 2], [u32; 2]);
fn encode(src: &[u8], mime: &str, role: Role, limit: u32) -> Option<Encoded> {
    let format = match mime {
        "image/jpeg" => ImageFormat::Jpeg,
        "image/png" => ImageFormat::Png,
        _ => return None,
    };
    let (w, h) = ImageReader::with_format(Cursor::new(src), format)
        .into_dimensions()
        .ok()?;
    // Check bounds before decoding on phones. Leave transparency and HDR alone.
    if w.max(h) <= limit || w.min(h) == 0 || w.max(h) > 4096 {
        return None;
    }
    let decoded = image::load_from_memory_with_format(src, format).ok()?;
    let rgb = decoded.as_rgb8()?;
    let reduced = shrink(rgb, role, limit);
    let mut data = Vec::new();
    if format == ImageFormat::Jpeg {
        let quality = if role == Role::Color { 90 } else { 95 };
        JpegEncoder::new_with_quality(&mut data, quality)
            .encode_image(&reduced)
            .ok()?;
    } else {
        reduced.write_to(&mut Cursor::new(&mut data), format).ok()?;
    }
    if data.len() >= src.len() {
        return None;
    }
    let check = image::load_from_memory_with_format(&data, format).ok()?;
    if (check.width(), check.height()) != reduced.dimensions() {
        return None;
    }
    Some((data, [w, h], [reduced.width(), reduced.height()]))
}

pub(super) fn optimize(input: Vec<u8>, limit: u32) -> Result<(Vec<u8>, Vec<Resize>)> {
    let (mut doc, bin) = split(&input)?;
    if opaque_refs(&doc) {
        return Ok((input, vec![]));
    }
    let n = list(&doc["bufferViews"]).len();
    let mut usage = vec![0usize; n];
    for a in list(&doc["accessors"]) {
        for obj in [a, &a["sparse"]["indices"], &a["sparse"]["values"]] {
            if let Some(slot) = id(&obj["bufferView"]).ok().and_then(|i| usage.get_mut(i)) {
                *slot += 1;
            }
        }
    }
    for im in list(&doc["images"]) {
        if let Some(slot) = id(&im["bufferView"]).ok().and_then(|i| usage.get_mut(i)) {
            *slot += 1;
        }
    }
    let roles = roles(&doc);
    let mut changes = Vec::new();
    let mut replacements = vec![None; n];
    for (image, im) in list(&doc["images"]).iter().enumerate() {
        let Some(role) = roles[image].filter(|r| *r != Role::Skip) else {
            continue;
        };
        let Ok(vi) = id(&im["bufferView"]) else {
            continue;
        };
        if usage.get(vi) != Some(&1) {
            continue;
        }
        let src = view(&doc, bin, vi)?;
        let Some((new, before, after)) =
            encode(src, im["mimeType"].as_str().unwrap_or(""), role, limit)
        else {
            continue;
        };
        changes.push(Resize {
            image,
            before,
            after,
            bytes_in: src.len(),
            bytes_out: new.len(),
        });
        replacements[vi] = Some(new);
    }
    if changes.is_empty() {
        return Ok((input, changes));
    }
    let mut buf = Vec::new();
    // Bound the allocation even for overlapping input views.
    for (i, replacement) in replacements.iter().enumerate() {
        let src = match replacement {
            Some(data) => data.as_slice(),
            None => view(&doc, bin, i)?,
        };
        let offset = buf.len().next_multiple_of(4);
        if offset.saturating_add(src.len()) > bin.len() {
            return Ok((input, vec![]));
        }
        buf.resize(offset, 0);
        buf.extend_from_slice(src);
        doc["bufferViews"][i]["byteOffset"] = json!(offset);
        doc["bufferViews"][i]["byteLength"] = json!(src.len());
    }
    doc["buffers"][0]["byteLength"] = json!(buf.len());
    let bytes = glb(&doc, buf)?;
    if bytes.len() >= input.len() {
        return Ok((input, vec![]));
    }
    let (reopened, raw) = split(&bytes)?;
    ensure!(doc == reopened, "GLB de texturas inválido");
    let (original, bin) = split(&input)?;
    for (i, replacement) in replacements.iter().enumerate() {
        let expected = match replacement {
            Some(data) => data.as_slice(),
            None => view(&original, bin, i)?,
        };
        ensure!(
            view(&reopened, raw, i)? == expected,
            "GLB de texturas inválido"
        );
    }
    Ok((bytes, changes))
}

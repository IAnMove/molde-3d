//! Medición comparativa en imágenes fijas. Los renders se emparejan por
//! cámara y se agregan en la unión de las máscaras de cada pareja.
use crate::{
    io,
    mesh::Mesh,
    render::{Camera, View, comparison_frame},
};
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use rayon::prelude::*;
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
};

const CAMERAS: [(f32, f32); 8] = [
    (17., -13.),
    (62., 16.),
    (107., -25.),
    (152., 30.),
    (197., 7.),
    (242., -5.),
    (287., 23.),
    (332., -12.),
];

#[derive(Serialize, Clone, Copy, Debug)]
struct ImageError {
    pixels: usize,
    mae_rgb_pct: f64,
    ssim_y: f64,
}

#[derive(Serialize)]
struct Measurement {
    yaw_deg: f32,
    pitch_deg: f32,
    #[serde(flatten)]
    error: ImageError,
}

#[derive(Serialize)]
struct Level {
    size: usize,
    mean_rgb_pct: f64,
    mean_ssim_y: f64,
    worst_ssim_y: f64,
    views: Vec<Measurement>,
}

#[derive(Serialize)]
struct Output {
    file: String,
    triangles: usize,
    bytes: u64,
    levels: Vec<Level>,
}

#[derive(Serialize)]
struct Comparison {
    version: &'static str,
    original: String,
    original_triangles: usize,
    full_size: usize,
    results: Vec<Output>,
}

// Cada píxel guarda el RGB (incluido el borde mezclado con el fondo)
// y un indicador de que al menos una submuestra toca el objeto.
struct Frame {
    size: usize,
    rgba: Vec<[u8; 4]>,
}

impl Frame {
    fn reduce(img: &RgbaImage, size: usize) -> Self {
        let step = img.width() as usize / size;
        let n = (step * step) as u32;
        let src = img.as_raw();
        let stride = img.width() as usize * 4;
        let rgba = (0..size * size)
            .into_par_iter()
            .map(|i| {
                let x = (i % size) * step;
                let y = (i / size) * step;
                let mut s = [0u32; 3];
                let mut hit = 0;
                for dy in 0..step {
                    let base = (y + dy) * stride + x * 4;
                    for p in src[base..base + step * 4].chunks_exact(4) {
                        for k in 0..3 {
                            s[k] += u32::from(p[k]);
                        }
                        hit |= p[3];
                    }
                }
                let [r, g, b] = s.map(|v| ((v + n / 2) / n) as u8);
                [r, g, b, hit]
            })
            .collect();
        Self { size, rgba }
    }

    fn measure(&self, other: &Frame) -> Option<ImageError> {
        let w = self.size;
        assert_eq!(other.size, w);
        let y = |c: &[u8; 4]| {
            (0.299 * f64::from(c[0]) + 0.587 * f64::from(c[1]) + 0.114 * f64::from(c[2])) / 255.
        };
        let mut rgb = 0u64;
        let mut pixels = 0;
        // Coordenadas separadas para aplicar la ventana gaussiana en dos
        // pasadas. Se replica la muestra de borde en los extremos del lienzo.
        let mut moments = Vec::with_capacity(w * w);
        for (a, b) in self.rgba.iter().zip(&other.rgba) {
            if (a[3] | b[3]) != 0 {
                pixels += 1;
                for k in 0..3 {
                    rgb += u64::from(a[k].abs_diff(b[k]));
                }
            }
            let (x, y) = (y(a), y(b));
            moments.push([x, y, x * x, y * y, x * y]);
        }
        if pixels == 0 {
            return None;
        }
        let kernel: [f64; 11] =
            std::array::from_fn(|i| (-0.5 * ((i as f64 - 5.) / 1.5).powi(2)).exp());
        let norm = kernel.iter().sum::<f64>();
        let offsets: Vec<_> = (0..w)
            .map(|p| {
                std::array::from_fn::<_, 11, _>(|j| {
                    ((p + j).saturating_sub(5).min(w - 1), kernel[j] / norm)
                })
            })
            .collect();
        let filter = |input: &[[f64; 5]], base: usize, k: usize, stride: usize| {
            let mut out = [0.; 5];
            for (j, weight) in offsets[k] {
                let v = input[base + j * stride];
                for h in 0..5 {
                    out[h] += weight * v[h];
                }
            }
            out
        };
        let blurred: Vec<_> = (0..w * w)
            .into_par_iter()
            .map(|i| filter(&moments, i / w * w, i % w, 1))
            .collect();
        // Sumar en orden de filas hace el resultado independiente del número
        // de hilos de Rayon.
        let rows: Vec<_> = (0..w)
            .into_par_iter()
            .map(|v| {
                let mut total = 0.;
                for u in 0..w {
                    let i = v * w + u;
                    if self.rgba[i][3] | other.rgba[i][3] == 0 {
                        continue;
                    }
                    let [a, b, aa, bb, ab] = filter(&blurred, u, v, w);
                    let vx = (aa - a * a).max(0.);
                    let vy = (bb - b * b).max(0.);
                    let co = ab - a * b;
                    let luminance = (2. * a * b + 0.0001) / (a * a + b * b + 0.0001);
                    let structure = (2. * co + 0.0009) / (vx + vy + 0.0009);
                    total += (luminance * structure).clamp(-1., 1.);
                }
                total
            })
            .collect();
        Some(ImageError {
            pixels,
            mae_rgb_pct: 100. * rgb as f64 / (pixels as f64 * 3. * 255.),
            ssim_y: rows.iter().sum::<f64>() / pixels as f64,
        })
    }
}

fn name(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn setup(sizes: &[usize]) -> Result<usize> {
    ensure!(
        (1..=5).contains(&sizes.len()),
        "Selecciona entre uno y cinco tamaños"
    );
    let full_size = 2 * sizes.iter().copied().max().unwrap().min(1024);
    for (i, &n) in sizes.iter().enumerate() {
        ensure!(
            (32..=1024).contains(&n) && full_size.is_multiple_of(n) && !sizes[..i].contains(&n),
            "Usa tamaños distintos de 32 a 1024 que dividan el doble del mayor"
        );
    }
    Ok(full_size)
}

fn view(reference: &Mesh, index: usize, full_size: usize) -> View {
    let (yaw, pitch) = CAMERAS[index];
    let camera = Camera {
        yaw: yaw.to_radians(),
        pitch: pitch.to_radians(),
        ..Default::default()
    };
    View::fit(reference, camera, full_size, full_size)
}

pub fn compare(original: &Path, candidates: &[PathBuf], sizes: &[usize], out: &Path) -> Result<()> {
    let full_size = setup(sizes)?;
    ensure!(!candidates.is_empty(), "Elige al menos una salida");
    let src = io::load(original)?;
    let references: Vec<Vec<_>> = (0..CAMERAS.len())
        .map(|i| {
            let img = comparison_frame(&src, view(&src, i, full_size));
            sizes.iter().map(|&s| Frame::reduce(&img, s)).collect()
        })
        .collect();
    let mut study = Comparison {
        version: env!("CARGO_PKG_VERSION"),
        original: name(original),
        original_triangles: src.f.len(),
        full_size,
        results: Vec::new(),
    };
    for file in candidates {
        let target =
            io::load(file).with_context(|| format!("No se pudo leer {}", file.display()))?;
        let mut levels: Vec<_> = sizes
            .iter()
            .map(|&size| Level {
                size,
                mean_rgb_pct: 0.,
                mean_ssim_y: 0.,
                worst_ssim_y: 1.,
                views: Vec::new(),
            })
            .collect();
        for (i, &(yaw_deg, pitch_deg)) in CAMERAS.iter().enumerate() {
            let img = comparison_frame(&target, view(&src, i, full_size));
            for (j, level) in levels.iter_mut().enumerate() {
                let frame = Frame::reduce(&img, level.size);
                if let Some(error) = references[i][j].measure(&frame) {
                    level.mean_rgb_pct += error.mae_rgb_pct;
                    level.mean_ssim_y += error.ssim_y;
                    level.worst_ssim_y = level.worst_ssim_y.min(error.ssim_y);
                    level.views.push(Measurement {
                        yaw_deg,
                        pitch_deg,
                        error,
                    });
                }
            }
        }
        let file_name = name(file);
        for level in &mut levels {
            ensure!(
                !level.views.is_empty(),
                "La pareja con {file_name} no tiene píxeles cubiertos"
            );
            let count = level.views.len() as f64;
            level.mean_rgb_pct /= count;
            level.mean_ssim_y /= count;
            println!(
                "{file_name}   {}²   RGB {:.3} %   SSIM {:.4}   peor {:.4}   vistas {}",
                level.size,
                level.mean_rgb_pct,
                level.mean_ssim_y,
                level.worst_ssim_y,
                level.views.len()
            );
        }
        study.results.push(Output {
            file: file_name,
            triangles: target.f.len(),
            bytes: fs::metadata(file)?.len(),
            levels,
        });
    }
    fs::create_dir_all(out)?;
    fs::write(out.join("views.json"), serde_json::to_vec_pretty(&study)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{SEED, Sample, generate};

    #[test]
    fn identical_and_different_frames_are_measured_symmetrically() {
        let a = Frame {
            size: 32,
            rgba: vec![[75, 95, 20, 255]; 32 * 32],
        };
        let b = Frame {
            size: 32,
            rgba: vec![[175, 145, 20, 255]; 32 * 32],
        };
        let identity = a.measure(&a).unwrap();
        assert!((identity.ssim_y - 1.).abs() < 1e-10);
        assert_eq!(identity.mae_rgb_pct, 0.);
        let ab = a.measure(&b).unwrap();
        let ba = b.measure(&a).unwrap();
        assert!((ab.ssim_y - ba.ssim_y).abs() < 1e-12);
        assert!(ab.ssim_y < 0.95);
        assert!((ab.mae_rgb_pct - 100. * 50. / 255.).abs() < 1e-10);
    }

    #[test]
    fn visible_union_includes_missing_parts_and_skips_empty_background() {
        let mut a = Frame {
            size: 32,
            rgba: vec![[0, 0, 0, 0]; 32 * 32],
        };
        let b = Frame {
            size: 32,
            rgba: a.rgba.clone(),
        };
        assert!(a.measure(&b).is_none());
        a.rgba[0] = [255, 255, 255, 255];
        let q = b.measure(&a).unwrap();
        assert_eq!(q.pixels, 1);
        assert_eq!(q.mae_rgb_pct, 100.);
        assert!(q.ssim_y < 0.5);
    }

    #[test]
    fn fixed_camera_and_mask_cover_the_model_at_each_scale() {
        let m = generate(Sample::Rounded, 6, SEED).unwrap();
        let image = comparison_frame(&m, view(&m, 0, 128));
        let f = Frame::reduce(&image, 64);
        let q = f.measure(&f).unwrap();
        assert!((10..4096).contains(&q.pixels));
        assert!(q.ssim_y > 0.999999);
        for sizes in [&[][..], &[0], &[64, 64], &[7, 80], &[129, 512], &[1025]] {
            assert!(setup(sizes).is_err());
        }
        assert_eq!(setup(&[128, 256, 512]).unwrap(), 1024);
    }
}

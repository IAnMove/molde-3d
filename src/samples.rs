//! Modelos irregulares en unidades arbitrarias. El reconstructor recibe únicamente la malla.
use crate::mesh::*;
use anyhow::{Result, ensure};
use clap::ValueEnum;
use glam::{DVec2, DVec3, Vec2};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Sample {
    Box,
    Rounded,
    Console,
    Cabinet,
    Flange,
    Washer,
    Sphere,
    Relief,
}
impl Sample {
    pub const ALL: [Self; 8] = [
        Self::Flange,
        Self::Rounded,
        Self::Console,
        Self::Cabinet,
        Self::Washer,
        Self::Sphere,
        Self::Box,
        Self::Relief,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Box => "Caja plana",
            Self::Rounded => "Caja redondeada",
            Self::Console => "Consola portátil",
            Self::Cabinet => "Aparador",
            Self::Flange => "Brida escalonada",
            Self::Washer => "Disco perforado",
            Self::Sphere => "Esfera",
            Self::Relief => "Panel con relieve",
        }
    }
    pub fn id(self) -> String {
        format!("{self:?}").to_lowercase()
    }
}

pub const SEED: u64 = 74631;

#[derive(Clone, Copy)]
pub struct Rng(pub u64);
impl Rng {
    pub fn random(&mut self) -> f64 {
        // SplitMix64. También admite la semilla cero.
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn jitter(&mut self) -> f64 {
        (self.random() - 0.5) * 0.63
    }
}

fn material(name: &str, rgb: [u8; 3], metallic: f32) -> Material {
    let [r, g, b] = rgb.map(|c| (c as f32 / 255.).powf(2.2));
    Material {
        name: name.into(),
        base: [r, g, b, 1.],
        roughness: 0.46,
        metallic,
        two_sided: false,
        ..Default::default()
    }
}

pub fn generate(kind: Sample, density: usize, seed: u64) -> Result<Mesh> {
    ensure!((4..=400).contains(&density), "Usa una densidad de 4 a 400");
    let mut scene = Builder {
        m: Mesh {
            materials: vec![
                material("Aluminio", [174, 193, 206], 0.64),
                material("Grafito", [43, 55, 72], 0.22),
                material("Coral", [243, 104, 61], 0.12),
                material("Vidrio", [29, 88, 102], 0.23),
                material("Porcelana", [230, 225, 205], 0.12),
                material("Latón", [211, 152, 82], 0.62),
                material("Roble", [161, 99, 66], 0.03),
                material("Menta", [72, 200, 170], 0.1),
            ],
            ..Default::default()
        },
        rng: Rng(seed),
    };
    let n = density;
    match kind {
        Sample::Box => scene.block([0.; 3], [2.5, 1.5, 1.8], 0., n, 0),
        Sample::Rounded => scene.block([0.; 3], [2.5, 1.5, 1.8], 0.24, n, 0),
        Sample::Sphere => scene.block([0.; 3], [2.; 3], 1., n, 0),
        Sample::Relief => scene.relief(n * 3),
        Sample::Flange => scene.revolve(
            &[
                (0.95, -0.36, 0),
                (1.0, -0.31, 0),
                (1.0, -0.14, 0),
                (0.96, -0.10, 0),
                (0.71, -0.10, 0),
                (0.66, -0.05, 0),
                (0.66, 0.12, 1),
                (0.60, 0.12, 1),
                (0.60, 0.20, 0),
                (0.66, 0.20, 0),
                (0.66, 0.37, 0),
                (0.61, 0.42, 0),
                (0.40, 0.42, 0),
                (0.35, 0.37, 1),
                (0.35, -0.31, 0),
                (0.40, -0.36, 0),
            ],
            n,
        ),
        Sample::Washer => scene.revolve(
            &[
                (1., -0.18, 0),
                (1., 0.18, 0),
                (0.46, 0.18, 0),
                (0.46, -0.18, 0),
            ],
            n,
        ),
        Sample::Console => {
            scene.block([0., 0., 0.], [2.6, 0.40, 1.52], 0.18, n, 4);
            let d = (n / 2).max(5);
            scene.block([0., 0.223, 0.], [1.40, 0.044, 1.08], 0.021, d, 1);
            scene.block([0., 0.251, 0.], [1.21, 0.010, 0.89], 0.004, d, 3);
            for (x, z, mat) in [(0.92, 0.06, 2), (1.10, -0.12, 7)] {
                scene.block([x, 0.246, z], [0.174, 0.090, 0.174], 0.044, d, mat);
            }
            scene.block([-0.975, 0.24, 0.], [0.13, 0.078, 0.42], 0.032, d, 1);
            for sign in [-1., 1.] {
                scene.block(
                    [-0.975 + sign * 0.14, 0.24, 0.],
                    [0.145, 0.078, 0.13],
                    0.024,
                    d,
                    1,
                );
                scene.block(
                    [sign * 0.94, 0.224, 0.395],
                    [0.22, 0.046, 0.064],
                    0.018,
                    d,
                    1,
                );
            }
        }
        Sample::Cabinet => {
            let d = (n / 2).max(5);
            scene.block([0., 0.14, 0.], [2.64, 1.06, 1.0], 0.035, n, 6);
            scene.block([0., 0.73, 0.], [2.76, 0.11, 1.10], 0.025, d, 4);
            for x in [-1.12, 1.12] {
                for z in [-0.39, 0.39] {
                    scene.block([x, -0.553, z], [0.135, 0.32, 0.135], 0.015, d, 1);
                }
            }
            for x in [-0.86, 0., 0.86] {
                scene.block([x, 0.14, 0.536], [0.83, 0.96, 0.065], 0.022, d, 4);
                scene.block([x, 0.30, 0.595], [0.225, 0.065, 0.048], 0.015, d, 5);
            }
        }
    }
    scene.m.finish()
}

struct Builder {
    m: Mesh,
    rng: Rng,
}
impl Builder {
    /// Mismas coordenadas en ambos lados de todas las aristas de la caja.
    fn block(&mut self, center: [f64; 3], size: [f64; 3], radius: f64, n: usize, mat: u32) {
        let c = DVec3::from_array(center);
        let h = DVec3::from_array(size) * 0.5;
        let core = h - DVec3::splat(radius);
        let axis: [Vec<f64>; 3] = std::array::from_fn(|i| {
            let mut a = vec![-h[i]];
            let mut extend = |x: f64, y: f64, count: usize| {
                if y - x > 1e-14 {
                    for j in 1..count {
                        a.push(x + (y - x) * (j as f64 + self.rng.jitter()) / count as f64);
                    }
                    a.push(y);
                }
            };
            let b = if core[i] == 0. {
                n.div_ceil(2)
            } else {
                (n / 5).max(2)
            };
            extend(-h[i], -core[i], b);
            extend(-core[i], core[i], n);
            extend(core[i], h[i], b);
            a
        });
        for k in 0..3 {
            for sign in [-1., 1.] {
                let u = (k + 1) % 3;
                let v = (k + 2) % 3;
                let stride = axis[u].len();
                let mut ids = Vec::new();
                let mut uv = Vec::new();
                let mut normal = Vec::new();
                for &y in &axis[v] {
                    for &x in &axis[u] {
                        let mut p = DVec3::ZERO;
                        p[k] = sign * h[k];
                        p[u] = x;
                        p[v] = y;
                        let q = p.clamp(-core, core);
                        let mut ns = (p - q).normalize_or_zero();
                        if radius == 0. {
                            ns[k] = sign;
                        }
                        ids.push(self.m.vertex(c + q + ns * radius));
                        normal.push(ns.as_vec3());
                        uv.push(Vec2::new(
                            (x / h[u] * 0.5 + 0.5) as f32,
                            (0.5 - y / h[v] * 0.5) as f32,
                        ));
                    }
                }
                for j in 0..axis[v].len() - 1 {
                    for i in 0..stride - 1 {
                        let z = j * stride + i;
                        let mut quad = [z, z + 1, z + 1 + stride, z + stride];
                        if sign < 0. {
                            quad.swap(1, 3);
                        }
                        if self.rng.random() < 0.5 {
                            quad.rotate_left(1);
                        }
                        let [a, b, c, d] = quad;
                        for idx in [[a, b, c], [a, c, d]] {
                            self.m.face(
                                idx.map(|i| ids[i]),
                                Surface {
                                    mat,
                                    uv: Some(idx.map(|i| uv[i])),
                                    normals: Some(idx.map(|i| normal[i])),
                                },
                            );
                        }
                    }
                }
            }
        }
    }

    fn revolve(&mut self, profile: &[(f64, f64, u32)], n: usize) {
        let slices = n * 6;
        let mut angles: Vec<_> = (0..slices)
            .map(|i| (i as f64 + if i == 0 { 0. } else { self.rng.jitter() }) / slices as f64)
            .collect();
        angles.push(1.);
        let mut rows = vec![];
        for (i, &(x, y, mat)) in profile.iter().enumerate() {
            let (r, h, _) = profile[(i + 1) % profile.len()];
            let start = DVec2::new(x, y);
            let end = DVec2::new(r, h);
            let count = (start.distance(end) * n as f64 * 0.8).ceil() as usize + 1;
            for k in 0..count {
                let t = if k == 0 {
                    0.
                } else {
                    (k as f64 + self.rng.jitter()) / count as f64
                };
                rows.push((start.lerp(end, t), mat));
            }
        }
        for (p, _) in &rows {
            for &u in &angles[..slices] {
                let (s, c) = (std::f64::consts::TAU * u).sin_cos();
                self.m.vertex(DVec3::new(p.x * c, p.y, -p.x * s));
            }
        }
        for (i, (a, mat)) in rows.iter().enumerate() {
            let j = (i + 1) % rows.len();
            let delta = (rows[j].0 - *a).normalize();
            for k in 0..slices {
                let l = (k + 1) % slices;
                let quad = [
                    i * slices + k,
                    i * slices + l,
                    j * slices + l,
                    j * slices + k,
                ];
                let ns = [k, k + 1, k + 1, k].map(|idx| {
                    let (s, c) = (std::f64::consts::TAU * angles[idx]).sin_cos();
                    DVec3::new(c * delta.y, -delta.x, -s * delta.y).as_vec3()
                });
                let tex = [(k, i), (k + 1, i), (k + 1, i + 1), (k, i + 1)]
                    .map(|(x, y)| Vec2::new(angles[x] as f32, y as f32 / rows.len() as f32));
                let tris = if self.rng.random() < 0.5 {
                    [[0, 1, 2], [0, 2, 3]]
                } else {
                    [[0, 1, 3], [1, 2, 3]]
                };
                for t in tris {
                    self.m.face(
                        t.map(|v| quad[v] as u32),
                        Surface {
                            mat: *mat,
                            uv: Some(t.map(|v| tex[v])),
                            normals: Some(t.map(|v| ns[v])),
                        },
                    );
                }
            }
        }
    }

    fn relief(&mut self, n: usize) {
        for j in 0..=n {
            for i in 0..=n {
                let inner = i > 0 && j > 0 && i < n && j < n;
                // Una perturbación menor que un cuarto de celda conserva la orientación
                // para cualquiera de las diagonales incluso en una cuadrícula muy densa.
                let mut t = |k: usize| {
                    2. * (k as f64 + if inner { 0.64 * self.rng.jitter() } else { 0. }) / n as f64
                        - 1.
                };
                let x = t(i);
                let z = t(j);
                let y = 0.28 * (-9. * ((x - 0.24).powi(2) + (z + 0.17).powi(2))).exp()
                    - 0.13 * (-26. * ((x + 0.28).powi(2) + (z - 0.32).powi(2))).exp();
                self.m.vertex(DVec3::new(x, y, z));
                if i > 0 && j > 0 {
                    let a = (j * (n + 1) + i) as u32;
                    let b = a - 1;
                    let c = b - n as u32 - 1;
                    let d = c + 1;
                    for tri in [[a, d, c], [a, c, b]] {
                        self.m.face(tri, Surface::default());
                    }
                }
            }
        }
    }
}

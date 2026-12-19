use anyhow::{Result, ensure};
use glam::{DVec3, Vec2, Vec3};
use image::RgbaImage;
use std::{collections::HashMap, sync::Arc};

pub type Tri = [u32; 3];
pub type Points = [DVec3; 3];

#[derive(Clone, Debug)]
pub struct Texture {
    pub pixels: Arc<RgbaImage>,
    pub encoded: Arc<Vec<u8>>,
    pub mime: &'static str,
}

impl Texture {
    pub fn from_png(pixels: RgbaImage) -> Result<Self> {
        use image::{
            ExtendedColorType, ImageEncoder,
            codecs::png::{CompressionType, FilterType, PngEncoder},
        };
        let mut bytes = Vec::new();
        let encoder = PngEncoder::new_with_quality(
            &mut bytes,
            CompressionType::Default,
            FilterType::Adaptive,
        );
        let (w, h) = pixels.dimensions();
        if pixels.as_raw().chunks_exact(4).all(|p| p[3] == 255) {
            let mut rgb = Vec::with_capacity(w as usize * h as usize * 3);
            for rgba in pixels.as_raw().chunks_exact(4) {
                rgb.extend_from_slice(&rgba[..3]);
            }
            encoder.write_image(&rgb, w, h, ExtendedColorType::Rgb8)?;
        } else {
            encoder.write_image(pixels.as_raw(), w, h, ExtendedColorType::Rgba8)?;
        }
        Ok(Self {
            pixels: Arc::new(pixels),
            encoded: Arc::new(bytes),
            mime: "image/png",
        })
    }

    pub fn sample(&self, uv: Vec2) -> [u8; 4] {
        let (w, h) = self.pixels.dimensions();
        let x = uv.x.rem_euclid(1.) * w as f32;
        let y = uv.y.rem_euclid(1.) * h as f32;
        self.pixels
            .get_pixel((x as u32).min(w - 1), (y as u32).min(h - 1))
            .0
    }

    /// Muestra continua de la vista CPU, con repetición entre los centros de
    /// los téxeles del borde. Las medidas del protocolo usan el téxel puntual.
    pub fn bilinear(&self, uv: Vec2) -> [u8; 4] {
        let (w, h) = self.pixels.dimensions();
        let coord = |u: f32, n: u32| {
            let p = u.rem_euclid(1.) * n as f32 - 0.5;
            let i = (p.floor() as i64).rem_euclid(n as i64) as u32;
            (i, (i + 1) % n, p - p.floor())
        };
        let (x, u, s) = coord(uv.x, w);
        let (y, v, t) = coord(uv.y, h);
        let get = |i, j| self.pixels.get_pixel(i, j).0;
        let [a, b, c, d] = [get(x, y), get(u, y), get(x, v), get(u, v)];
        std::array::from_fn(|i| {
            let top = a[i] as f32 * (1. - s) + b[i] as f32 * s;
            let bottom = c[i] as f32 * (1. - s) + d[i] as f32 * s;
            (top * (1. - t) + bottom * t + 0.5) as u8
        })
    }
}

#[derive(Clone, Debug)]
pub struct Material {
    pub name: String,
    pub base: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub albedo: Option<Texture>,
    pub normal: Option<Texture>,
    pub normal_scale: f32,
    pub metallic_roughness: Option<Texture>,
    pub two_sided: bool,
    pub alpha_mode: String,
    pub alpha_cutoff: f32,
}
impl Default for Material {
    fn default() -> Self {
        Self {
            name: "Material".into(),
            base: [1.; 4],
            metallic: 0.,
            roughness: 0.72,
            albedo: None,
            normal: None,
            normal_scale: 1.,
            metallic_roughness: None,
            two_sided: true,
            alpha_mode: "OPAQUE".into(),
            alpha_cutoff: 0.5,
        }
    }
}
impl Material {
    pub fn textured(&self) -> bool {
        self.albedo.is_some() || self.normal.is_some() || self.metallic_roughness.is_some()
    }
}

/// Atributos discontinuos por esquina. El índice geométrico no se corta en costuras UV.
#[derive(Clone, Copy, Debug, Default)]
pub struct Surface {
    pub mat: u32,
    pub uv: Option<[Vec2; 3]>,
    pub normals: Option<[Vec3; 3]>,
}
impl Surface {
    pub fn sub(&self, weights: [DVec3; 3]) -> Self {
        Self {
            mat: self.mat,
            uv: self.uv.map(|u| {
                weights.map(|w| u[0] * w.x as f32 + u[1] * w.y as f32 + u[2] * w.z as f32)
            }),
            normals: self.normals.map(|n| {
                weights.map(|w| {
                    (n[0] * w.x as f32 + n[1] * w.y as f32 + n[2] * w.z as f32).normalize_or_zero()
                })
            }),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Mesh {
    pub p: Vec<DVec3>,
    pub f: Vec<Tri>,
    pub surface: Vec<Surface>,
    pub materials: Vec<Material>,
    pub warnings: Vec<String>,
    pub removed: usize,
}
impl Default for Mesh {
    fn default() -> Self {
        Self {
            p: vec![],
            f: vec![],
            surface: vec![],
            materials: vec![Material::default()],
            warnings: vec![],
            removed: 0,
        }
    }
}

pub fn cross([a, b, c]: Points) -> DVec3 {
    (b - a).cross(c - a)
}
pub fn centroid([a, b, c]: Points) -> DVec3 {
    (a + b + c) / 3.
}
pub fn edges([a, b, c]: Tri) -> [[u32; 2]; 3] {
    [[a, b], [b, c], [c, a]]
}
pub fn edge(a: u32, b: u32) -> [u32; 2] {
    [a.min(b), a.max(b)]
}

#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub min: DVec3,
    pub max: DVec3,
}
impl Bounds {
    pub fn of(points: impl IntoIterator<Item = DVec3>) -> Self {
        let mut bounds = Self {
            min: DVec3::splat(f64::INFINITY),
            max: DVec3::splat(f64::NEG_INFINITY),
        };
        for p in points {
            bounds.min = bounds.min.min(p);
            bounds.max = bounds.max.max(p);
        }
        bounds
    }
    pub fn size(self) -> DVec3 {
        self.max - self.min
    }
    pub fn center(self) -> DVec3 {
        (self.max + self.min) * 0.5
    }
    pub fn diag(self) -> f64 {
        self.size().length()
    }
    pub fn overlap(self, b: Self) -> bool {
        self.min.cmple(b.max).all() && self.max.cmpge(b.min).all()
    }
    pub fn distance2(self, p: DVec3) -> f64 {
        p.distance_squared(p.clamp(self.min, self.max))
    }
}

impl Mesh {
    pub fn template(&self) -> Self {
        Self {
            materials: self.materials.clone(),
            ..Self::default()
        }
    }
    pub fn bounds(&self) -> Bounds {
        Bounds::of(self.p.iter().copied())
    }
    pub fn tri(&self, i: usize) -> Points {
        self.f[i].map(|v| self.p[v as usize])
    }
    pub fn normal(&self, i: usize) -> DVec3 {
        cross(self.tri(i)).normalize_or_zero()
    }
    pub fn area(&self, i: usize) -> f64 {
        cross(self.tri(i)).length() * 0.5
    }
    pub fn face(&mut self, f: Tri, s: Surface) {
        self.f.push(f);
        self.surface.push(s);
    }
    pub fn vertex(&mut self, p: DVec3) -> u32 {
        let i = self.p.len() as u32;
        self.p.push(p);
        i
    }
    pub fn textured(&self) -> bool {
        self.surface
            .iter()
            .any(|s| s.uv.is_some() && self.materials[s.mat as usize].textured())
    }
    /// Suelda solo posiciones idénticas. No inventa caras ni une paredes próximas.
    pub fn finish(mut self) -> Result<Self> {
        ensure!(self.p.len() < u32::MAX as usize, "Demasiados vértices");
        ensure!(self.f.len() == self.surface.len(), "Atributos incompletos");
        ensure!(
            self.p
                .iter()
                .all(|p| p.is_finite() && p.as_vec3().is_finite()),
            "Coordenadas no válidas"
        );
        let mut map = HashMap::with_capacity(self.p.len());
        let mut pos = Vec::with_capacity(self.p.len());
        let mut remap = Vec::with_capacity(self.p.len());
        for v in self.p.drain(..) {
            let key = v.to_array().map(|x| if x == 0. { 0 } else { x.to_bits() });
            remap.push(*map.entry(key).or_insert_with(|| {
                pos.push(v);
                (pos.len() - 1) as u32
            }));
        }
        let mut next = 0;
        for i in 0..self.f.len() {
            ensure!(
                self.f[i].iter().all(|&v| (v as usize) < remap.len()),
                "Índice fuera de la malla"
            );
            let f = self.f[i].map(|v| remap[v as usize]);
            let s = self.surface[i];
            ensure!((s.mat as usize) < self.materials.len(), "Material ausente");
            ensure!(
                s.uv.is_none_or(|u| u.iter().all(|p| p.is_finite()))
                    && s.normals.is_none_or(|n| n.iter().all(|p| p.is_finite())),
                "UV o normales no válidas"
            );
            let ps = f.map(|v| pos[v as usize]);
            let d2 = (ps[1] - ps[0])
                .length_squared()
                .max((ps[2] - ps[0]).length_squared());
            if cross(ps).length_squared() <= d2 * d2 * 1e-28 {
                self.removed += 1;
                continue;
            }
            self.f[next] = f;
            self.surface[next] = s;
            next += 1;
        }
        self.f.truncate(next);
        self.surface.truncate(next);
        ensure!(next > 0, "El archivo no contiene triángulos válidos");
        self.p = pos;
        self.compact();
        Ok(self)
    }
    pub fn compact(&mut self) {
        let mut remap = vec![u32::MAX; self.p.len()];
        for &v in self.f.iter().flatten() {
            remap[v as usize] = 0;
        }
        let mut n = 0;
        for (i, id) in remap.iter_mut().enumerate() {
            if *id == 0 {
                *id = n as u32;
                self.p[n] = self.p[i];
                n += 1;
            }
        }
        self.p.truncate(n);
        for id in self.f.iter_mut().flatten() {
            *id = remap[*id as usize];
        }
    }
    pub fn warn(&mut self, warning: impl Into<String>) {
        let value = warning.into();
        if !self.warnings.contains(&value) {
            self.warnings.push(value);
        }
    }
}

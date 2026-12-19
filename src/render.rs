//! Rasterizador ortográfico CPU compartido por los dos visores y la CLI.
//! La cámara se encuadra en el original; nunca se ajusta cada resultado por separado.
use crate::{analysis::NONE, mesh::*, metrics::Heat};
use glam::{DVec3, Vec2, Vec3};
use image::RgbaImage;
use rayon::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Mode {
    Solid,
    Textured,
    Wire,
    Heat,
    Regions,
}
impl Mode {
    pub const ALL: [Self; 5] = [
        Self::Solid,
        Self::Textured,
        Self::Wire,
        Self::Heat,
        Self::Regions,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Solid => "Sólido",
            Self::Textured => "Textura",
            Self::Wire => "Alambre",
            Self::Heat => "Error",
            Self::Regions => "Regiones",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub pan: Vec2,
    pub focus: Option<DVec3>,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.62,
            pitch: 0.57,
            zoom: 1.,
            pan: Vec2::ZERO,
            focus: None,
        }
    }
}
impl Camera {
    pub fn at_witness(hit: crate::metrics::Witness) -> Self {
        let n = DVec3::from_array(hit.normal);
        Self {
            yaw: n.x.atan2(n.z) as f32,
            pitch: n.y.clamp(-1., 1.).asin() as f32,
            zoom: 5.,
            focus: Some(DVec3::from_array(hit.point)),
            ..Default::default()
        }
    }
    pub fn basis(self) -> [Vec3; 3] {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let z = Vec3::new(sy * cp, sp, cy * cp);
        let x = Vec3::new(cy, 0., -sy);
        [x, z.cross(x), z]
    }
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.009;
        self.pitch = (self.pitch + dy * 0.009).clamp(-1.57075, 1.57075);
    }
    pub fn magnify(&mut self, amount: f32) {
        self.zoom = (self.zoom * amount.exp()).clamp(0.08, 30.);
    }
}

#[derive(Clone, Copy)]
pub struct View {
    pub width: usize,
    pub height: usize,
    pub axes: [Vec3; 3],
    pub center: DVec3,
    pub diagonal: f64,
    pub scale: f32,
    pub offset: Vec2,
    pub floor: f32,
}
impl View {
    pub fn fit(original: &Mesh, camera: Camera, width: usize, height: usize) -> Self {
        let bounds = original.bounds();
        let center = bounds.center();
        let diagonal = bounds.diag();
        let axes = camera.basis();
        let mut min = Vec2::splat(f32::INFINITY);
        let mut max = -min;
        for &p in &original.p {
            let d = ((p - center) / diagonal).as_vec3();
            let q = Vec2::new(axes[0].dot(d), -axes[1].dot(d));
            min = min.min(q);
            max = max.max(q);
        }
        let size = Vec2::new(width as f32, height as f32);
        let scale = (size / (max - min).max(Vec2::splat(1e-4))).min_element() * 0.79 * camera.zoom;
        let target = camera.focus.map_or((min + max) * 0.5, |p| {
            let d = ((p - center) / diagonal).as_vec3();
            Vec2::new(axes[0].dot(d), -axes[1].dot(d))
        });
        let offset = size * 0.5 - target * scale + camera.pan * size.min_element();
        let floor = ((bounds.min.y - center.y) / diagonal) as f32;
        Self {
            width,
            height,
            axes,
            center,
            diagonal,
            scale,
            offset,
            floor,
        }
    }
    pub fn center_on(&mut self, original: &Mesh, relative: Vec2) {
        if relative == Vec2::splat(0.5) {
            return;
        }
        let mut min = Vec2::splat(f32::INFINITY);
        let mut max = -min;
        for &p in &original.p {
            let point = self
                .project(((p - self.center) / self.diagonal).as_vec3())
                .truncate();
            min = min.min(point);
            max = max.max(point);
        }
        self.offset +=
            Vec2::new(self.width as f32, self.height as f32) * 0.5 - (min + relative * (max - min));
    }
    fn project(&self, p: Vec3) -> Vec3 {
        let x = self.axes[0].dot(p);
        let y = -self.axes[1].dot(p);
        (self.offset + Vec2::new(x, y) * self.scale).extend(self.axes[2].dot(p) * self.scale)
    }
    fn orient(&self, n: Vec3) -> Vec3 {
        Vec3::new(
            self.axes[0].dot(n),
            self.axes[1].dot(n),
            self.axes[2].dot(n),
        )
    }
}

pub struct Display<'a> {
    pub mode: Mode,
    pub heat: Option<&'a Heat>,
    pub limit: f64,
    pub planes: Option<&'a [usize]>,
    pub grid: bool,
    pub result: bool,
    pub quality: bool,
}
impl Default for Display<'_> {
    fn default() -> Self {
        Self {
            mode: Mode::Solid,
            heat: None,
            limit: 0.,
            planes: None,
            grid: true,
            result: false,
            quality: true,
        }
    }
}

pub fn heat_color(t: f32) -> [u8; 3] {
    let ramp = [
        [31, 91, 175],
        [29, 179, 210],
        [71, 219, 161],
        [255, 213, 86],
        [255, 83, 60],
        [200, 46, 105],
    ];
    let q = t.clamp(0., 1.25) * 4.;
    let i = (q as usize).min(ramp.len() - 2);
    std::array::from_fn(|k| {
        (ramp[i][k] as f32 + (ramp[i + 1][k] as f32 - ramp[i][k] as f32) * (q - i as f32)) as u8
    })
}
fn rgb([r, g, b]: [u8; 3]) -> Vec3 {
    Vec3::new(r as f32, g as f32, b as f32)
}
fn pixel(c: Vec3) -> [u8; 4] {
    [c.x as u8, c.y as u8, c.z as u8, 255]
}
fn palette(region: usize) -> Vec3 {
    if region == NONE {
        return Vec3::new(87., 104., 123.);
    }
    rgb([
        [58, 188, 171],
        [232, 164, 92],
        [118, 146, 238],
        [132, 203, 220],
        [200, 123, 136],
        [143, 202, 131],
        [179, 142, 221],
        [208, 204, 120],
    ][region % 8])
}

struct Buffers {
    z: Vec<f32>,
    normal: Vec<Vec3>,
    color: Vec<Vec3>,
    shadow: Vec<f32>,
}
#[derive(Clone, Copy)]
struct Vertex {
    screen: Vec3,
    shadow: Vec3,
}

fn rasterize(v: Points2, w: usize, h: usize, mut draw: impl FnMut(usize, Vec3)) {
    let [a, b, c] = v;
    let min = a.min(b).min(c).ceil().max(Vec2::ZERO);
    let max = a
        .max(b)
        .max(c)
        .floor()
        .min(Vec2::new(w as f32 - 1., h as f32 - 1.));
    if min.x > max.x || min.y > max.y {
        return;
    }
    let e = b - a;
    let g = c - a;
    let det = e.perp_dot(g);
    if det.abs() < 1e-7 {
        return;
    }
    let inv = det.recip();
    for y in min.y as usize..=max.y as usize {
        for x in min.x as usize..=max.x as usize {
            let p = Vec2::new(x as f32, y as f32) - a;
            let u = p.perp_dot(g) * inv;
            let v = e.perp_dot(p) * inv;
            if u >= -1e-5 && v >= -1e-5 && u + v <= 1.00001 {
                draw(y * w + x, Vec3::new(1. - u - v, u, v));
            }
        }
    }
}
type Points2 = [Vec2; 3];

fn shade(n: Vec3, albedo: Vec3, metal: f32, rough: f32) -> Vec3 {
    // Dos fuentes de estudio, relleno de hemisferio y reflejo rasante.
    let key = Vec3::new(-0.49, 0.73, 0.47);
    let dot = n.dot(key);
    let fill = n.dot(Vec3::new(0.77, 0.40, 0.49)).max(0.);
    let light = 0.44 + 0.12 * n.y + 0.40 * dot.max(0.) + 0.14 * fill;
    let gleam = n
        .dot(Vec3::new(-0.30, 0.43, 0.851))
        .max(0.)
        .powf(12. + (1. - rough) * 48.);
    let edge = (1. - n.z.abs().min(1.)).powi(3);
    let rim = (n.x * 0.8 + n.y * 0.5).clamp(0., 1.);
    albedo * light
        + Vec3::new(235., 246., 255.) * ((0.12 + metal * 0.38) * gleam + (0.10 + rim * 0.38) * edge)
        + Vec3::new(9., 11., 16.) * (1. - dot.max(0.))
}

fn draw_faces(m: &Mesh, view: View, display: &Display<'_>, buffers: &mut Buffers) {
    let tangents = (display.mode == Mode::Textured
        && display.quality
        && m.materials.iter().any(|mat| mat.normal.is_some()))
    .then(|| crate::tangent::Tangents::new(m));
    let vertices: Vec<_> =
        m.p.iter()
            .map(|&x| {
                let p = ((x - view.center) / view.diagonal).as_vec3();
                let h = p.y - view.floor;
                let shadow = view.project(Vec3::new(p.x + 0.16 * h, view.floor, p.z - 0.18 * h));
                Vertex {
                    screen: view.project(p),
                    shadow,
                }
            })
            .collect();
    let w = view.width;
    let h = view.height;
    let solid = if display.result {
        Vec3::new(154., 218., 209.)
    } else {
        Vec3::new(199., 208., 224.)
    };
    let threshold = (display.limit as f32).max((view.diagonal * 1e-8) as f32);
    for (i, &tri) in m.f.iter().enumerate() {
        let points = tri.map(|v| vertices[v as usize]);
        if display.quality && view.axes[2].y > 0.015 {
            rasterize(points.map(|v| v.shadow.truncate()), w, h, |idx, _| {
                buffers.shadow[idx] = 1.
            });
        }
        let xy = points.map(|v| v.screen.truncate());
        let depths = Vec3::from_array(points.map(|v| v.screen.z));
        let face = view.orient(m.normal(i).as_vec3());
        let surface = m.surface[i];
        let mat = &m.materials[surface.mat as usize];
        let mut ns = surface
            .normals
            .map_or([face; 3], |n| n.map(|q| view.orient(q)));
        if display.mode == Mode::Wire {
            ns = [face; 3];
        }
        let mut tint = solid;
        if display.mode == Mode::Textured {
            tint = Vec3::from_array([mat.base[0], mat.base[1], mat.base[2]])
                .max(Vec3::ZERO)
                .powf(1. / 2.2)
                * 255.;
        }
        if display.mode == Mode::Regions {
            tint = palette(display.planes.map_or(NONE, |v| v[i]));
        }
        let uv = surface.uv.unwrap_or_default();
        let material_display = display.mode == Mode::Textured;
        let normal_frame = tangents
            .as_ref()
            .filter(|_| mat.normal.is_some() && surface.uv.is_some())
            .map(|frames| {
                [0, 1, 2].map(|k| {
                    let v = frames.get(i, k);
                    view.orient(v.truncate()).extend(v.w)
                })
            });
        let area = (xy[1] - xy[0]).perp_dot(xy[2] - xy[0]).abs();
        let heights = Vec3::from_array(
            [0, 1, 2].map(|k| area / xy[(k + 1) % 3].distance(xy[(k + 2) % 3]).max(1e-7)),
        );
        let distances = display
            .heat
            .map(|heat| Vec3::from_array(tri.map(|v| heat.vertices[v as usize])));
        rasterize(xy, w, h, |idx, bary| {
            let depth = depths.dot(bary);
            if depth <= buffers.z[idx] {
                return;
            }
            let mut n = (ns[0] * bary.x + ns[1] * bary.y + ns[2] * bary.z)
                .try_normalize()
                .unwrap_or(face);
            let mut color = tint;
            let (mut met, mut rough) = if material_display {
                (mat.metallic, mat.roughness)
            } else {
                (0.32, 0.56)
            };
            if material_display && surface.uv.is_some() {
                let tex = uv[0] * bary.x + uv[1] * bary.y + uv[2] * bary.z;
                if let Some(texture) = &mat.metallic_roughness {
                    let [_, g, b, _] = texture.bilinear(tex);
                    rough *= g as f32 / 255.;
                    met *= b as f32 / 255.;
                }
                if let Some(albedo) = &mat.albedo {
                    let [r, g, b, a] = albedo.bilinear(tex);
                    if mat.alpha_mode != "OPAQUE"
                        && a as f32 / 255. * mat.base[3] < mat.alpha_cutoff
                    {
                        return;
                    }
                    color *= rgb([r, g, b]) / 255.;
                }
                if let (Some(normal), Some([f, g, h])) = (&mat.normal, normal_frame) {
                    let frame = f * bary.x + g * bary.y + h * bary.z;
                    let t = frame.truncate();
                    let [r, g, blue, _] = normal.bilinear(tex);
                    let local = rgb([r, g, blue]) / 127.5 - Vec3::ONE;
                    let tu = (t - n * n.dot(t)).normalize_or_zero();
                    let bu = n.cross(tu) * if frame.w < 0. { -1. } else { 1. };
                    n = (tu * local.x * mat.normal_scale
                        + bu * local.y * mat.normal_scale
                        + n * local.z)
                        .normalize_or_zero();
                }
            }
            if n.z < 0. {
                n = -n;
            }
            let mut c = shade(n, color, met, rough);
            if display.mode == Mode::Heat {
                if let (Some(d), Some(heat)) = (distances, display.heat) {
                    let center = bary.min_element().max(0.);
                    let err = (bary - Vec3::splat(center)).dot(d) + 3. * center * heat.centers[i];
                    c = rgb(heat_color(err / threshold)) * (0.78 + 0.22 * n.z);
                }
            } else if display.mode == Mode::Wire {
                let line = (heights * bary).min_element();
                let strength = (1.1 - line).clamp(0., 1.)
                    * (0.47 + 0.48 * (heights.min_element() / 5.).min(1.));
                c = c.lerp(Vec3::new(11., 25., 32.), strength);
            }
            buffers.z[idx] = depth;
            buffers.normal[idx] = n;
            buffers.color[idx] = c;
        });
    }
}
fn blur(data: &mut [f32], w: usize, h: usize, r: usize) {
    let mut tmp = vec![0.; w * h];
    for _ in 0..2 {
        for y in 0..h {
            let row = &data[y * w..(y + 1) * w];
            let mut sum: f32 = row[..r].iter().sum();
            for x in 0..w {
                if x + r < w {
                    sum += row[x + r];
                }
                if x > r {
                    sum -= row[x - r - 1];
                }
                tmp[y * w + x] = sum / (2 * r + 1) as f32;
            }
        }
        for x in 0..w {
            let mut sum: f32 = (0..r).map(|y| tmp[y * w + x]).sum();
            for y in 0..h {
                if y + r < h {
                    sum += tmp[(y + r) * w + x];
                }
                if y > r {
                    sum -= tmp[(y - r - 1) * w + x];
                }
                data[y * w + x] = sum / (2 * r + 1) as f32;
            }
        }
    }
}

fn background(x: f32, y: f32, view: View, shadow: f32, grid: bool) -> Vec3 {
    let w = view.width as f32;
    let h = view.height as f32;
    let uv = Vec2::new(x / w - 0.5, y / h - 0.38);
    let mut color = Vec3::new(28., 35., 43.) - Vec3::new(14., 16., 17.) * uv.length_squared();
    let [right, up, front] = view.axes;
    if grid && front.y > 0.015 {
        let q = (Vec2::new(x, y) - view.offset) / view.scale;
        let base = right * q.x - up * q.y;
        let point = base + front * ((view.floor - base.y) / front.y);
        let step = 0.1;
        let v = Vec2::new(point.x, point.z) / step;
        let d = (v - v.round()).abs();
        let slope = Vec2::new(
            (1. - front.z.powi(2)).max(0.0001).sqrt(),
            (1. - front.x.powi(2)).max(0.0001).sqrt(),
        );
        let px = d * step * view.scale * front.y / slope;
        let fade = (1. - (point.x * point.x + point.z * point.z) * 0.65).clamp(0., 1.);
        color += Vec3::new(12., 16., 18.) * (1. - px.min_element()).clamp(0., 1.) * fade;
    }
    color * (1. - shadow * 0.57)
}

fn ambient(buffer: &Buffers, idx: usize, w: usize, h: usize, scale: f32) -> f32 {
    let (x, y) = (idx % w, idx / w);
    let depth = buffer.z[idx];
    let n = buffer.normal[idx];
    let mut sum = 0.;
    let radius = (scale * 0.065).clamp(4., 65.);
    for &(dx, dy) in &[
        (1., 0.),
        (0., 1.),
        (-1., 0.),
        (0., -1.),
        (0.71, 0.71),
        (0.71, -0.71),
        (-0.71, 0.71),
        (-0.71, -0.71),
    ] {
        let mut worst = 0f32;
        for r in [2., radius * 0.25, radius * 0.58, radius] {
            let u = (r * dx).round() as i32;
            let v = (r * dy).round() as i32;
            let a = (x as i32 + u) as usize;
            let b = (y as i32 + v) as usize;
            if a >= w || b >= h {
                continue;
            }
            let dz = buffer.z[b * w + a] - depth;
            if !dz.is_finite() || dz.abs() > 2.2 * radius {
                continue;
            }
            let diff = Vec3::new(u as f32, -v as f32, dz);
            let distance = diff.length().max(1.);
            let occ = (n.dot(diff) / distance - 0.12) * (1. - distance / (2.4 * radius)).max(0.);
            worst = worst.max(occ);
        }
        sum += worst;
    }
    (1. - sum * 0.106).clamp(0.43, 1.)
}

pub fn render(m: &Mesh, view: View, display: &Display<'_>) -> RgbaImage {
    frame(m, view, display, false)
}

/// Conserva el RGB del fondo para medir píxeles mixtos. El canal alfa
/// indica solo si la muestra intercepta geometría.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn comparison_frame(m: &Mesh, view: View) -> RgbaImage {
    frame(
        m,
        view,
        &Display {
            mode: Mode::Textured,
            grid: false,
            ..Default::default()
        },
        true,
    )
}

fn frame(m: &Mesh, view: View, display: &Display<'_>, mark_coverage: bool) -> RgbaImage {
    let (w, h) = (view.width, view.height);
    let n = w * h;
    let mut buffers = Buffers {
        z: vec![f32::NEG_INFINITY; n],
        normal: vec![Vec3::ZERO; n],
        color: vec![Vec3::ZERO; n],
        shadow: vec![0.; n],
    };
    draw_faces(m, view, display, &mut buffers);
    if display.quality && w >= 4 && h >= 4 {
        blur(
            &mut buffers.shadow,
            w,
            h,
            (view.scale * 0.022).clamp(2., (w.min(h) / 2) as f32) as usize,
        );
    }
    let mut output = vec![0u8; n * 4];
    output
        .par_chunks_mut(w * 4)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, p) in row.chunks_exact_mut(4).enumerate() {
                let idx = y * w + x;
                let color = if buffers.z[idx].is_finite() {
                    let ao = if display.quality && display.mode != Mode::Heat {
                        ambient(&buffers, idx, w, h, view.scale)
                    } else {
                        1.
                    };
                    buffers.color[idx] * ao
                } else {
                    background(x as f32, y as f32, view, buffers.shadow[idx], display.grid)
                };
                p.copy_from_slice(&pixel(color));
                if mark_coverage && !buffers.z[idx].is_finite() {
                    p[3] = 0;
                }
            }
        });
    RgbaImage::from_raw(w as u32, h as u32, output).unwrap()
}

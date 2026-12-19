//! Formatos locales. Las rutas que vienen del archivo no pueden abrir una URL ni salir de su carpeta.
mod draw;
mod read_gltf;
pub use draw::DrawStats;
pub use read_gltf::from_glb;
mod write;
pub use write::{encode_glb, glb, save};

/// Evita que una salida de una comparación sobrescriba su propia referencia.
pub fn protect(input: &Path, output: &Path) -> Result<()> {
    if output.try_exists()? {
        ensure!(
            input.canonicalize()? != output.canonicalize()?,
            "Elige un archivo de salida distinto del original."
        );
    }
    Ok(())
}

use crate::mesh::*;
use anyhow::{Context, Result, bail, ensure};
use glam::{DVec3, Vec2, Vec3};
use std::{
    fs::{self, File},
    io::BufReader,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

pub fn load(path: &Path) -> Result<Mesh> {
    let ext = extension(path);
    let load_inner = || -> Result<Mesh> {
        let mesh = match ext.as_str() {
            "obj" => read_obj(path)?,
            "stl" => read_stl(path)?,
            "ply" => read_ply(path)?,
            "glb" | "gltf" => read_gltf::load(path)?,
            _ => bail!("Se admite OBJ, STL, PLY, GLB o GLTF"),
        };
        mesh.finish()
    };
    std::panic::catch_unwind(load_inner)
        .map_err(|_| anyhow::anyhow!("Datos dañados o incompatibles"))?
        .with_context(|| format!("No se pudo leer {}", path.display()))
}
fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|x| x.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}
fn local(root: &Path, rel: &Path) -> Result<PathBuf> {
    ensure!(
        rel.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
            && !rel.to_string_lossy().contains(':'),
        "Referencia externa bloqueada"
    );
    let abs = root.join(rel).canonicalize()?;
    ensure!(
        abs.starts_with(root.canonicalize()?),
        "Referencia externa bloqueada"
    );
    Ok(abs)
}
fn texture(data: Vec<u8>) -> Result<Texture> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(&data)).with_guessed_format()?;
    let format = reader.format();
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    reader.limits(limits);
    let pixels = reader.decode()?.into_rgba8();
    let mime = match format {
        Some(image::ImageFormat::Png) => "image/png",
        Some(image::ImageFormat::Jpeg) => "image/jpeg",
        _ => return Texture::from_png(pixels),
    };
    Ok(Texture {
        pixels: Arc::new(pixels),
        encoded: Arc::new(data),
        mime,
    })
}
fn read_stl(path: &Path) -> Result<Mesh> {
    let data = stl_io::read_stl(&mut BufReader::new(File::open(path)?))?;
    let mut m = Mesh {
        p: data
            .vertices
            .iter()
            .map(|p| Vec3::from_array(p.0).as_dvec3())
            .collect(),
        ..Default::default()
    };
    for f in data.faces {
        m.face(f.vertices.map(|i| i as u32), Surface::default());
    }
    Ok(m)
}

/// Proyecta el polígono en su plano dominante para admitir también caras cóncavas.
fn triangles(poly: &[u32], pos: &[DVec3]) -> Result<Vec<[usize; 3]>> {
    ensure!(
        poly.iter().all(|&i| (i as usize) < pos.len()),
        "Índice inválido"
    );
    if poly.len() < 3 {
        return Ok(vec![]);
    }
    if poly.len() == 3 {
        return Ok(vec![[0, 1, 2]]);
    }
    let mut n = DVec3::ZERO;
    let base = pos[poly[0] as usize];
    for i in 1..poly.len() - 1 {
        n += (pos[poly[i] as usize] - base).cross(pos[poly[i + 1] as usize] - base);
    }
    let a = n.abs().max_position();
    let mut xy = Vec::with_capacity(poly.len() * 2);
    for &v in poly {
        let p = pos[v as usize] - base;
        xy.extend([p[(a + 1) % 3], p[(a + 2) % 3]]);
    }
    let idx = earcutr::earcut(&xy, &[], 2)
        .map_err(|_| anyhow::anyhow!("Polígono sin triangulación válida"))?;
    ensure!(!idx.is_empty(), "Polígono degenerado");
    Ok(idx
        .chunks_exact(3)
        .map(|t| {
            if n[a] < 0. {
                [t[0], t[2], t[1]]
            } else {
                [t[0], t[1], t[2]]
            }
        })
        .collect())
}
fn read_obj(path: &Path) -> Result<Mesh> {
    let root = path
        .canonicalize()?
        .parent()
        .context("Ruta sin directorio")?
        .to_owned();
    let mut reader = BufReader::new(File::open(path)?);
    let opts = tobj::LoadOptions {
        single_index: true,
        ignore_lines: true,
        ignore_points: true,
        ..Default::default()
    };
    let (models, materials) = tobj::load_obj_buf(&mut reader, &opts, |p| {
        let p = local(&root, p).map_err(|_| tobj::LoadError::OpenFileFailed)?;
        let (mut materials, names) = tobj::load_mtl(&p)?;
        let base = p
            .parent()
            .and_then(|d| d.strip_prefix(&root).ok())
            .unwrap_or(Path::new(""));
        for mat in &mut materials {
            for attr in [&mut mat.diffuse_texture, &mut mat.normal_texture]
                .into_iter()
                .flatten()
            {
                *attr = base.join(&*attr).to_string_lossy().into_owned();
            }
        }
        Ok((materials, names))
    })?;
    let mut m = Mesh::default();
    match materials {
        Ok(mats) => {
            for mat in mats {
                let [r, g, b] = mat.diffuse.unwrap_or([1.; 3]);
                let mut fetch = |name: Option<String>| -> Option<Texture> {
                    let name = name?;
                    let read = || texture(fs::read(local(&root, Path::new(&name))?)?);
                    match read() {
                        Ok(t) => Some(t),
                        Err(_) => {
                            m.warn(format!("No se cargó {name}"));
                            None
                        }
                    }
                };
                let albedo = fetch(mat.diffuse_texture);
                let normal = fetch(mat.normal_texture);
                m.materials.push(Material {
                    name: mat.name,
                    base: [r, g, b, mat.dissolve.unwrap_or(1.)],
                    albedo,
                    normal,
                    ..Default::default()
                });
            }
        }
        Err(_) => m.warn("No se pudo leer el archivo de materiales MTL"),
    }
    for model in models {
        let a = model.mesh;
        let base = m.p.len() as u32;
        m.p.extend(
            a.positions
                .chunks_exact(3)
                .map(|p| Vec3::from_slice(p).as_dvec3()),
        );
        let mat = a.material_id.map_or(0, |i| i + 1);
        let mat = if mat < m.materials.len() {
            mat as u32
        } else {
            0
        };
        let uv = a.texcoords.len() * 3 == a.positions.len() * 2;
        let normals = a.normals.len() == a.positions.len();
        let arities = if a.face_arities.is_empty() {
            vec![3; a.indices.len() / 3]
        } else {
            a.face_arities
        };
        let mut start = 0;
        for n in arities {
            let end = start + n as usize;
            let ids = a.indices.get(start..end).context("Cara OBJ incompleta")?;
            let poly: Vec<_> = ids.iter().map(|&v| base + v).collect();
            for ix in triangles(&poly, &m.p)? {
                let v = ix.map(|i| ids[i] as usize);
                m.face(
                    ix.map(|i| poly[i]),
                    Surface {
                        mat,
                        uv: uv.then(|| {
                            v.map(|j| Vec2::new(a.texcoords[j * 2], 1. - a.texcoords[j * 2 + 1]))
                        }),
                        normals: normals.then(|| {
                            v.map(|j| Vec3::from_slice(&a.normals[j * 3..]).normalize_or_zero())
                        }),
                    },
                );
            }
            start = end;
        }
    }
    Ok(m)
}
fn read_ply(path: &Path) -> Result<Mesh> {
    use ply_rs::{
        parser::Parser,
        ply::{DefaultElement, Property::*},
    };
    let mut reader = BufReader::new(File::open(path)?);
    let data = Parser::<DefaultElement>::new().read_ply(&mut reader)?;
    let vertices = data.payload.get("vertex").context("PLY sin vértices")?;
    let mut m = Mesh::default();
    let mut uv = Vec::new();
    let mut normals = Vec::new();
    for v in vertices {
        let get = |key: &str| match v.get(key)? {
            Float(x) => Some(*x as f64),
            Double(x) => Some(*x),
            Int(x) => Some(*x as f64),
            Short(x) => Some(*x as f64),
            UInt(x) => Some(*x as f64),
            UShort(x) => Some(*x as f64),
            UChar(x) => Some(*x as f64),
            Char(x) => Some(*x as f64),
            _ => None,
        };
        m.p.push(DVec3::new(
            get("x").context("Falta x")?,
            get("y").context("Falta y")?,
            get("z").context("Falta z")?,
        ));
        if let (Some(x), Some(y)) = (get("u").or_else(|| get("s")), get("v").or_else(|| get("t"))) {
            uv.push(Vec2::new(x as f32, 1. - y as f32));
        }
        if let (Some(x), Some(y), Some(z)) = (get("nx"), get("ny"), get("nz")) {
            normals.push(Vec3::new(x as f32, y as f32, z as f32).normalize_or_zero());
        }
    }
    for f in data
        .payload
        .get("face")
        .context("Se requiere una malla PLY con caras")?
    {
        let indices: Vec<u32> = match f.get("vertex_indices").or_else(|| f.get("vertex_index")) {
            Some(ListInt(v)) => v.iter().map(|&x| x as u32).collect(),
            Some(ListUInt(v)) => v.clone(),
            Some(ListShort(v)) => v.iter().map(|&x| x as u32).collect(),
            Some(ListUShort(v)) => v.iter().map(|&x| x as u32).collect(),
            Some(ListUChar(v)) => v.iter().map(|&x| x as u32).collect(),
            _ => bail!("Lista de índices PLY incompatible"),
        };
        for ix in triangles(&indices, &m.p)? {
            let t = ix.map(|j| indices[j]);
            m.face(
                t,
                Surface {
                    mat: 0,
                    uv: (uv.len() == m.p.len()).then(|| t.map(|i| uv[i as usize])),
                    normals: (normals.len() == m.p.len()).then(|| t.map(|i| normals[i as usize])),
                },
            );
        }
    }
    Ok(m)
}

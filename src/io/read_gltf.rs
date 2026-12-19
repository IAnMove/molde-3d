use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use glam::{DMat4, Mat4};
use gltf::{Gltf, Node, mesh::Mode};

fn uri(root: Option<&Path>, source: &str) -> Result<Vec<u8>> {
    if let Some(data) = source.strip_prefix("data:") {
        let (tag, data) = data.split_once(',').context("URI de datos inválido")?;
        ensure!(tag.ends_with(";base64"), "Se esperan datos base64");
        return Ok(STANDARD.decode(data)?);
    }
    let root = root.context("El GLB debe incluir todos sus datos e imágenes")?;
    let decoded = percent_encoding::percent_decode_str(source).decode_utf8()?;
    Ok(fs::read(local(root, Path::new(decoded.as_ref()))?)?)
}

pub(super) fn load(path: &Path) -> Result<Mesh> {
    let root = path
        .canonicalize()?
        .parent()
        .context("Ruta sin directorio")?
        .to_owned();
    decode(Gltf::open(path)?, Some(&root))
}

/// Entrada en memoria, también usada por WebAssembly. Ninguna referencia
/// externa puede provocar una lectura de disco o una solicitud de red.
pub fn from_glb(data: &[u8]) -> Result<Mesh> {
    ensure!(data.starts_with(b"glTF"), "Elige un archivo GLB binario.");
    let doc = Gltf::from_slice(data)?;
    for image in doc.images() {
        if let gltf::image::Source::Uri { uri, .. } = image.source() {
            ensure!(
                uri.starts_with("data:"),
                "El GLB tiene imágenes externas. Empaquétalas al exportar."
            );
        }
    }
    decode(doc, None)?.finish()
}

fn decode(mut doc: Gltf, root: Option<&Path>) -> Result<Mesh> {
    if let Some(ext) = doc.extensions_required().next() {
        bail!(
            "El glTF necesita una extensión no compatible ({ext}). Exporta glTF 2.0 sin compresión."
        );
    }
    let mut out = Mesh::default();
    let mut buffers = Vec::new();
    let mut blob = doc.blob.take();
    for buffer in doc.buffers() {
        let bytes = match buffer.source() {
            gltf::buffer::Source::Bin => blob.take().context("Falta el bloque binario GLB")?,
            gltf::buffer::Source::Uri(s) => uri(root, s)?,
        };
        ensure!(bytes.len() >= buffer.length(), "Búfer glTF cortado");
        buffers.push(bytes);
    }
    let mut images = vec![];
    for img in doc.images() {
        let read = || -> Result<Texture> {
            let bytes = match img.source() {
                gltf::image::Source::Uri { uri: s, .. } => uri(root, s)?,
                gltf::image::Source::View { view, .. } => buffers[view.buffer().index()]
                    .get(view.offset()..view.offset() + view.length())
                    .context("Vista de imagen inválida")?
                    .to_vec(),
            };
            texture(bytes)
        };
        images.push(match read() {
            Ok(t) => Some(t),
            Err(e) => {
                out.warn(format!("Textura {} omitida. {e}", img.index()));
                None
            }
        });
    }
    for a in doc.materials() {
        let p = a.pbr_metallic_roughness();
        let mut tex = |uv: u32, index: usize| {
            if uv != 0 {
                out.warn("Solo se admite el primer canal UV");
                return None;
            }
            images[index].clone()
        };
        let albedo = p
            .base_color_texture()
            .and_then(|i| tex(i.tex_coord(), i.texture().source().index()));
        let normal = a
            .normal_texture()
            .and_then(|i| tex(i.tex_coord(), i.texture().source().index()));
        let metallic_roughness = p
            .metallic_roughness_texture()
            .and_then(|i| tex(i.tex_coord(), i.texture().source().index()));
        let alpha_mode = match a.alpha_mode() {
            gltf::material::AlphaMode::Blend => "BLEND",
            gltf::material::AlphaMode::Mask => "MASK",
            _ => "OPAQUE",
        }
        .into();
        out.materials.push(Material {
            name: a.name().map_or_else(
                || format!("Material {}", a.index().unwrap_or_default() + 1),
                str::to_owned,
            ),
            base: p.base_color_factor(),
            metallic: p.metallic_factor(),
            roughness: p.roughness_factor(),
            albedo,
            normal,
            normal_scale: a.normal_texture().map_or(1., |n| n.scale()),
            metallic_roughness,
            two_sided: a.double_sided(),
            alpha_mode,
            alpha_cutoff: a.alpha_cutoff().unwrap_or(0.5),
        });
    }
    if doc.animations().len() > 0 {
        out.warn("Se usó la pose estática de los nodos. Las animaciones se omiten.");
    }
    if let Some(scene) = doc.default_scene().or_else(|| doc.scenes().next()) {
        for n in scene.nodes() {
            node(n, DMat4::IDENTITY, &buffers, &mut out, 0)?;
        }
    } else {
        for mesh in doc.meshes() {
            primitive_mesh(mesh, DMat4::IDENTITY, &buffers, &mut out)?;
        }
    }
    Ok(out)
}

fn node(n: Node<'_>, parent: DMat4, buffers: &[Vec<u8>], m: &mut Mesh, depth: u32) -> Result<()> {
    ensure!(depth < 256, "Jerarquía glTF cíclica o excesiva");
    ensure!(
        n.skin().is_none(),
        "Las mallas con esqueleto deben convertirse primero en objetos estáticos"
    );
    let world = parent * Mat4::from_cols_array_2d(&n.transform().matrix()).as_dmat4();
    if let Some(geometry) = n.mesh() {
        primitive_mesh(geometry, world, buffers, m)?;
    }
    for child in n.children() {
        node(child, world, buffers, m, depth + 1)?;
    }
    Ok(())
}
fn primitive_mesh(
    geometry: gltf::Mesh<'_>,
    world: DMat4,
    buffers: &[Vec<u8>],
    m: &mut Mesh,
) -> Result<()> {
    let det = world.determinant();
    ensure!(det.is_finite() && det != 0., "Transformación singular");
    let normal_matrix = world.inverse().transpose();
    for p in geometry.primitives() {
        if !matches!(
            p.mode(),
            Mode::Triangles | Mode::TriangleFan | Mode::TriangleStrip
        ) {
            m.warn("Se omitieron líneas o puntos");
            continue;
        }
        if p.morph_targets().len() > 0 {
            m.warn("Se omitieron morph targets");
        }
        let reader = p.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
        let base = m.p.len();
        m.p.extend(
            reader
                .read_positions()
                .context("Faltan posiciones")?
                .map(|v| world.transform_point3(Vec3::from_array(v).as_dvec3())),
        );
        let n = m.p.len() - base;
        ensure!(m.p.len() < u32::MAX as usize, "Malla demasiado grande");
        let uvs = reader
            .read_tex_coords(0)
            .map(|uv| uv.into_f32().map(Vec2::from_array).collect::<Vec<_>>());
        let normals = reader.read_normals().map(|ns| {
            ns.map(|v| {
                normal_matrix
                    .transform_vector3(Vec3::from_array(v).as_dvec3())
                    .normalize_or_zero()
                    .as_vec3()
            })
            .collect::<Vec<_>>()
        });
        ensure!(
            uvs.as_ref().is_none_or(|a| a.len() == n)
                && normals.as_ref().is_none_or(|a| a.len() == n),
            "Atributos glTF incompletos"
        );
        let idx: Vec<u32> = reader
            .read_indices()
            .map_or_else(|| (0..n as u32).collect(), |x| x.into_u32().collect());
        ensure!(
            idx.iter().all(|&x| (x as usize) < n),
            "Índices glTF inválidos"
        );
        let mat = p.material().index().map_or(0, |i| i as u32 + 1);
        let mut emit = |mut tri: Tri| {
            if det < 0. {
                tri.swap(1, 2);
            }
            m.face(
                tri.map(|v| base as u32 + v),
                Surface {
                    mat,
                    uv: uvs.as_ref().map(|u| tri.map(|v| u[v as usize])),
                    normals: normals.as_ref().map(|ns| tri.map(|v| ns[v as usize])),
                },
            );
        };
        match p.mode() {
            Mode::Triangles => {
                ensure!(
                    idx.len().is_multiple_of(3),
                    "Lista de triángulos incompleta"
                );
                for v in idx.chunks_exact(3) {
                    emit([v[0], v[1], v[2]]);
                }
            }
            Mode::TriangleFan => {
                for i in 2..idx.len() {
                    emit([idx[0], idx[i - 1], idx[i]]);
                }
            }
            Mode::TriangleStrip => {
                for i in 2..idx.len() {
                    let j = i % 2;
                    emit([idx[i - 2 + j], idx[i - 1 - j], idx[i]]);
                }
            }
            _ => unreachable!(),
        }
    }
    Ok(())
}

use super::*;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    io::{BufWriter, Write},
};

pub fn save(path: &Path, m: &Mesh) -> Result<u64> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    match extension(path).as_str() {
        "glb" => {
            let data = glb(m)?;
            fs::write(path, &data)?;
            Ok(data.len() as u64)
        }
        "obj" => obj(path, m),
        _ => bail!("Elige .glb o .obj para exportar"),
    }
}

fn normal(m: &Mesh, i: usize) -> [Vec3; 3] {
    let n = m.normal(i).as_vec3();
    m.surface[i]
        .normals
        .map_or([n; 3], |ns| ns.map(|v| v.try_normalize().unwrap_or(n)))
}

fn obj(path: &Path, m: &Mesh) -> Result<u64> {
    let mut dst = BufWriter::new(File::create(path)?);
    let lib = path.with_extension("mtl");
    let stem = path
        .file_stem()
        .context("Nombre de salida vacío")?
        .to_string_lossy();
    let mut mtl = BufWriter::new(File::create(&lib)?);
    let mut bytes = 0;
    writeln!(dst, "# Molde\nmtllib {stem}.mtl")?;
    for (i, a) in m.materials.iter().enumerate() {
        let [r, g, b, alpha] = a.base;
        writeln!(mtl, "newmtl m{i}\nKd {r} {g} {b}\nd {alpha}")?;
        for (name, t) in [("map_Kd", &a.albedo), ("norm", &a.normal)] {
            if let Some(t) = t {
                let ext = if t.mime == "image/jpeg" { "jpg" } else { "png" };
                let file = format!("{stem}_{i}_{name}.{ext}");
                fs::write(path.with_file_name(&file), t.encoded.as_slice())?;
                bytes += t.encoded.len() as u64;
                writeln!(mtl, "{name} {file}")?;
            }
        }
        writeln!(mtl)?;
    }
    for p in &m.p {
        writeln!(dst, "v {} {} {}", p.x, p.y, p.z)?;
    }
    let mut last = u32::MAX;
    let mut uv_index = 1;
    for (i, (f, s)) in m.f.iter().zip(&m.surface).enumerate() {
        if last != s.mat {
            last = s.mat;
            writeln!(dst, "usemtl m{last}")?;
        }
        for n in normal(m, i) {
            writeln!(dst, "vn {} {} {}", n.x, n.y, n.z)?;
        }
        if let Some(uv) = s.uv {
            for v in uv {
                writeln!(dst, "vt {} {}", v.x, 1. - v.y)?;
            }
        }
        write!(dst, "f")?;
        for (k, v) in f.iter().enumerate() {
            let id = i * 3 + k + 1;
            if s.uv.is_some() {
                write!(dst, " {}/{}/{}", v + 1, uv_index, id)?;
                uv_index += 1;
            } else {
                write!(dst, " {}//{}", v + 1, id)?;
            }
        }
        writeln!(dst)?;
    }
    dst.flush()?;
    mtl.flush()?;
    Ok(bytes + fs::metadata(path)?.len() + fs::metadata(lib)?.len())
}

#[derive(Default)]
struct Binary {
    stats: DrawStats,
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    images: Vec<Value>,
    textures: Vec<Value>,
    image_ids: HashMap<usize, usize>,
}
fn align(data: &mut Vec<u8>, pad: u8) {
    while !data.len().is_multiple_of(4) {
        data.push(pad);
    }
}
impl Binary {
    fn view(&mut self, bytes: &[u8]) -> usize {
        align(&mut self.bytes, 0);
        let id = self.views.len();
        self.views
            .push(json!({"buffer":0,"byteOffset":self.bytes.len(),"byteLength":bytes.len()}));
        self.bytes.extend_from_slice(bytes);
        id
    }
    fn texture(&mut self, t: &Texture) -> usize {
        let key = t.encoded.as_ptr() as usize;
        if let Some(&v) = self.image_ids.get(&key) {
            return v;
        }
        let view = self.view(&t.encoded);
        self.stats.textures += 1;
        self.stats.rgba8_bytes += t.pixels.as_raw().len() as u64;
        let id = self.images.len();
        self.images
            .push(json!({"bufferView":view,"mimeType":t.mime}));
        self.textures.push(json!({"source":id}));
        self.image_ids.insert(key, id);
        id
    }
    fn accessor(&mut self, bytes: &[u8], ty: &str, component: u32, n: usize) -> usize {
        let view = self.view(bytes);
        let id = self.accessors.len();
        self.accessors
            .push(json!({"bufferView":view,"componentType":component,"count":n,"type":ty}));
        id
    }
    fn floats<const N: usize>(&mut self, values: &[[f32; N]], ty: &str) -> usize {
        let bytes: Vec<_> = values
            .iter()
            .flatten()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        self.accessor(&bytes, ty, 5126, values.len())
    }
    fn material(&mut self, m: &Material, uv: bool) -> Value {
        let mut pbr = json!({"baseColorFactor":m.base,"metallicFactor":m.metallic,"roughnessFactor":m.roughness});
        let mut mat = json!({"name":m.name,"doubleSided":m.two_sided,"alphaMode":m.alpha_mode});
        if m.alpha_mode == "MASK" {
            mat["alphaCutoff"] = json!(m.alpha_cutoff);
        }
        if uv {
            if let Some(t) = &m.albedo {
                pbr["baseColorTexture"] = json!({"index":self.texture(t)});
            }
            if let Some(t) = &m.metallic_roughness {
                pbr["metallicRoughnessTexture"] = json!({"index":self.texture(t)});
            }
            if let Some(t) = &m.normal {
                mat["normalTexture"] = json!({"index":self.texture(t),"scale":m.normal_scale});
            }
        }
        mat["pbrMetallicRoughness"] = pbr;
        mat
    }
}

/// glTF 2.0 autocontenido. Se duplican vértices solo donde los atributos difieren.
pub fn glb(m: &Mesh) -> Result<Vec<u8>> {
    Ok(encode_glb(m, false)?.0)
}

/// Reordena solo primitivas opacas de salida, nunca el original usado para
/// las huellas deterministas. Evita perturbar el orden del alfa mezclado.
pub fn encode_glb(m: &Mesh, optimize: bool) -> Result<(Vec<u8>, DrawStats)> {
    ensure!(!m.f.is_empty(), "Malla vacía");
    let mut groups = BTreeMap::<(u32, bool), Vec<usize>>::new();
    for (i, s) in m.surface.iter().enumerate() {
        groups.entry((s.mat, s.uv.is_some())).or_default().push(i);
    }
    let mut b = Binary::default();
    let frames = crate::tangent::Tangents::new(m);
    let mut primitives = vec![];
    let mut materials = vec![];
    for ((mat, uv), faces) in groups {
        let mut positions = vec![];
        let mut normals = vec![];
        let mut texcoords = vec![];
        let with_normal_map = uv && m.materials[mat as usize].normal.is_some();
        let mut tangents = vec![];
        let mut indices = vec![];
        let mut ids = HashMap::new();
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for i in faces {
            let ns = normal(m, i);
            let u = m.surface[i].uv.unwrap_or_default();
            for k in 0..3 {
                let v = m.f[i][k];
                let tangent = if with_normal_map {
                    frames.get(i, k).to_array()
                } else {
                    [0.; 4]
                };
                let key = (
                    v,
                    ns[k].to_array().map(f32::to_bits),
                    u[k].to_array().map(f32::to_bits),
                    tangent.map(f32::to_bits),
                );
                let id = *ids.entry(key).or_insert_with(|| {
                    let p = m.p[v as usize].as_vec3();
                    lo = lo.min(p);
                    hi = hi.max(p);
                    positions.push(p.to_array());
                    normals.push(ns[k].to_array());
                    if uv {
                        texcoords.push(u[k].to_array());
                    }
                    if with_normal_map {
                        tangents.push(tangent);
                    }
                    (positions.len() - 1) as u32
                });
                indices.push(id);
            }
        }
        let stride = 24 + usize::from(uv) * 8 + usize::from(with_normal_map) * 16;
        let opaque = m.materials[mat as usize].alpha_mode == "OPAQUE";
        if let Some(permutation) =
            b.stats
                .primitive(&mut indices, positions.len(), stride, optimize && opaque)
        {
            draw::reorder(&mut positions, &permutation);
            draw::reorder(&mut normals, &permutation);
            draw::reorder(&mut texcoords, &permutation);
            draw::reorder(&mut tangents, &permutation);
        }
        let pos = b.floats(&positions, "VEC3");
        b.accessors[pos]["min"] = json!(lo.to_array());
        b.accessors[pos]["max"] = json!(hi.to_array());
        let mut attributes = json!({"POSITION":pos,"NORMAL":b.floats(&normals,"VEC3")});
        if uv {
            attributes["TEXCOORD_0"] = json!(b.floats(&texcoords, "VEC2"));
        }
        if with_normal_map {
            attributes["TANGENT"] = json!(b.floats(&tangents, "VEC4"));
        }
        let (bytes, ty): (Vec<u8>, u32) = if positions.len() < 65536 {
            (
                indices
                    .iter()
                    .flat_map(|&x| (x as u16).to_le_bytes())
                    .collect(),
                5123,
            )
        } else {
            (indices.iter().flat_map(|x| x.to_le_bytes()).collect(), 5125)
        };
        let idx = b.accessor(&bytes, "SCALAR", ty, indices.len());
        primitives.push(
            json!({"attributes":attributes,"indices":idx,"material":materials.len(),"mode":4}),
        );
        materials.push(b.material(&m.materials[mat as usize], uv));
    }
    let mut root = json!({
        "asset":{"version":"2.0","generator":"Molde"},"scene":0,"scenes":[{"nodes":[0]}],
        "nodes":[{"mesh":0,"name":"Molde"}],"meshes":[{"primitives":primitives}],
        "accessors":b.accessors,"bufferViews":b.views,"buffers":[{"byteLength":b.bytes.len()}],
        "materials":materials
    });
    if !b.images.is_empty() {
        root["images"] = json!(b.images);
        root["textures"] = json!(b.textures);
    }
    let mut json = serde_json::to_vec(&root)?;
    align(&mut json, b' ');
    align(&mut b.bytes, 0);
    let length = 28 + json.len() + b.bytes.len();
    ensure!(length <= u32::MAX as usize, "GLB supera 4 GiB");
    let mut buf = Vec::with_capacity(length);
    buf.extend(b"glTF");
    for x in [2, length as u32, json.len() as u32] {
        buf.extend(x.to_le_bytes());
    }
    buf.extend(b"JSON");
    buf.extend(json);
    buf.extend((b.bytes.len() as u32).to_le_bytes());
    buf.extend(b"BIN\0");
    buf.extend(b.bytes);
    Ok((buf, b.stats))
}

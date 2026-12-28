//! GLB 2.0 de un solo búfer. Los atributos se copian en su representación
//! original, incluidos pesos normalizados y desplazamientos dispersos.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value as V, json};
use std::collections::{BTreeSet, HashMap};

pub(super) fn id(v: &V) -> Result<usize> {
    let n = v.as_u64().context("Índice glTF inválido")?;
    usize::try_from(n).context("Índice glTF fuera de rango")
}
fn offset(v: &V) -> Result<usize> {
    if v.is_null() { Ok(0) } else { id(v) }
}
pub(super) fn list(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn word(b: &[u8], i: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(b.get(i..i + 4).context("GLB incompleto")?.try_into()?) as usize)
}
pub(super) fn split(bytes: &[u8]) -> Result<(V, &[u8])> {
    ensure!(
        bytes.len() >= 28
            && &bytes[..4] == b"glTF"
            && word(bytes, 4)? == 2
            && word(bytes, 8)? == bytes.len(),
        "GLB 2.0 incompleto o de otra versión"
    );
    let end = 20 + word(bytes, 12)?;
    ensure!(
        end + 8 <= bytes.len()
            && end % 4 == 0
            && &bytes[16..20] == b"JSON"
            && &bytes[end + 4..end + 8] == b"BIN\0"
            && end + 8 + word(bytes, end)? == bytes.len(),
        "Se requieren los bloques JSON y BIN de un GLB 2.0"
    );
    let doc: V = serde_json::from_slice(&bytes[20..end])?;
    ensure!(
        doc["asset"]["version"] == "2.0"
            && list(&doc["buffers"]).len() == 1
            && doc["buffers"][0]["uri"].is_null(),
        "Se requiere glTF 2.0 con un búfer interno"
    );
    let len = id(&doc["buffers"][0]["byteLength"])?;
    let bin = bytes
        .get(end + 8..)
        .and_then(|b| b.get(..len))
        .context("BIN truncado")?;
    ensure!(
        list(&doc["images"])
            .iter()
            .all(|i| i["bufferView"].is_number()
                || i["uri"].as_str().is_some_and(|u| u.starts_with("data:"))),
        "Hay imágenes externas"
    );
    for ext in list(&doc["extensionsUsed"])
        .iter()
        .chain(list(&doc["extensionsRequired"]))
    {
        let name = ext.as_str().unwrap_or_default();
        ensure!(
            name.starts_with("KHR_materials_")
                || matches!(
                    name,
                    "KHR_texture_transform"
                        | "KHR_texture_basisu"
                        | "EXT_texture_webp"
                        | "KHR_lights_punctual"
                        | "KHR_mesh_quantization"
                ),
            "Extensión de escena no comprobada: {name}"
        );
    }
    Ok((doc, bin))
}
fn pad(data: &mut Vec<u8>, pad: u8) {
    data.resize(data.len().next_multiple_of(4), pad)
}
pub(super) fn glb(doc: &V, mut buf: Vec<u8>) -> Result<Vec<u8>> {
    let mut json = serde_json::to_vec(doc)?;
    pad(&mut json, b' ');
    pad(&mut buf, 0);
    let len = 28 + json.len() + buf.len();
    let mut b = Vec::with_capacity(len);
    b.extend(b"glTF");
    b.extend(2u32.to_le_bytes());
    b.extend(u32::try_from(len)?.to_le_bytes());
    for (tag, block) in [(b"JSON", json), (b"BIN\0", buf)] {
        b.extend(u32::try_from(block.len())?.to_le_bytes());
        b.extend(tag);
        b.extend(block)
    }
    Ok(b)
}
fn width(k: usize) -> Result<usize> {
    match k {
        5120 | 5121 => Ok(1),
        5122 | 5123 => Ok(2),
        5125 | 5126 => Ok(4),
        _ => bail!("Tipo de componente desconocido"),
    }
}
fn scalar(b: &[u8], kind: usize) -> u32 {
    match kind {
        5121 => b[0] as u32,
        5123 => u16::from_le_bytes([b[0], b[1]]) as u32,
        5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        _ => unreachable!(),
    }
}
fn value(b: &[u8], kind: usize, norm: bool) -> f64 {
    match kind {
        5126 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
        5120 => {
            if norm {
                (b[0] as i8 as f64 / 127.).max(-1.)
            } else {
                b[0] as i8 as f64
            }
        }
        5122 => {
            let v = i16::from_le_bytes([b[0], b[1]]) as f64;
            if norm { (v / 32767.).max(-1.) } else { v }
        }
        _ => {
            let v = scalar(b, kind) as f64;
            if norm {
                v / if kind == 5121 { 255. } else { 65535. }
            } else {
                v
            }
        }
    }
}
pub(super) fn view<'a>(doc: &V, bin: &'a [u8], i: usize) -> Result<&'a [u8]> {
    let v = &doc["bufferViews"][i];
    ensure!(
        id(&v["buffer"])? == 0 && v["extensions"].is_null(),
        "Vista externa o comprimida sin soporte"
    );
    let src = bin
        .get(offset(&v["byteOffset"])?..)
        .context("Desplazamiento de datos inválido")?;
    src.get(..id(&v["byteLength"])?)
        .context("Vista de datos truncada")
}
#[derive(Clone, PartialEq)]
pub(super) struct Data {
    pub kind: usize,
    pub dim: usize,
    pub norm: bool,
    pub step: usize,
    pub bytes: Vec<u8>,
}
impl Data {
    pub fn access(doc: &V, bin: &[u8], index: usize) -> Result<Self> {
        let a = &doc["accessors"][index];
        let count = id(&a["count"])?;
        let kind = id(&a["componentType"])?;
        let norm = a["normalized"].as_bool().unwrap_or(false);
        let dim = match a["type"].as_str().unwrap_or_default() {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            _ => bail!("Formato de atributo no admitido"),
        };
        let step = width(kind)? * dim;
        ensure!(
            count > 0 && count <= 12_000_000 && count * step <= 512 * 1024 * 1024,
            "Cantidad de datos no admitida"
        );
        let mut bytes = vec![0; step * count];
        if !a["bufferView"].is_null() {
            let v = id(&a["bufferView"])?;
            let src = view(doc, bin, v)?
                .get(offset(&a["byteOffset"])?..)
                .context("Accesor fuera de rango")?;
            let stride = offset(&doc["bufferViews"][v]["byteStride"])?.max(step);
            ensure!(
                stride <= 256 && (count - 1) * stride + step <= src.len(),
                "Atributo truncado o salto inválido"
            );
            if stride == step {
                bytes.copy_from_slice(&src[..step * count])
            } else {
                for (i, d) in bytes.chunks_exact_mut(step).enumerate() {
                    d.copy_from_slice(&src[i * stride..i * stride + step])
                }
            }
        }
        let s = &a["sparse"];
        if !s.is_null() {
            let n = id(&s["count"])?;
            let ids = &s["indices"];
            let vals = &s["values"];
            let k = id(&ids["componentType"])?;
            ensure!(
                n <= count && matches!(k, 5121 | 5123 | 5125),
                "Índice disperso inválido"
            );
            let w = width(k)?;
            let raw = view(doc, bin, id(&ids["bufferView"])?)?
                .get(offset(&ids["byteOffset"])?..)
                .context("Índices dispersos truncados")?;
            let src = view(doc, bin, id(&vals["bufferView"])?)?
                .get(offset(&vals["byteOffset"])?..)
                .context("Valores dispersos truncados")?;
            ensure!(
                raw.len() >= w * n && src.len() >= step * n,
                "Accesor disperso truncado"
            );
            let mut last = None;
            for i in 0..n {
                let j = scalar(&raw[i * w..], k) as usize;
                ensure!(
                    j < count && last.is_none_or(|x| x < j),
                    "Índice disperso fuera de orden"
                );
                last = Some(j);
                bytes[j * step..j * step + step].copy_from_slice(&src[i * step..i * step + step]);
            }
        }
        Ok(Self {
            kind,
            dim,
            norm,
            step,
            bytes,
        })
    }
    pub fn len(&self) -> usize {
        self.bytes.len() / self.step
    }
    pub fn row(&self, r: usize) -> &[u8] {
        &self.bytes[r * self.step..(r + 1) * self.step]
    }
    pub fn floats<const N: usize>(&self) -> Result<Vec<[f32; N]>> {
        ensure!(self.dim == N, "Nº de componentes incorrecto");
        let w = self.step / N;
        let mut result = Vec::with_capacity(self.len());
        for b in self.bytes.chunks_exact(self.step) {
            let item: [f32; N] =
                std::array::from_fn(|i| value(&b[i * w..], self.kind, self.norm) as f32);
            ensure!(
                item.iter().all(|x| x.is_finite()),
                "Valor no finito en el modelo"
            );
            result.push(item);
        }
        Ok(result)
    }
    pub fn ids(&self) -> Result<Vec<u32>> {
        ensure!(
            self.dim == 1 && !self.norm && matches!(self.kind, 5121 | 5123 | 5125),
            "Índices de caras inválidos"
        );
        Ok(self
            .bytes
            .chunks_exact(self.step)
            .map(|p| scalar(p, self.kind))
            .collect())
    }
    pub fn indices(indices: &[u32]) -> Self {
        let small = indices.iter().all(|&i| i < u16::MAX as u32);
        let mut bytes = Vec::with_capacity(indices.len() * if small { 2 } else { 4 });
        for &i in indices {
            if small {
                bytes.extend((i as u16).to_le_bytes())
            } else {
                bytes.extend(i.to_le_bytes())
            }
        }
        Self {
            dim: 1,
            norm: false,
            step: if small { 2 } else { 4 },
            kind: if small { 5123 } else { 5125 },
            bytes,
        }
    }
    pub fn subset(&self, kept: &[u32]) -> Result<Self> {
        let mut bytes = Vec::with_capacity(kept.len() * self.step);
        for &v in kept {
            ensure!((v as usize) < self.len(), "Atributo más corto que POSITION");
            bytes.extend(self.row(v as usize))
        }
        Ok(Self {
            kind: self.kind,
            dim: self.dim,
            norm: self.norm,
            step: self.step,
            bytes,
        })
    }
    fn bounds(&self, a: &mut V) {
        if a["min"].is_null() && a["max"].is_null() {
            return;
        }
        let mut lo = vec![f64::INFINITY; self.dim];
        let mut hi = vec![f64::NEG_INFINITY; self.dim];
        let w = self.step / self.dim;
        for b in self.bytes.chunks_exact(self.step) {
            for i in 0..self.dim {
                let x = value(&b[i * w..], self.kind, false);
                lo[i] = lo[i].min(x);
                hi[i] = hi[i].max(x)
            }
        }
        if self.kind == 5126 {
            a["min"] = json!(lo);
            a["max"] = json!(hi)
        } else {
            a["min"] = json!(lo.into_iter().map(|x| x as i64).collect::<Vec<_>>());
            a["max"] = json!(hi.into_iter().map(|x| x as i64).collect::<Vec<_>>())
        }
    }
}
// Un accesor original puede estar compartido por distintas primitivas. Solo
// compartirlo de nuevo si la selección es idéntica en ambas superficies.
pub(super) struct Pack {
    pub doc: V,
    changes: HashMap<usize, Data>,
    copies: HashMap<usize, Vec<usize>>,
    reserved: BTreeSet<usize>,
}
// Core glTF accessors are referenced by primitives, skin bind matrices and
// animation samplers. Sparse payloads and shared views are copied by finish().
fn visit_accessors(doc: &mut V, mut visit: impl FnMut(&mut V) -> Result<()>) -> Result<()> {
    fn entries<'a>(obj: &'a mut V, key: &str) -> impl Iterator<Item = &'a mut V> {
        obj.get_mut(key)
            .and_then(V::as_array_mut)
            .into_iter()
            .flatten()
    }
    for mesh in entries(doc, "meshes") {
        for p in entries(mesh, "primitives") {
            if let Some(i) = p.get_mut("indices") {
                visit(i)?;
            }
            for i in p["attributes"]
                .as_object_mut()
                .context("Lista de atributos inválida")?
                .values_mut()
            {
                visit(i)?;
            }
            for target in entries(p, "targets") {
                for i in target
                    .as_object_mut()
                    .context("Lista de atributos inválida")?
                    .values_mut()
                {
                    visit(i)?;
                }
            }
        }
    }
    for skin in entries(doc, "skins") {
        if let Some(i) = skin.get_mut("inverseBindMatrices") {
            visit(i)?;
        }
    }
    for anim in entries(doc, "animations") {
        for sampler in entries(anim, "samplers") {
            visit(&mut sampler["input"])?;
            visit(&mut sampler["output"])?;
        }
    }
    Ok(())
}

pub(super) fn opaque_refs(v: &V) -> bool {
    match v {
        V::Array(a) => a.iter().any(opaque_refs),
        V::Object(o) => o.iter().any(|(key, val)| match key.as_str() {
            "extensions" | "extensionsUsed" | "extensionsRequired" => true,
            "extras" => !val.as_object().is_some_and(|o| {
                o.is_empty()
                    || (o.len() == 1
                        && val["targetNames"]
                            .as_array()
                            .is_some_and(|a| a.iter().all(V::is_string)))
            }),
            _ => opaque_refs(val),
        }),
        _ => false,
    }
}

impl Pack {
    // Drop unreachable blocks before allocating the output BIN. Keep indices
    // stable when custom metadata may contain application-specific references.
    pub fn prune_unused(&mut self) -> Result<usize> {
        if opaque_refs(&self.doc) {
            return Ok(0);
        }
        let n = list(&self.doc["accessors"]).len();
        let mut map = vec![usize::MAX; n];
        visit_accessors(&mut self.doc, |v| {
            *map.get_mut(id(v)?).context("Índice de accesor inválido")? = 0;
            Ok(())
        })?;
        let mut next = 0;
        for i in map.iter_mut().filter(|i| **i == 0) {
            *i = next;
            next += 1;
        }
        if n == next {
            return Ok(0);
        }
        visit_accessors(&mut self.doc, |v| {
            *v = json!(map[id(v)?]);
            Ok(())
        })?;
        let mut old = 0;
        self.doc["accessors"]
            .as_array_mut()
            .context("Faltan los accesores")?
            .retain(|_| {
                let keep = map[old] != usize::MAX;
                old += 1;
                keep
            });
        self.changes = self
            .changes
            .drain()
            .filter(|(i, _)| map[*i] != usize::MAX)
            .map(|(i, data)| (map[i], data))
            .collect();
        Ok(n - next)
    }

    pub fn new(doc: &V) -> Result<Self> {
        let mut reserved = BTreeSet::new();
        for a in list(&doc["animations"]) {
            for s in list(&a["samplers"]) {
                reserved.insert(id(&s["input"])?);
                reserved.insert(id(&s["output"])?);
            }
        }
        for skin in list(&doc["skins"]) {
            if !skin["inverseBindMatrices"].is_null() {
                reserved.insert(id(&skin["inverseBindMatrices"])?);
            }
        }
        Ok(Self {
            doc: doc.clone(),
            changes: HashMap::new(),
            copies: HashMap::new(),
            reserved,
        })
    }
    pub fn set(&mut self, old: Option<usize>, data: Data) -> Result<usize> {
        let entries = self.doc["accessors"]
            .as_array_mut()
            .context("Faltan los accesores")?;
        let i = if let Some(source) = old {
            ensure!(source < entries.len(), "Índice de accesor inválido");
            let copies = self.copies.entry(source).or_default();
            if let Some(&same) = copies.iter().find(|i| self.changes.get(i) == Some(&data)) {
                return Ok(same);
            }
            let out = if copies.is_empty() && !self.reserved.contains(&source) {
                source
            } else {
                entries.push(entries[source].clone());
                entries.len() - 1
            };
            copies.push(out);
            out
        } else {
            let kind = match data.dim {
                1 => "SCALAR",
                3 => "VEC3",
                _ => bail!("Nº de componentes incorrecto"),
            };
            entries.push(json!({"type":kind}));
            entries.len() - 1
        };
        self.changes.insert(i, data);
        Ok(i)
    }
    pub fn finish(mut self, orig: &V, bin: &[u8]) -> Result<Vec<u8>> {
        let mut combined = Vec::new();
        let mut views = Vec::new();
        let mut remap = HashMap::<usize, usize>::new();
        let mut preserve = |obj: &mut V| -> Result<()> {
            if obj["bufferView"].is_null() {
                return Ok(());
            }
            let i = id(&obj["bufferView"])?;
            let j = if let Some(&j) = remap.get(&i) {
                j
            } else {
                let data = view(orig, bin, i)?;
                let mut v = orig["bufferViews"][i].clone();
                pad(&mut combined, 0);
                v["byteOffset"] = json!(combined.len());
                combined.extend(data);
                let j = views.len();
                views.push(v);
                remap.insert(i, j);
                j
            };
            obj["bufferView"] = json!(j);
            Ok(())
        };
        if let Some(images) = self.doc.get_mut("images").and_then(V::as_array_mut) {
            for x in images {
                preserve(x)?
            }
        }
        for (i, a) in self.doc["accessors"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            if self.changes.contains_key(&i) {
                continue;
            }
            preserve(a)?;
            if !a["sparse"].is_null() {
                preserve(&mut a["sparse"]["indices"])?;
                preserve(&mut a["sparse"]["values"])?;
            }
        }
        let mut add = |block: &[u8], target: Option<u32>| -> usize {
            pad(&mut combined, 0);
            let number = views.len();
            let mut v = json!({"buffer":0,"byteOffset":combined.len(),"byteLength":block.len()});
            if let Some(t) = target {
                v["target"] = json!(t)
            }
            views.push(v);
            combined.extend(block);
            number
        };
        for (i, a) in self.doc["accessors"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            let Some(data) = self.changes.remove(&i) else {
                continue;
            };
            let sparse = !a["sparse"].is_null();
            let meta = a.as_object_mut().context("Accesor inválido")?;
            for k in ["sparse", "byteOffset", "bufferView"] {
                meta.remove(k);
            }
            a["componentType"] = json!(data.kind);
            a["count"] = json!(data.len());
            data.bounds(a);
            if sparse {
                let mut ix = Vec::new();
                let mut values = Vec::new();
                for (j, p) in data.bytes.chunks_exact(data.step).enumerate() {
                    if p.iter().any(|b| *b != 0) {
                        ix.push(j as u32);
                        values.extend(p)
                    }
                }
                if !ix.is_empty() && (ix.len() * 4 + values.len()) < data.bytes.len() {
                    let ids = Data::indices(&ix);
                    let u = add(&ids.bytes, None);
                    let v = add(&values, None);
                    a["sparse"] = json!({"count":ix.len(),"indices":{"bufferView":u,"componentType":ids.kind},"values":{"bufferView":v}});
                    continue;
                }
            }
            ensure!(
                data.dim == 1 || data.step % 4 == 0,
                "Atributo sin alineación de 4 bytes"
            );
            a["bufferView"] = json!(add(
                &data.bytes,
                Some(if data.dim == 1 { 34963 } else { 34962 })
            ));
        }
        self.doc["bufferViews"] = V::Array(views);
        self.doc["buffers"][0]["byteLength"] = json!(combined.len());
        glb(&self.doc, combined)
    }
}

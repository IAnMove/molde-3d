//! Evalúa pistas glTF sobre la jerarquía original. No se resamplean los
//! canales en el GLB de salida. Las poses solo se usan para medir errores.
use super::format::{Data, id, list};
use anyhow::{Context, Result, bail, ensure};
use glam::{Mat4, Quat, Vec3};
use serde::Serialize;
use serde_json::Value as V;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct Transform {
    t: Vec3,
    r: Quat,
    s: Vec3,
    fixed: Option<Mat4>,
}
fn vector<const N: usize>(v: &V, default: [f32; N]) -> Result<[f32; N]> {
    if v.is_null() {
        return Ok(default);
    }
    let mut res = default;
    ensure!(list(v).len() == N, "Transformación de nodo no válida");
    for (i, x) in list(v).iter().enumerate() {
        res[i] = x.as_f64().context("Transformación incompleta")? as f32
    }
    ensure!(
        res.iter().all(|n| n.is_finite()),
        "Transformación no finita"
    );
    Ok(res)
}
impl Transform {
    fn read(n: &V) -> Result<Self> {
        let fixed = if n["matrix"].is_null() {
            None
        } else {
            Some(Mat4::from_cols_array(&vector(&n["matrix"], [0.; 16])?))
        };
        Ok(Self {
            t: Vec3::from_array(vector(&n["translation"], [0.; 3])?),
            r: Quat::from_array(vector(&n["rotation"], [0., 0., 0., 1.])?).normalize(),
            s: Vec3::from_array(vector(&n["scale"], [1.; 3])?),
            fixed,
        })
    }
    fn matrix(self) -> Mat4 {
        self.fixed
            .unwrap_or_else(|| Mat4::from_scale_rotation_translation(self.s, self.r, self.t))
    }
}
struct Bones {
    ids: Vec<usize>,
    inverse: Vec<Mat4>,
}

enum Values {
    Rotation(Vec<Quat>),
    Translation(Vec<Vec3>),
    Scale(Vec<Vec3>),
}
struct Track {
    node: usize,
    times: Vec<f32>,
    values: Values,
    step: bool,
}
impl Track {
    fn read(doc: &V, bin: &[u8], anim: &V, channel: &V) -> Result<Self> {
        let sampler = &anim["samplers"][id(&channel["sampler"])?];
        let node = id(&channel["target"]["node"])?;
        let times: Vec<f32> = Data::access(doc, bin, id(&sampler["input"])?)?
            .floats::<1>()?
            .into_iter()
            .map(|t| t[0])
            .collect();
        ensure!(
            !times.is_empty() && times.windows(2).all(|p| p[0] < p[1]),
            "Tiempos de pista inválidos"
        );
        let vals = Data::access(doc, bin, id(&sampler["output"])?)?;
        let step = match sampler["interpolation"].as_str().unwrap_or("LINEAR") {
            "STEP" => true,
            "LINEAR" => false,
            other => bail!("Interpolación no evaluada: {other}"),
        };
        let values = match channel["target"]["path"].as_str().unwrap_or_default() {
            "rotation" => Values::Rotation(
                vals.floats::<4>()?
                    .into_iter()
                    .map(|v| Quat::from_array(v).normalize())
                    .collect(),
            ),
            "translation" => Values::Translation(
                vals.floats::<3>()?
                    .into_iter()
                    .map(Vec3::from_array)
                    .collect(),
            ),
            "scale" => Values::Scale(
                vals.floats::<3>()?
                    .into_iter()
                    .map(Vec3::from_array)
                    .collect(),
            ),
            other => bail!("Canal de animación no evaluado: {other}"),
        };
        ensure!(times.len() == vals.len(), "Tamaño de pista no válido");
        Ok(Self {
            node,
            times,
            values,
            step,
        })
    }
    fn sample(&self, t: f32, dst: &mut Transform) {
        let after = self.times.partition_point(|&x| x <= t);
        let i = after.saturating_sub(1);
        let j = after.min(self.times.len() - 1);
        let f = if i == j || self.step {
            0.
        } else {
            ((t - self.times[i]) / (self.times[j] - self.times[i])).clamp(0., 1.)
        };
        match &self.values {
            Values::Rotation(v) => dst.r = v[i].slerp(v[j], f).normalize(),
            Values::Translation(v) => dst.t = v[i].lerp(v[j], f),
            Values::Scale(v) => dst.s = v[i].lerp(v[j], f),
        }
    }
}

#[derive(Serialize, Clone, Debug)]
pub(super) struct Clip {
    pub name: String,
    pub duration: f32,
    pub channels: usize,
}
pub(super) struct Frame {
    pub clip: Option<usize>,
    pub seconds: f32,
    pub palette: Vec<Vec<Mat4>>,
}
pub(super) struct Motion {
    pub frames: Vec<Frame>,
    pub clips: Vec<Clip>,
    pub mesh_skins: BTreeMap<usize, Vec<usize>>,
    pub bones: usize,
    pub skins: usize,
}
impl Motion {
    pub fn read(doc: &V, bin: &[u8], count: usize, extra: &[(usize, f32)]) -> Result<Self> {
        Self::build(doc, bin, Some(count), 1, extra)
    }
    pub fn all_keys(doc: &V, bin: &[u8], subdivisions: u8) -> Result<Self> {
        ensure!(
            matches!(subdivisions, 1 | 2 | 4 | 8 | 16),
            "Usa 1, 2, 4, 8 o 16 subdivisiones por intervalo de claves"
        );
        Self::build(doc, bin, None, subdivisions, &[])
    }
    fn build(
        doc: &V,
        bin: &[u8],
        count: Option<usize>,
        subdivisions: u8,
        extra: &[(usize, f32)],
    ) -> Result<Self> {
        let nodes = list(&doc["nodes"]);
        let base = nodes
            .iter()
            .map(Transform::read)
            .collect::<Result<Vec<_>>>()?;
        let mut mesh_skins: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut parents = vec![None; nodes.len()];
        for (i, n) in nodes.iter().enumerate() {
            for c in list(&n["children"]) {
                let j = id(c)?;
                ensure!(
                    j < nodes.len() && parents[j].is_none(),
                    "Jerarquía inválida"
                );
                parents[j] = Some(i);
            }
            if !n["skin"].is_null() {
                let s = id(&n["skin"])?;
                ensure!(s < list(&doc["skins"]).len(), "Esqueleto inexistente");
                let ids = mesh_skins.entry(id(&n["mesh"])?).or_default();
                if !ids.contains(&s) {
                    ids.push(s)
                }
            }
        }
        let mut order = parents
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.is_none().then_some(i))
            .collect::<Vec<_>>();
        let mut cursor = 0;
        while cursor < order.len() {
            let i = order[cursor];
            cursor += 1;
            for c in list(&nodes[i]["children"]) {
                order.push(id(c)?)
            }
        }
        ensure!(order.len() == nodes.len(), "Ciclo en la escena");
        let mut bindings = Vec::new();
        let mut bones = 0;
        for s in list(&doc["skins"]) {
            let ids = list(&s["joints"])
                .iter()
                .map(id)
                .collect::<Result<Vec<_>>>()?;
            ensure!(
                !ids.is_empty() && ids.iter().all(|&x| x < nodes.len()),
                "Índice de articulación inválido"
            );
            let inverse = if s["inverseBindMatrices"].is_null() {
                vec![Mat4::IDENTITY; ids.len()]
            } else {
                Data::access(doc, bin, id(&s["inverseBindMatrices"])?)?
                    .floats::<16>()?
                    .iter()
                    .map(Mat4::from_cols_array)
                    .collect::<Vec<_>>()
            };
            ensure!(inverse.len() >= ids.len(), "Faltan matrices de reposo");
            bones += ids.len();
            bindings.push(Bones { ids, inverse });
        }
        let evaluate = |pose: &[Transform], clip: Option<usize>, seconds: f32| -> Result<Frame> {
            let mut world = vec![Mat4::IDENTITY; nodes.len()];
            for &i in &order {
                let local = pose[i].matrix();
                world[i] = if let Some(p) = parents[i] {
                    world[p] * local
                } else {
                    local
                };
                ensure!(world[i].is_finite(), "Matriz de pose no finita");
            }
            let palette = bindings
                .iter()
                .map(|skin| {
                    skin.ids
                        .iter()
                        .zip(&skin.inverse)
                        .map(|(&j, bind)| world[j] * *bind)
                        .collect()
                })
                .collect();
            Ok(Frame {
                clip,
                seconds,
                palette,
            })
        };
        let mut frames = Vec::new();
        if !bindings.is_empty() {
            frames.push(evaluate(&base, None, 0.)?)
        }
        let mut clips = Vec::new();
        for (ci, anim) in list(&doc["animations"]).iter().enumerate() {
            let mut tracks = Vec::new();
            let mut duration = 0f32;
            for channel in list(&anim["channels"]) {
                let track = Track::read(doc, bin, anim, channel)?;
                ensure!(
                    track.node < nodes.len() && base[track.node].fixed.is_none(),
                    "La pista no referencia un nodo TRS"
                );
                duration = duration.max(*track.times.last().unwrap());
                tracks.push(track);
            }
            clips.push(Clip {
                name: anim["name"].as_str().unwrap_or_default().into(),
                duration,
                channels: tracks.len(),
            });
            if !bindings.is_empty() {
                let times = if let Some(n) = count {
                    let mut sample = (0..n)
                        .map(|i| duration * i as f32 / (n - 1) as f32)
                        .collect::<Vec<_>>();
                    sample.extend(
                        extra
                            .iter()
                            .filter(|(clip, _)| *clip == ci)
                            .map(|&(_, seconds)| seconds),
                    );
                    sample.sort_by(f32::total_cmp);
                    sample.dedup();
                    sample
                } else {
                    let mut keys = tracks
                        .iter()
                        .flat_map(|t| t.times.iter().copied())
                        .collect::<Vec<_>>();
                    keys.push(0.);
                    keys.sort_by(f32::total_cmp);
                    keys.dedup();
                    if subdivisions > 1 {
                        // La misma cuadrícula contiene todas las muestras de la anterior.
                        // Dos claves muy próximas pueden redondear al mismo f32.
                        let extra = keys
                            .windows(2)
                            .flat_map(|ab| {
                                (1..subdivisions).map(move |k| {
                                    let t = f32::from(k) / f32::from(subdivisions);
                                    ab[0] + (ab[1] - ab[0]) * t
                                })
                            })
                            .collect::<Vec<_>>();
                        keys.extend(extra);
                        keys.sort_by(f32::total_cmp);
                        keys.dedup();
                    }
                    keys
                };
                for seconds in times {
                    let mut pose = base.clone();
                    for t in &tracks {
                        t.sample(seconds, &mut pose[t.node]);
                    }
                    frames.push(evaluate(&pose, Some(ci), seconds)?)
                }
            }
        }
        Ok(Self {
            frames,
            clips,
            mesh_skins,
            bones,
            skins: bindings.len(),
        })
    }
}

pub(super) struct Influences {
    pub joint: Vec<[usize; 4]>,
    pub weight: Vec<[f32; 4]>,
    pub count: usize,
}
impl Influences {
    pub fn from_data(j: &Data, w: &Data) -> Result<Self> {
        ensure!(
            j.len() == w.len() && matches!(j.kind, 5121 | 5123) && !j.norm,
            "Conjunto de influencias inválido"
        );
        let weight = w.floats::<4>()?;
        let joint: Vec<_> = j
            .floats::<4>()?
            .into_iter()
            .map(|x| x.map(|v| v as usize))
            .collect();
        let count = joint.iter().flatten().copied().max().unwrap_or(0) + 1;
        ensure!(
            weight
                .iter()
                .all(|w| w.iter().all(|&x| x >= 0.0) && (w.iter().sum::<f32>() - 1.).abs() < 0.01),
            "Pesos sin normalizar en el original"
        );
        Ok(Self {
            joint,
            weight,
            count,
        })
    }
    pub fn pose(&self, positions: &[[f32; 3]], matrices: &[Mat4]) -> Result<Vec<glam::DVec3>> {
        ensure!(
            matrices.len() >= self.count,
            "Una influencia apunta fuera del esqueleto"
        );
        let mut out = Vec::with_capacity(positions.len());
        for (i, x) in positions.iter().enumerate() {
            let p = Vec3::from_array(*x);
            let mut y = Vec3::ZERO;
            for (&j, &w) in self.joint[i].iter().zip(&self.weight[i]) {
                if w > 0.0 {
                    y += matrices[j].transform_point3(p) * w
                }
            }
            ensure!(y.is_finite(), "Deformación no finita");
            out.push(y.as_dvec3());
        }
        Ok(out)
    }
}

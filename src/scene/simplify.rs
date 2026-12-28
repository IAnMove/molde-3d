use super::Config;
use super::format::{Data, Pack, id, list};
use super::pose::{Influences, Motion};
use super::quality::{self, Posed, Reference, Stats, Topology};
use anyhow::{Context, Result, ensure};
use meshopt::{SimplifyOptions as Opt, SimplifyVertex as Flag};
use serde::Serialize;
use serde_json::{Value as V, json};
use std::collections::{BTreeMap, HashMap};

type Attr = BTreeMap<String, (usize, Data)>;
pub(super) struct Part {
    pub attrs: Attr,
    pub targets: Vec<Attr>,
    pub indices: Vec<u32>,
    pub positions: Vec<[f32; 3]>,
    pub skin: Option<Influences>,
    pub index_id: Option<usize>,
}
#[derive(Serialize, Debug)]
pub(super) struct Attempt {
    pub requested: usize,
    pub triangles: usize,
    pub locks: usize,
    pub rejected: Option<&'static str>,
    pub topology: Topology,
    pub metrics: Stats,
}
#[derive(Serialize, Debug)]
pub(super) struct Record {
    pub mesh: usize,
    pub primitive: usize,
    pub triangles_in: usize,
    pub triangles_out: usize,
    pub vertices_in: usize,
    pub vertices_out: usize,
    pub morph_vertices: usize,
    pub pinned_vertices: usize,
    pub footprint_supports: usize,
    pub flat_normals: bool,
    pub generated_normals: bool,
    pub targets: usize,
    pub skinned: bool,
    pub outcome: &'static str,
    pub before: Topology,
    pub after: Topology,
    pub contacts_before: usize,
    pub contacts_after: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repair: Option<super::stitch::Repair>,
    pub attempts: Vec<Attempt>,
}
pub(super) struct Plan {
    pub kept: Vec<u32>,
    pub indices: Vec<u32>,
    pub record: Record,
}
fn attributes(doc: &V, bin: &[u8], block: &V) -> Result<Attr> {
    let mut group = Attr::new();
    for (name, no) in block.as_object().context("Lista de atributos inválida")? {
        let i = id(no)?;
        group.insert(name.to_owned(), (i, Data::access(doc, bin, i)?));
    }
    Ok(group)
}
impl Part {
    pub fn read(doc: &V, bin: &[u8], mi: usize, pi: usize) -> Result<Self> {
        let prim = &doc["meshes"][mi]["primitives"][pi];
        ensure!(
            prim["mode"].as_u64().unwrap_or(4) == 4,
            "Solo se admiten primitivas de triángulos"
        );
        let attrs = attributes(doc, bin, &prim["attributes"])?;
        let targets = list(&prim["targets"])
            .iter()
            .map(|t| attributes(doc, bin, t))
            .collect::<Result<Vec<_>>>()?;
        let pos = &attrs.get("POSITION").context("Primitiva sin posiciones")?.1;
        ensure!(
            pos.kind == 5126,
            "Se requieren posiciones de 32 bits sin cuantizar"
        );
        let positions = pos.floats::<3>()?;
        let n = positions.len();
        for group in std::iter::once(&attrs).chain(targets.iter()) {
            for (_, data) in group.values() {
                ensure!(data.len() == n, "Los atributos tienen distintos tamaños");
            }
        }
        let index_id = if prim["indices"].is_null() {
            None
        } else {
            Some(id(&prim["indices"])?)
        };
        let indices = if let Some(i) = index_id {
            Data::access(doc, bin, i)?.ids()?
        } else {
            (0..n as u32).collect()
        };
        ensure!(
            indices.len() >= 3
                && indices.len() % 3 == 0
                && indices.iter().all(|&x| (x as usize) < n),
            "Índices inválidos en la superficie"
        );
        ensure!(
            !attrs
                .keys()
                .any(|k| k.starts_with("JOINTS_") && k != "JOINTS_0"
                    || k.starts_with("WEIGHTS_") && k != "WEIGHTS_0"),
            "Más de cuatro influencias por vértice sin evaluar"
        );
        let skin = match (attrs.get("JOINTS_0"), attrs.get("WEIGHTS_0")) {
            (Some((_, j)), Some((_, w))) => Some(Influences::from_data(j, w)?),
            (None, None) => None,
            _ => anyhow::bail!("Hay pesos sin articulaciones o articulaciones sin pesos"),
        };
        Ok(Self {
            attrs,
            targets,
            positions,
            indices,
            skin,
            index_id,
        })
    }
    fn same(&self, i: usize, j: usize) -> bool {
        std::iter::once(&self.attrs)
            .chain(&self.targets)
            .all(|attrs| attrs.values().all(|(_, d)| d.row(i) == d.row(j)))
    }
    // Los exportadores sin índices pueden duplicar cada esquina. Solo se
    // sueldan duplicados si coinciden también UV, forma, normal, pesos y huesos.
    fn weld(&self, preserve_ids: bool) -> (Vec<u32>, Vec<u32>) {
        let n = self.positions.len();
        if preserve_ids {
            // Una copia idéntica puede tener su propia referencia externa.
            let mut seen = vec![false; n];
            let used = self
                .indices
                .iter()
                .copied()
                .filter(|&i| !std::mem::replace(&mut seen[i as usize], true))
                .collect();
            return (self.indices.clone(), used);
        }
        let mut first = HashMap::<[u32; 3], u32>::new();
        let mut next = vec![u32::MAX; n];
        let mut remap = vec![u32::MAX; n];
        let mut used = Vec::new();
        let mut indices = Vec::with_capacity(self.indices.len());
        for &idx in &self.indices {
            let i = idx as usize;
            if remap[i] == u32::MAX {
                let slot = first
                    .entry(quality::key(self.positions[i]))
                    .or_insert(u32::MAX);
                let mut head = *slot;
                while head != u32::MAX && !self.same(i, head as usize) {
                    head = next[head as usize]
                }
                if head == u32::MAX {
                    next[i] = *slot;
                    *slot = idx;
                    head = idx;
                    used.push(idx)
                }
                remap[i] = head;
            }
            indices.push(remap[i]);
        }
        (indices, used)
    }
    pub(super) fn features(&self, flags: &mut [Flag]) -> Result<(Vec<f32>, Vec<f32>)> {
        let normal = self
            .attrs
            .get("NORMAL")
            .map(|(_, a)| a.floats::<3>())
            .transpose()?;
        let uv = self
            .attrs
            .get("TEXCOORD_0")
            .map(|(_, a)| a.floats::<2>())
            .transpose()?;
        let mut weights = Vec::new();
        if normal.is_some() {
            weights.extend([0.025; 3])
        }
        if uv.is_some() {
            weights.extend([0.15; 2])
        }
        // El límite de 32 afecta al descriptor de prioridad de meshoptimizer.
        // Para rigs grandes se priorizan las articulaciones más influyentes.
        // La deformación y la exportación siempre usan todos los pesos.
        let mut channels = Vec::new();
        if let Some(skin) = &self.skin {
            let budget = 32 - weights.len();
            channels = vec![None; skin.count];
            if skin.count > budget {
                let mut influence = vec![0f64; skin.count];
                for (joints, ws) in skin.joint.iter().zip(&skin.weight) {
                    for (&joint, &w) in joints.iter().zip(ws) {
                        influence[joint] += f64::from(w);
                    }
                }
                let mut rank = (0..skin.count).collect::<Vec<_>>();
                rank.sort_unstable_by(|&a, &b| {
                    influence[b]
                        .total_cmp(&influence[a])
                        .then_with(|| a.cmp(&b))
                });
                for (slot, &bone) in rank.iter().take(budget).enumerate() {
                    channels[bone] = Some(slot);
                }
            } else {
                for (i, key) in channels.iter_mut().enumerate() {
                    *key = Some(i);
                }
            }
            weights.resize(weights.len() + skin.count.min(budget), 0.07);
        }
        let bone_slots = channels.iter().flatten().count();
        let mut features = Vec::with_capacity(weights.len() * self.positions.len());
        for (i, flag) in flags.iter_mut().enumerate() {
            if let Some(v) = &normal {
                features.extend(v[i]);
            }
            if let Some(v) = &uv {
                features.extend(v[i]);
            }
            if let Some(skin) = &self.skin {
                let first = features.len();
                features.resize(first + bone_slots, 0.);
                for (&bone, &w) in skin.joint[i].iter().zip(&skin.weight[i]) {
                    if let Some(slot) = channels[bone] {
                        features[first + slot] += w;
                    }
                }
                if skin.weight[i].iter().filter(|&&w| w > 0.1).count() > 1 {
                    *flag |= Flag::Priority
                }
            }
        }
        Ok((features, weights))
    }
    fn locks(&self, indices: &[u32], used: &[u32]) -> Result<(Vec<Flag>, usize)> {
        let mut active = vec![false; self.positions.len()];
        for target in &self.targets {
            if let Some((_, a)) = target.get("POSITION") {
                for (i, x) in a.floats::<3>()?.iter().enumerate() {
                    if x.iter().any(|v| *v != 0.) {
                        active[i] = true
                    }
                }
            }
        }
        let mut flags = vec![Flag::None; active.len()];
        for f in indices.chunks_exact(3) {
            if f.iter().any(|&v| active[v as usize]) {
                for &v in f {
                    flags[v as usize] |= Flag::Lock
                }
            }
        }
        // El ajuste de escala y las colisiones de muchos juegos parten del AABB.
        for axis in 0..3 {
            let mut min = used[0];
            let mut max = min;
            for &i in used {
                if self.positions[i as usize][axis] < self.positions[min as usize][axis] {
                    min = i
                }
                if self.positions[i as usize][axis] > self.positions[max as usize][axis] {
                    max = i
                }
            }
            flags[min as usize] |= Flag::Lock;
            flags[max as usize] |= Flag::Lock;
        }
        Ok((flags, active.into_iter().filter(|b| *b).count()))
    }
    pub fn select(
        &self,
        mi: usize,
        pi: usize,
        borders: bool,
        motion: &Motion,
        cfg: &Config,
        pins: &[u32],
    ) -> Result<Plan> {
        let (original, used) = self.weld(!pins.is_empty());
        let mesh = quality::surface(&self.positions, &original);
        let before = Topology::from(&mesh);
        let contacts_before = quality::contacts(&mesh);
        let count = original.len() / 3;
        let (mut flags, morph_vertices) = self.locks(&original, &used)?;
        let mut footprint_supports = 0;
        if cfg.preserve_footprint {
            for id in super::footprint::supports(&mesh) {
                flags[id as usize] |= Flag::Lock;
                footprint_supports += 1;
            }
        }
        if !pins.is_empty() {
            let mut fixed = vec![false; flags.len()];
            for &i in pins {
                let slot = fixed
                    .get_mut(i as usize)
                    .context("Anclaje fuera de la tabla de vértices")?;
                ensure!(!*slot, "Anclaje duplicado");
                *slot = true;
            }
            ensure!(
                used.iter().filter(|&&id| fixed[id as usize]).count() == pins.len(),
                "Un vértice anclado carece de caras en el original"
            );
            // Se inmoviliza también el primer anillo para que cada anclaje
            // permanezca en una cara visible después de importar la malla.
            for tri in original.chunks_exact(3) {
                if tri.iter().any(|&v| fixed[v as usize]) {
                    for &v in tri {
                        flags[v as usize] |= Flag::Lock;
                    }
                }
            }
        }
        let mut record = Record {
            mesh: mi,
            primitive: pi,
            triangles_in: count,
            triangles_out: count,
            vertices_in: self.positions.len(),
            vertices_out: self.positions.len(),
            morph_vertices,
            pinned_vertices: pins.len(),
            footprint_supports,
            flat_normals: false,
            generated_normals: false,
            targets: self.targets.len(),
            skinned: self.skin.is_some(),
            outcome: "original",
            before,
            after: before,
            contacts_before,
            contacts_after: contacts_before,
            repair: None,
            attempts: vec![],
        };
        let unchanged = |record| Plan {
            kept: (0..self.positions.len() as u32).collect(),
            indices: self.indices.clone(),
            record,
        };
        if count <= cfg.min_faces || before.components == 0 || cfg.ratio >= 1. {
            record.outcome = "pequeña";
            return Ok(unchanged(record));
        }
        let mut poses = Vec::new();
        if let Some(s) = &self.skin {
            let skins = motion
                .mesh_skins
                .get(&mi)
                .context("Falta la vinculación al esqueleto")?;
            for &skin in skins {
                for frame in &motion.frames {
                    poses.push(Posed {
                        frame,
                        p: s.pose(&self.positions, &frame.palette[skin])?,
                    });
                }
            }
        } else {
            ensure!(
                !motion.mesh_skins.contains_key(&mi),
                "Faltan influencias de una malla vinculada"
            );
        }
        let tree = crate::spatial::Bvh::new(&mesh);
        let reference = Reference {
            source: mesh,
            tree,
            topology: before,
            poses,
            used,
        };
        let (fields, weights) = self.features(&mut flags)?;
        let link = cfg.strategy != super::Strategy::Meshopt;
        if !link
            && before.boundary
                + before.nonmanifold
                + before.inconsistent
                + before.degenerate
                + before.duplicate
                > 0
        {
            for v in quality::guard_vertices(&reference.source, &reference.source, false) {
                flags[v as usize] |= Flag::Lock;
            }
        }
        let uv = self
            .attrs
            .get("TEXCOORD_0")
            .map(|(_, a)| a.floats::<2>())
            .transpose()?;
        let graph = super::contract::Input {
            reference: &reference,
            fields: &fields,
            weights: &weights,
            uv: uv.as_deref(),
            focus: cfg.focus.filter(|f| f.mesh == mi && f.primitive == pi),
            borders,
        };
        let mut opts = Opt::RegularizeLight;
        if borders {
            opts |= Opt::LockBorder
        }
        let mut previous = 0;
        let mut seen: Vec<(usize, usize)> = Vec::new();
        let mut stream = super::contract::Stream::default();
        let fine = matches!(
            cfg.strategy,
            super::Strategy::Adaptive | super::Strategy::Guarded
        );
        let mut ratios = if fine {
            vec![
                cfg.ratio, 0.06, 0.09, 0.12, 0.16, 0.20, 0.24, 0.29, 0.34, 0.38, 0.42, 0.46, 0.50,
                0.55, 0.60, 0.66, 0.73, 0.78, 0.84, 0.89, 0.93, 0.97,
            ]
        } else {
            vec![cfg.ratio, 0.16, 0.24, 0.34, 0.46, 0.60, 0.73, 0.84, 0.93]
        };
        ratios.retain(|&r| r >= cfg.ratio);
        if cfg.auto {
            let floor = cfg.ratio.min(0.001);
            ratios.push(floor);
            ratios.extend([0.01, 0.025, 0.045].into_iter().filter(|&r| r < cfg.ratio));
            ratios.sort_unstable_by(f64::total_cmp);
        }
        for ratio in ratios {
            let target = ((ratio * count as f64).ceil() as usize).max(cfg.min_faces);
            if target <= previous || target >= count {
                continue;
            }
            previous = target;
            if link && stream.has_more_than(target) {
                continue;
            }
            for repair in 0..=4 {
                let locks = flags.iter().filter(|x| x.contains(Flag::Lock)).count();
                let mut ids = if link {
                    graph.contract(&flags, target, cfg, &mut stream)
                } else if weights.is_empty() {
                    meshopt::simplify_with_locks_decoder(
                        &original,
                        &self.positions,
                        &flags,
                        target * 3,
                        1.,
                        opts,
                        None,
                    )
                } else {
                    meshopt::simplify_with_attributes_and_locks_decoder(
                        &original,
                        &self.positions,
                        &fields,
                        &weights,
                        weights.len() * 4,
                        &flags,
                        target * 3,
                        1.,
                        opts,
                        None,
                    )
                };
                if ids.len() >= original.len() || ids.is_empty() {
                    if record.attempts.is_empty() {
                        record.outcome = "protegida"
                    }
                    break;
                }
                if seen.contains(&(locks, ids.len())) {
                    break;
                }
                seen.push((locks, ids.len()));
                let mut q = reference.check(&ids, cfg);
                let accepted = q.reason.is_none();
                record.attempts.push(Attempt {
                    requested: target,
                    triangles: ids.len() / 3,
                    locks,
                    rejected: q.reason,
                    topology: q.topology,
                    metrics: q.stats,
                });
                if accepted {
                    if cfg.auto {
                        // Only compare levels from the same collapse sequence.
                        // Keep a verified upper bound even if errors are non-monotone.
                        let mut best = record.attempts.pop().unwrap();
                        let mut low = record
                            .attempts
                            .last()
                            .filter(|a| a.locks == locks)
                            .map_or(best.triangles, |a| a.triangles);
                        for _ in 0..4 {
                            let span = best.triangles.saturating_sub(low);
                            if span <= 4.max(best.triangles / 100) {
                                break;
                            }
                            let requested = low + span / 2;
                            let probe = stream.level(requested);
                            let triangles = probe.len() / 3;
                            if triangles <= low || triangles >= best.triangles {
                                break;
                            }
                            let test = reference.check(&probe, cfg);
                            let mut attempt = Attempt {
                                requested,
                                triangles,
                                locks,
                                rejected: test.reason,
                                topology: test.topology,
                                metrics: test.stats,
                            };
                            if test.reason.is_none() {
                                ids = probe;
                                q.topology = test.topology;
                                std::mem::swap(&mut best, &mut attempt);
                            } else {
                                low = triangles;
                            }
                            record.attempts.push(attempt);
                        }
                        // Consumers read the last attempt as the exported level.
                        record.attempts.push(best);
                    }
                    let contacts_after =
                        quality::contacts(&quality::surface(&self.positions, &ids));
                    ensure!(
                        !fine || contacts_after <= contacts_before,
                        "Aparecieron nuevos contactos en la malla de control"
                    );
                    record.contacts_after = contacts_after;
                    if !pins.is_empty() {
                        let mut visible = vec![false; self.positions.len()];
                        for &id in &ids {
                            visible[id as usize] = true;
                        }
                        ensure!(
                            pins.iter().all(|&id| visible[id as usize]),
                            "Se perdió un anclaje al simplificar"
                        );
                        record.triangles_out = ids.len() / 3;
                        record.outcome = "reducida";
                        record.after = q.topology;
                        return Ok(Plan {
                            kept: (0..self.positions.len() as u32).collect(),
                            indices: ids,
                            record,
                        });
                    }
                    let mut lookup = vec![u32::MAX; self.positions.len()];
                    let mut kept = Vec::new();
                    let mut indices = Vec::with_capacity(ids.len());
                    for &id in &ids {
                        let slot = &mut lookup[id as usize];
                        if *slot == u32::MAX {
                            *slot = kept.len() as u32;
                            kept.push(id)
                        }
                        indices.push(*slot)
                    }
                    record.triangles_out = indices.len() / 3;
                    record.vertices_out = kept.len();
                    record.outcome = "reducida";
                    record.after = q.topology;
                    return Ok(Plan {
                        kept,
                        indices,
                        record,
                    });
                }
                if q.bad.is_empty() || repair == 4 || (cfg.auto && ratio < cfg.ratio) {
                    break;
                }
                let mut new_locks = 0;
                let mut kept = vec![false; self.positions.len()];
                for &v in &ids {
                    kept[v as usize] = true;
                }
                for i in q.bad {
                    if link && kept[i as usize] {
                        continue;
                    }
                    let v = &mut flags[i as usize];
                    if !v.contains(Flag::Lock) {
                        *v |= Flag::Lock;
                        new_locks += 1
                    }
                    if new_locks > reference.used.len() / 10 {
                        break;
                    }
                }
                if new_locks == 0 {
                    break;
                }
            }
        }
        Ok(unchanged(record))
    }
    pub fn write(&self, output: &mut Pack, plan: &Plan) -> Result<()> {
        let rec = &plan.record;
        let mut p = output.doc["meshes"][rec.mesh]["primitives"][rec.primitive].clone();
        for (name, (a, data)) in &self.attrs {
            let block = if rec.flat_normals && name == "NORMAL" {
                super::flat::normals(self, plan, data)?
            } else {
                data.subset(&plan.kept)?
            };
            let value = output.set(Some(*a), block)?;
            p["attributes"][name] = json!(value);
        }
        for (idx, group) in self.targets.iter().enumerate() {
            for (name, (a, data)) in group {
                let value = output.set(Some(*a), data.subset(&plan.kept)?)?;
                p["targets"][idx][name] = json!(value)
            }
        }
        p["indices"] = json!(output.set(self.index_id, Data::indices(&plan.indices))?);
        output.doc["meshes"][rec.mesh]["primitives"][rec.primitive] = p;
        Ok(())
    }
    pub fn verify(&self, reopened: &Self, plan: &Plan) -> Result<()> {
        ensure!(
            self.targets.len() == reopened.targets.len() && reopened.indices == plan.indices,
            "Cambió la conectividad exportada o el número de gestos"
        );
        for (source, target) in std::iter::once((&self.attrs, &reopened.attrs))
            .chain(self.targets.iter().zip(&reopened.targets))
        {
            ensure!(source.len() == target.len(), "Atributo omitido");
            for (name, (_, data)) in source {
                let other = &target.get(name).context("Atributo omitido")?.1;
                if plan.record.flat_normals && name == "NORMAL" {
                    super::flat::verify(reopened)?;
                    continue;
                }
                ensure!(
                    data.subset(&plan.kept)? == *other,
                    "Ha cambiado el atributo {name} al reimportarlo"
                );
            }
        }
        Ok(())
    }
}

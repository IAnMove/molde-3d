use super::*;
use serde_json::json;

pub(super) fn blob(mut doc: V, mut bin: Vec<u8>) -> Vec<u8> {
    doc["buffers"] = json!([{"byteLength":bin.len()}]);
    let mut text = serde_json::to_vec(&doc).unwrap();
    text.resize(text.len().next_multiple_of(4), b' ');
    bin.resize(bin.len().next_multiple_of(4), 0);
    let mut out = b"glTF".to_vec();
    for n in [
        2,
        (28 + text.len() + bin.len()) as u32,
        text.len() as u32,
        0x4e4f534a,
    ] {
        out.extend(n.to_le_bytes());
    }
    out.extend(text);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

/// Una tela cuadriculada de dos articulaciones con pesos normalizados U8,
/// un gesto disperso y dos pistas. No depende de activos de terceros.
pub(super) fn fixture() -> Vec<u8> {
    const N: usize = 13;
    let mut views = vec![];
    let mut accessors = vec![];
    let mut bin = vec![];
    let mut view = |bytes: Vec<u8>| {
        bin.resize(bin.len().next_multiple_of(4), 0);
        let id = views.len();
        views.push(json!({"buffer":0,"byteOffset":bin.len(),"byteLength":bytes.len()}));
        bin.extend(bytes);
        id
    };
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut weights = Vec::new();
    let mut indices = Vec::new();
    for y in 0..N {
        for x in 0..N {
            let u = x as f32 / (N - 1) as f32;
            let v = y as f32 / (N - 1) as f32;
            positions.extend([u, v, 0.0].into_iter().flat_map(f32::to_le_bytes));
            normals.extend([0., 0., 1.].into_iter().flat_map(f32::to_le_bytes));
            let w = (255. * u).round() as u8;
            weights.extend([255 - w, w, 0, 0]);
            if x + 1 < N && y + 1 < N {
                let a = (y * N + x) as u16;
                let b = a + N as u16;
                indices.extend(
                    [a, a + 1, b, b, a + 1, b + 1]
                        .into_iter()
                        .flat_map(u16::to_le_bytes),
                );
            }
        }
    }
    let floats = |v: &[f32]| {
        v.iter()
            .copied()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>()
    };
    accessors.push(json!({"componentType":5126,"type":"VEC3","count":N*N,"bufferView":view(positions),"min":[0,0,0],"max":[1,1,0]}));
    accessors
        .push(json!({"componentType":5126,"type":"VEC3","count":N*N,"bufferView":view(normals)}));
    accessors.push(json!({"componentType":5121,"type":"VEC4","count":N*N,"bufferView":view([0,1,0,0].repeat(N*N))}));
    accessors.push(json!({"componentType":5121,"normalized":true,"type":"VEC4","count":N*N,"bufferView":view(weights)}));
    accessors.push(json!({"componentType":5123,"type":"SCALAR","count":indices.len()/2,"bufferView":view(indices)}));
    let identity = glam::Mat4::IDENTITY.to_cols_array();
    accessors.push(json!({"componentType":5126,"type":"MAT4","count":2,"bufferView":view(floats(&identity.repeat(2)))}));
    accessors.push(json!({"componentType":5126,"type":"SCALAR","count":3,"bufferView":view(floats(&[0.,0.5,1.])),"min":[0],"max":[1]}));
    accessors.push(json!({"componentType":5126,"type":"VEC3","count":3,"bufferView":view(floats(&[0.,0.,0.,0.,0.,0.175,0.,0.,0.]))}));
    let si = view(vec![(N * N / 2) as u8]);
    let sv = view(floats(&[0., 0., 0.075]));
    accessors.push(json!({"componentType":5126,"type":"VEC3","count":N*N,"min":[0,0,0],"max":[0,0,0.075],
        "sparse":{"count":1,"indices":{"componentType":5121,"bufferView":si},"values":{"bufferView":sv}}}));
    let q = glam::Quat::from_rotation_y(0.13).to_array();
    let r = glam::Quat::IDENTITY.to_array();
    accessors.push(json!({"componentType":5126,"type":"VEC4","count":3,"bufferView":view(floats(&[r,q,r].concat()))}));
    let doc = json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,1]}],
        "nodes":[{"mesh":0,"name":"Tela","skin":0},{"name":"Raíz","children":[2]},{"name":"Mano"}],
        "skins":[{"skeleton":1,"joints":[1,2],"inverseBindMatrices":5}],
        "animations":[{"name":"Prueba",
            "samplers":[{"input":6,"output":7,"interpolation":"STEP"},{"input":6,"output":9,"interpolation":"LINEAR"}],
            "channels":[{"sampler":0,"target":{"node":2,"path":"translation"}},{"sampler":1,"target":{"node":2,"path":"rotation"}}]}],
        "meshes":[{"weights":[0.0],"extras":{"targetNames":["Gesto"]},
          "primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"JOINTS_0":2,"WEIGHTS_0":3},"targets":[{"POSITION":8}],"indices":4}]}],
        "accessors":accessors,"bufferViews":views});
    blob(doc, bin)
}

pub(super) fn config(strategy: Strategy) -> Config {
    Config {
        strategy,
        ratio: 0.28,
        auto: false,
        texture_limit: None,
        error: 0.45,
        motion_error: 1.,
        max_silhouette: 1.,
        max_normal: 15.,
        resolution: 128,
        frames: 9,
        refine_motion: false,
        motion_subdivisions: 2,
        reproject: false,
        seam_gap: 0.,
        seam_rounds: 1,
        rebuild_flat: false,
        smooth_missing: false,
        focus: None,
        preserve_footprint: false,
        uv_seam: None,
        min_faces: 12,
    }
}
#[test]
fn addressable_vertices_keep_slots_and_incident_faces() {
    let input = fixture();
    let pins = Pins {
        mesh: 0,
        primitive: 0,
        indices: vec![14, 15, 99, 150, 166],
    };
    let (a, bin) = split(&input).unwrap();
    let original = Part::read(&a, bin, 0, 0).unwrap();
    let (output, report) =
        optimize_pinned(&input, config(Strategy::Adaptive), Some(&pins)).unwrap();
    assert!(report.triangles_out < report.triangles_in);
    assert_eq!(report.vertices_in, report.vertices_out);
    assert_eq!(report.parts[0].pinned_vertices, pins.indices.len());
    let (b, buf) = split(&output).unwrap();
    let reduced = Part::read(&b, buf, 0, 0).unwrap();
    assert_eq!(original.positions, reduced.positions);
    for v in pins.indices {
        let incident = |idx: &[u32]| {
            let mut rows: Vec<[u32; 3]> = idx
                .chunks_exact(3)
                .filter(|f| f.contains(&v))
                .map(|f| [f[0], f[1], f[2]])
                .collect();
            rows.sort_unstable();
            rows
        };
        assert!(!incident(&original.indices).is_empty());
        assert_eq!(incident(&original.indices), incident(&reduced.indices));
    }
}

#[test]
fn require_existing_unambiguous_pins() {
    let input = fixture();
    for (mesh, primitive, indices) in [
        (0, 0, vec![]),
        (0, 0, vec![42, 42]),
        (1, 0, vec![3]),
        (0, 1, vec![34]),
        (0, 0, vec![u32::MAX]),
    ] {
        let pins = Pins {
            mesh,
            primitive,
            indices,
        };
        assert!(optimize_pinned(&input, config(Strategy::Adaptive), Some(&pins)).is_err());
    }
}

#[test]
fn rig_sparse_morph_and_curves_roundtrip() {
    let input = fixture();
    for method in [
        Strategy::Adaptive,
        Strategy::Guarded,
        Strategy::Tracked,
        Strategy::Link,
        Strategy::Meshopt,
    ] {
        let cfg = config(method);
        let (output, report) = optimize(&input, cfg).unwrap();
        assert!(report.verified);
        assert!(report.triangles_out < report.triangles_in, "{method:?}");
        assert_eq!((report.skins, report.bones, report.targets), (1, 2, 1));
        assert_eq!((report.pose_count, report.animation_channels), (10, 2));
        let (json, bin) = split(&output).unwrap();
        let data = Part::read(&json, bin, 0, 0).unwrap();
        let delta = data.targets[0]["POSITION"].1.floats::<3>().unwrap();
        let active = delta.iter().position(|v| v[2] > 0.).unwrap();
        assert_eq!(delta[active], [0., 0., 0.075]);
        assert_eq!(data.positions[active], [0.5, 0.5, 0.]);
        assert_eq!(data.attrs["WEIGHTS_0"].1.row(active), &[127, 128, 0, 0]);
        assert_eq!(optimize(&input, cfg).unwrap().0, output);
        assert!(gltf::Gltf::from_slice(&output).is_ok());
    }
}

#[test]
fn step_and_rotation_apply_before_sampling() {
    let input = fixture();
    let (doc, bin) = split(&input).unwrap();
    let motion = Motion::read(&doc, bin, 5, &[]).unwrap();
    let bone = |index: usize| motion.frames[index].palette[0][1];
    let origin = glam::Vec3::ZERO;
    assert!(bone(2).transform_point3(origin).length() < 1e-6);
    assert!((bone(3).transform_point3(origin).z - 0.175).abs() < 1e-6);
    assert!((bone(4).transform_point3(origin).z - 0.175).abs() < 1e-6);
    assert!((bone(2).transform_vector3(glam::Vec3::X).z + 0.065f32.sin()).abs() < 1e-5);
    assert!(bone(5).transform_point3(origin).length() < 1e-6);
}

#[test]
fn no_reduction_stays_byte_exact_and_unsupported_inputs_fail() {
    let input = fixture();
    let mut cfg = config(Strategy::Tracked);
    cfg.ratio = 1.;
    assert_eq!(optimize(&input, cfg).unwrap().0, input);
    let (mut doc, bin) = split(&input).unwrap();
    doc["animations"][0]["samplers"][0]["interpolation"] = json!("CUBICSPLINE");
    assert!(optimize(&blob(doc, bin.to_vec()), cfg).is_err());
    let (mut doc, bin) = split(&input).unwrap();
    doc["accessors"][8]["sparse"]["count"] = json!(2_000);
    assert!(optimize(&blob(doc, bin.to_vec()), cfg).is_err());
    assert!(optimize(&input[..input.len() - 16], cfg).is_err());
    cfg.ratio = 0.;
    assert!(optimize(&input, cfg).is_err());
}

#[test]
fn shared_accessors_and_material_regions_stay_independent() {
    let input = fixture();
    let (mut doc, bin) = split(&input).unwrap();
    let mut extra = doc["meshes"][0]["primitives"][0].clone();
    let mut subset = doc["accessors"][4].clone();
    subset["count"] = json!(6);
    extra["indices"] = json!(doc["accessors"].as_array().unwrap().len());
    doc["accessors"].as_array_mut().unwrap().push(subset);
    doc["meshes"][0]["primitives"]
        .as_array_mut()
        .unwrap()
        .push(extra);
    let bytes = blob(doc, bin.to_vec());
    let (out, report) = optimize(&bytes, config(Strategy::Tracked)).unwrap();
    assert!(report.triangles_out < report.triangles_in);
    let (doc, bin) = split(&out).unwrap();
    let a = Part::read(&doc, bin, 0, 0).unwrap();
    let b = Part::read(&doc, bin, 0, 1).unwrap();
    assert!(a.positions.len() < b.positions.len());
    assert_eq!(b.positions.len(), 169);
    assert_eq!(b.indices.len(), 6);
    assert!(gltf::Gltf::from_slice(&out).is_ok());
}

#[test]
fn audit_deforms_both_files_at_all_key_times() {
    let input = fixture();
    let (result, _) = optimize(&input, config(Strategy::Adaptive)).unwrap();
    let a = audit::sampled(&input, &result, 1., 2, &mut |_, _, _| {}).unwrap();
    assert_eq!((a.frames, a.clips, a.exceeded), (6, 1, 0));
    assert!(a.points > 1000);
    let b = audit::sampled(&input, &input, 0.001, 1, &mut |_, _, _| {}).unwrap();
    assert_eq!(b.exact_points, b.points);
    assert!(a.exact_points > 0 && a.exact_points < a.points);
    let mut phases = Vec::new();
    let mut test = config(Strategy::Adaptive);
    test.refine_motion = true;
    let (_, report) = optimize_observed(&input, test, None, &mut |name, i, n| {
        phases.push((name, i, n))
    })
    .unwrap();
    assert!(
        phases
            .iter()
            .any(|&(phase, i, n)| phase == "poses" && i == n && i > 0)
    );
    assert_eq!(phases.last().unwrap().0, "done");
    assert_eq!(report.motion_checks.last().unwrap().exceeded, 0);
    assert_eq!((b.frames, b.exceeded), (4, 0));
    assert!(b.max_pct < 1e-6);
}

#[test]
fn dense_motion_audit_includes_every_coarser_pose() {
    let input = fixture();
    let (doc, bin) = split(&input).unwrap();
    let mut previous = Vec::new();
    for n in [1u8, 2, 4, 8, 16] {
        let motion = Motion::all_keys(&doc, bin, n).unwrap();
        let stamps = motion
            .frames
            .iter()
            .map(|p| (p.clip, p.seconds))
            .collect::<Vec<_>>();
        assert_eq!(stamps.len(), 2 + 2 * usize::from(n));
        assert!(previous.iter().all(|t| stamps.contains(t)));
        previous = stamps;
        let check = audit::sampled(&input, &input, 0.01, n, &mut |_, _, _| {}).unwrap();
        assert_eq!((check.frames, check.exceeded), (previous.len(), 0));
        assert_eq!((check.midpoints, check.subdivisions), (n > 1, n));
        assert_eq!(check.exact_points, check.points);
    }
    for n in [0, 3, 5, 32, 255] {
        assert!(Motion::all_keys(&doc, bin, n).is_err());
    }
}

#[test]
fn refinement_uses_the_requested_time_grid() {
    let input = fixture();
    let mut cfg = config(Strategy::Adaptive);
    cfg.refine_motion = true;
    cfg.motion_subdivisions = 8;
    let (out, report) = optimize(&input, cfg).unwrap();
    let check = report.motion_checks.last().unwrap();
    assert_eq!(
        (check.subdivisions, check.frames, check.exceeded),
        (8, 18, 0)
    );
    let independent = audit::sampled(&input, &out, 1., 8, &mut |_, _, _| {}).unwrap();
    assert_eq!(independent.max_pct, check.max_pct);
    cfg.motion_subdivisions = 7;
    assert!(optimize(&input, cfg).is_err());
}

#[test]
fn refine_samples_without_changing_the_animation() {
    let input = fixture();
    let (doc, bin) = split(&input).unwrap();
    let sample = Motion::read(&doc, bin, 3, &[(0, 0.125), (0, 0.125), (0, 0.)]).unwrap();
    assert_eq!(sample.frames.len(), 5);
    assert_eq!(sample.frames[2].seconds, 0.125);
    let mut cfg = config(Strategy::Adaptive);
    cfg.refine_motion = true;
    let (out, report) = optimize(&input, cfg).unwrap();
    let check = report.motion_checks.last().unwrap();
    assert!(check.midpoints);
    assert_eq!((check.exceeded, check.frames), (0, 6));
    assert_eq!(
        check.max_pct,
        audit::sampled(&input, &out, 1., 2, &mut |_, _, _| {})
            .unwrap()
            .max_pct
    );
}

#[test]
fn rigs_with_more_than_32_joint_ids_keep_their_full_weights() {
    let input = fixture();
    let (doc, bin) = split(&input).unwrap();
    let mut part = Part::read(&doc, bin, 0, 0).unwrap();
    let data = part.skin.as_mut().unwrap();
    for js in &mut data.joint {
        for j in js {
            if *j == 1 {
                *j = 67;
            }
        }
    }
    data.count = 68;
    let mut bones = vec![glam::Mat4::IDENTITY; 68];
    bones[67] = glam::Mat4::from_translation(glam::Vec3::Z);
    let sample = data.pose(&part.positions, &bones).unwrap();
    let (x, _) = part
        .positions
        .iter()
        .enumerate()
        .find(|(_, p)| **p == [0.5, 0.5, 0.])
        .unwrap();
    assert!((sample[x].z - 128. / 255.).abs() < 1e-6);
    let mut flags = vec![meshopt::SimplifyVertex::Priority; part.positions.len()];
    let (fields, weights) = part.features(&mut flags).unwrap();
    assert_eq!(weights.len(), 32);
    assert_eq!(fields.len(), 32 * part.positions.len());
}

#[test]
fn repair_never_moves_a_skinned_or_morphed_surface() {
    let input = fixture();
    let mut cfg = config(Strategy::Adaptive);
    let expected = optimize(&input, cfg).unwrap().0;
    cfg.seam_gap = cfg.error * 0.5;
    let (data, summary) = optimize(&input, cfg).unwrap();
    assert_eq!(expected, data);
    assert!(summary.parts[0].repair.is_none());
}

#[test]
fn cannot_overwrite_source_or_report() {
    let path = std::env::temp_dir().join(format!(
        "molde-guard-{}-{}.glb",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let output = path.with_extension("other.glb");
    let bytes = fixture();
    save(&path, &bytes).unwrap();
    let cfg = config(Strategy::Tracked);
    assert!(run(&path, &path, None, None, cfg).is_err());
    assert!(run(&path, &output, Some(&path), None, cfg).is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert!(!output.exists());
    fs::remove_file(path).unwrap();
}

#[test]
fn automatic_levels_keep_the_selected_metrics_and_limits() {
    let source = fixture();
    let mut cfg = config(Strategy::Adaptive);
    cfg.ratio = 0.9;
    let (_, manual) = optimize(&source, cfg).unwrap();
    cfg.auto = true;
    let (output, automatic) = optimize(&source, cfg).unwrap();
    assert!(automatic.triangles_out < manual.triangles_out);
    let last = automatic.parts[0].attempts.last().unwrap();
    assert!(last.rejected.is_none());
    assert_eq!(automatic.triangles_out, last.triangles);
    assert!(last.metrics.normal_deg <= cfg.max_normal);
    assert!(last.metrics.silhouette_pct <= cfg.max_silhouette);
    assert!(last.metrics.max_pct <= cfg.error);
    assert!(last.metrics.pose_pct <= cfg.motion_error);
    assert_eq!(output, optimize(&source, cfg).unwrap().0);
    cfg.strategy = Strategy::Meshopt;
    assert!(optimize(&source, cfg).is_err());
}

#[test]
fn unreachable_data_can_precede_skin_animation_and_sparse_morph() {
    let source = fixture();
    let (mut doc, buf) = split(&source).unwrap();
    // Move the existing POSITION accessor to the end and leave a hole at 0.
    let a = doc["accessors"][0].clone();
    doc["accessors"].as_array_mut().unwrap().push(a);
    doc["meshes"][0]["primitives"][0]["attributes"]["POSITION"] = json!(10);
    let input = blob(doc.clone(), buf.to_vec());
    let mut cfg = config(Strategy::Adaptive);
    cfg.refine_motion = true;
    let (out, report) = optimize(&input, cfg).unwrap();
    assert_eq!(report.pruned_accessors, 1);
    let (mut after, raw) = split(&out).unwrap();
    assert_eq!(after["skins"][0]["inverseBindMatrices"], 4);
    assert_eq!(after["animations"][0]["samplers"][1]["input"], 5);
    assert_eq!(
        after["meshes"][0]["primitives"][0]["targets"][0]["POSITION"],
        7
    );
    assert_eq!(report.motion_checks.last().unwrap().exceeded, 0);
    after["animations"][0]["samplers"][0]["output"] = json!(5);
    assert!(check_scene(&doc, buf, &after, raw).is_err());
    doc["extras"] = json!({"retained_by_editor":0});
    assert_eq!(Pack::new(&doc).unwrap().prune_unused().unwrap(), 0);
    doc["extras"] = json!({});
    doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
    assert_eq!(Pack::new(&doc).unwrap().prune_unused().unwrap(), 0);
}

#[test]
fn mobile_resizes_only_rgb_images_after_verifying_animation() {
    use image::{ImageFormat, Rgb, RgbImage, RgbaImage};
    let (mut doc, bin) = split(&fixture()).map(|(d, b)| (d, b.to_vec())).unwrap();
    let mut buf = bin;
    let mut png = std::io::Cursor::new(Vec::new());
    let rgb = RgbImage::from_fn(1024, 64, |x, y| Rgb([x as u8, y as u8, (x ^ y) as u8]));
    rgb.write_to(&mut png, ImageFormat::Png).unwrap();
    let mut alpha = std::io::Cursor::new(Vec::new());
    RgbaImage::new(1024, 64)
        .write_to(&mut alpha, ImageFormat::Png)
        .unwrap();
    for data in [png.into_inner(), alpha.into_inner()] {
        buf.resize(buf.len().next_multiple_of(4), 0);
        doc["bufferViews"].as_array_mut().unwrap().push(json!({
            "buffer":0, "byteOffset":buf.len(), "byteLength":data.len()
        }));
        buf.extend(data);
    }
    let n = list(&doc["bufferViews"]).len();
    doc["images"] = json!([{"bufferView":n-2,"mimeType":"image/png"},{"bufferView":n-1,"mimeType":"image/png"}]);
    doc["textures"] = json!([{"source":0},{"source":1}]);
    doc["materials"] = json!([{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}},"emissiveTexture":{"index":1}}]);
    let input = blob(doc, buf);
    let mut cfg = config(Strategy::Adaptive);
    cfg.refine_motion = true;
    let (base, old) = optimize(&input, cfg).unwrap();
    assert!(old.resized_images.is_empty());
    cfg.texture_limit = Some(512);
    let (output, new) = optimize(&input, cfg).unwrap();
    assert_eq!(new.resized_images.len(), 1);
    assert_eq!(new.resized_images[0].after, [512, 32]);
    assert!(output.len() < base.len());
    assert_eq!(new.bytes_out, output.len());
    assert_eq!(new.triangles_out, old.triangles_out);
    let (a, b) = split(&base).unwrap();
    let (x, y) = split(&output).unwrap();
    assert_eq!(a["animations"], x["animations"]);
    assert_eq!(a["skins"], x["skins"]);
    for i in 1..list(&a["bufferViews"]).len() {
        assert_eq!(view(&a, b, i).unwrap(), view(&x, y, i).unwrap());
    }
    assert!(gltf::Gltf::from_slice(&output).is_ok());
    cfg.texture_limit = Some(0);
    assert!(optimize(&input, cfg).is_err());
}

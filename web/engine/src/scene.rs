//! El motor de escenas conserva la jerarquía y los clips en memoria.
use molde::scene::{self, Config, Strategy};
use serde::Deserialize;
use wasm_bindgen::prelude::*;

// El mismo módulo puede usarse desde Node para las pruebas sin una ventana.
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch,js_name=postMessage)]
    fn stage(message: &str) -> Result<(), JsValue>;
}

#[derive(Deserialize)]
struct SceneSettings {
    ratio: f64,
    #[serde(default)]
    auto: bool,
    texture_limit: Option<u32>,
    error: f64,
    motion_error: f64,
    max_silhouette: f64,
    max_normal: f64,
    seam_gap: f64,
    #[serde(default)]
    preserve_footprint: bool,
    #[serde(default)]
    smooth_missing: bool,
    #[serde(default)]
    focus: Option<scene::Focus>,
    #[serde(default)]
    uv_seam: Option<f64>,
    refine_motion: bool,
    motion_subdivisions: Option<u8>,
    reproject: bool,
    frames: usize,
    resolution: usize,
}

#[wasm_bindgen]
pub struct SceneResult {
    glb: Vec<u8>,
    report: String,
}

#[wasm_bindgen]
impl SceneResult {
    pub fn report(&self) -> String {
        self.report.clone()
    }
    pub fn into_bytes(self) -> Vec<u8> {
        self.glb
    }
}

#[wasm_bindgen]
pub fn reduce_scene(bytes: &[u8], settings: &str) -> Result<SceneResult, String> {
    let s: SceneSettings = serde_json::from_str(settings).map_err(super::message)?;
    let config = Config {
        strategy: Strategy::Adaptive,
        ratio: s.ratio,
        auto: s.auto,
        texture_limit: s.texture_limit,
        error: s.error,
        motion_error: s.motion_error,
        max_silhouette: s.max_silhouette,
        max_normal: s.max_normal,
        resolution: s.resolution,
        frames: s.frames,
        min_faces: 48,
        refine_motion: s.refine_motion,
        motion_subdivisions: s.motion_subdivisions.unwrap_or(2),
        reproject: s.reproject,
        seam_gap: s.seam_gap,
        uv_seam: s.uv_seam,
        rebuild_flat: true,
        smooth_missing: s.smooth_missing,
        focus: s.focus,
        preserve_footprint: s.preserve_footprint,
        seam_rounds: if s.seam_gap > 0. { 5 } else { 1 },
    };
    let (glb, data) = scene::optimize_observed(bytes, config, None, &mut |phase, done, total| {
        let _ = stage(&format!("{phase} {done} {total}"));
    })
    .map_err(super::message)?;
    let report = serde_json::to_string(&data).map_err(super::message)?;
    Ok(SceneResult { glb, report })
}

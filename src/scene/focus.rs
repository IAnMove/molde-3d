//! Soft, spatially bounded importance in the source primitive's rest coordinates.
use super::{Strategy, format::list};
use anyhow::{Result, ensure};
use glam::DVec3;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::str::FromStr;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Focus {
    pub mesh: usize,
    pub primitive: usize,
    pub vertex: u32,
    pub radius_pct: f64,
}

impl FromStr for Focus {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        let v = s.split(':').collect::<Vec<_>>();
        ensure!(v.len() == 4, "Expected MESH:PRIMITIVE:VERTEX:RADIUS_PCT");
        Ok(Self {
            mesh: v[0].parse()?,
            primitive: v[1].parse()?,
            vertex: v[2].parse()?,
            radius_pct: v[3].parse()?,
        })
    }
}

impl Focus {
    pub(super) fn validate(&self, doc: &Value, strategy: Strategy) -> Result<()> {
        ensure!(
            strategy == Strategy::Adaptive,
            "--focus requires --strategy adaptive"
        );
        ensure!(
            (0.1..=100.).contains(&self.radius_pct),
            "Focus radius must be between 0.1 and 100 percent"
        );
        ensure!(
            self.mesh < list(&doc["meshes"]).len()
                && self.primitive < list(&doc["meshes"][self.mesh]["primitives"]).len(),
            "Invalid focus surface"
        );
        Ok(())
    }

    // Positions already have unit bounding-box diagonal. A seam has multiple
    // attribute rows but only one position, so both sides get the same weight.
    pub(super) fn weights(&self, positions: &[DVec3]) -> Vec<f32> {
        let center = positions[self.vertex as usize];
        let r2 = (self.radius_pct * 0.01).powi(2);
        positions
            .iter()
            .map(|p| {
                let t = (1. - p.distance_squared(center) / r2).max(0.);
                (63. * t * t) as f32
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{
        optimize,
        tests::{config, fixture},
    };

    #[test]
    fn radial_priority_is_smooth_and_matches_seam_copies() {
        let f: Focus = "0:0:1:10".parse().unwrap();
        let w = f.weights(&[
            DVec3::ZERO,
            DVec3::ZERO,
            DVec3::X * 0.05,
            DVec3::X * 0.1,
            DVec3::X * 0.2,
        ]);
        assert_eq!(w[0], w[1]);
        assert!(w[0] > w[2] && w[2] > 0.);
        assert_eq!(&w[3..], &[0., 0.]);
    }

    #[test]
    fn invalid_focus_never_indexes_another_object() {
        let src = fixture();
        let mut cfg = config(Strategy::Adaptive);
        for arg in [
            "1:0:0:8",
            "0:1:0:8",
            "0:0:4294967295:8",
            "0:0:0:0",
            "0:0:0:NaN",
            "0:0:0:101",
        ] {
            cfg.focus = Some(arg.parse().unwrap());
            assert!(optimize(&src, cfg).is_err());
        }
        assert!("1:2:3".parse::<Focus>().is_err());
        cfg.focus = Some("0:0:14:8".parse().unwrap());
        cfg.strategy = Strategy::Meshopt;
        assert!(optimize(&src, cfg).is_err());
    }

    #[test]
    fn deterministic_focus_respects_animated_assets_and_quality_gates() {
        let src = fixture();
        let mut cfg = config(Strategy::Adaptive);
        cfg.focus = Some("0:0:99:15".parse().unwrap());
        let (bytes, report) = optimize(&src, cfg).unwrap();
        assert!(report.verified && report.triangles_out < report.triangles_in);
        assert_eq!(report.clips.len(), 1);
        assert_eq!(report.skins, 1);
        assert_eq!(report.targets, 1);
        assert_eq!(bytes, optimize(&src, cfg).unwrap().0);
        cfg.auto = true;
        let (_, auto) = optimize(&src, cfg).unwrap();
        assert!(auto.verified);
        assert!(auto.parts[0].attempts.last().unwrap().rejected.is_none());
    }
}

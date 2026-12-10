//! Where the radar sees the chest and abdomen for each posture.
//!
//! Body geometry is a reference adult [D]; postures follow the contract's
//! yaw convention (facing direction when upright or seated, pelvis-to-head
//! when lying).

use vigil_contract::Posture;
use vigil_sim::vec3::V3;

#[derive(Clone, Copy, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct TorsoPoints {
    pub chest: V3,
    pub abdomen: V3,
    /// Unit vector the chest wall moves along when breathing.
    pub normal: V3,
}

fn approach(a: V3, b: V3, max_step: f64) -> V3 {
    let d = b - a;
    let n = d.norm();
    if n <= max_step || n == 0.0 {
        b
    } else {
        a + d * (max_step / n)
    }
}

impl TorsoPoints {
    /// Move towards `target` with the chest and abdomen limited to `speed` m/s,
    /// so posture changes are continuous motions (as the radar would see them).
    pub fn follow(&mut self, target: &TorsoPoints, speed: f64, dt: f64) {
        let step = speed * dt;
        self.chest = approach(self.chest, target.chest, step);
        self.abdomen = approach(self.abdomen, target.abdomen, step);
        let n = self.normal + (target.normal - self.normal) * (4.0 * dt).min(1.0);
        self.normal = if n.norm() > 1e-6 {
            n.normalized()
        } else {
            target.normal
        };
    }
}

pub fn torso(pos: [f32; 2], yaw: f32, posture: Posture, support_m: f32) -> TorsoPoints {
    let (c, s) = (yaw.cos() as f64, yaw.sin() as f64);
    let p = V3::new(pos[0] as f64, pos[1] as f64, 0.0);
    let u = V3::new(c, s, 0.0);
    let up = V3::new(0.0, 0.0, 1.0);
    let h = support_m as f64;
    match posture {
        Posture::Lying | Posture::OnFloor => TorsoPoints {
            chest: p + u * 0.35 + up * (h + 0.18),
            abdomen: p + u * 0.12 + up * (h + 0.16),
            normal: up,
        },
        Posture::Sitting => TorsoPoints {
            chest: p + u * 0.10 + up * (h + 0.42),
            abdomen: p + u * 0.12 + up * (h + 0.22),
            normal: u,
        },
        Posture::Standing | Posture::Walking => TorsoPoints {
            chest: p + u * 0.10 + up * 1.25,
            abdomen: p + u * 0.12 + up * 1.02,
            normal: u,
        },
    }
}

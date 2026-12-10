//! The robot's wheel encoders (simulation): what the motor controllers
//! report for the wheel travel the body really made, with slip.
//!
//! Error model [D], after the error classes of J. Borenstein and L. Feng,
//! "Measurement and correction of systematic odometry errors in mobile
//! robots", IEEE Trans. Robotics and Automation 12(6), 1996:
//! - systematic: unequal effective wheel radii (left +0.3 %, right −0.2 %)
//!   and an effective track 1 % wider than the nominal 0.40 m (tyre contact
//!   patch), constant over the run;
//! - random: each wheel's travel per step gets zero-mean Gaussian slip with
//!   σ = 0.01 m·√(d / 1 m) (1 cm after 1 m), plus skid while turning,
//!   σ = 2 % of the wheel's turning share.
//! Design assumptions until measured on the prototype.

use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use rand_distr::{Distribution, Normal};

/// Nominal track, metres (hardware/robot/vigil_robot.urdf wheels at y = ±0.20 m).
pub const TRACK_M: f64 = 0.40;
pub const LEFT_SCALE: f64 = 1.003;
pub const RIGHT_SCALE: f64 = 0.998;
pub const TRACK_ACTUAL_M: f64 = TRACK_M * 1.01;
pub const SLIP_M_PER_SQRT_M: f64 = 0.01;
pub const TURN_SKID: f64 = 0.02;

pub struct WheelEncoders {
    rng: ChaCha8Rng,
    unit: Normal<f64>,
}

impl WheelEncoders {
    /// Where its noise stream stands, for the simulator's checkpoint.
    pub fn state(&self) -> crate::rng_state::RngState {
        let WheelEncoders { rng, unit: _ } = self;
        crate::rng_state::RngState::of(rng)
    }

    pub fn set_state(&mut self, s: crate::rng_state::RngState) {
        self.rng = s.rng();
    }

    pub fn new(seed: u64) -> Self {
        WheelEncoders {
            rng: ChaCha8Rng::seed_from_u64(seed),
            unit: Normal::new(0.0, 1.0).expect("unit normal"),
        }
    }

    /// Reported (left, right) wheel travel, metres, for a body that moved at
    /// `v` m/s and `omega` rad/s over `dt` s.
    pub fn read(&mut self, v: f64, omega: f64, dt: f64) -> (f64, f64) {
        let dl = (v - 0.5 * omega * TRACK_ACTUAL_M) * dt;
        let dr = (v + 0.5 * omega * TRACK_ACTUAL_M) * dt;
        let turn_share = (0.5 * omega * TRACK_ACTUAL_M * dt).abs();
        let mut noisy = |d: f64, scale: f64| -> f64 {
            if d == 0.0 && turn_share == 0.0 {
                return 0.0;
            }
            let sigma = (SLIP_M_PER_SQRT_M.powi(2) * d.abs() + (TURN_SKID * turn_share).powi(2)).sqrt();
            // An encoder counts turns and assumes the nominal radius: a wheel
            // `scale` × larger reports travel / scale.
            d / scale + sigma * self.unit.sample(&mut self.rng)
        };
        let l = noisy(dl, LEFT_SCALE);
        let r = noisy(dr, RIGHT_SCALE);
        (l, r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_metre_reads_close_to_a_metre_with_the_bias() {
        let mut e = WheelEncoders::new(3);
        let (mut l, mut r) = (0.0, 0.0);
        for _ in 0..1000 {
            let (a, b) = e.read(1.0, 0.0, 0.001);
            l += a;
            r += b;
        }
        assert!((l - 1.0 / LEFT_SCALE).abs() < 0.04, "{l}");
        assert!((r - 1.0 / RIGHT_SCALE).abs() < 0.04, "{r}");
        let (a, b) = e.read(0.0, 0.0, 0.1);
        assert_eq!((a, b), (0.0, 0.0));
    }
}

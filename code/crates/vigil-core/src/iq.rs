use serde::{Deserialize, Serialize};

/// One complex (in-phase, quadrature) radar sample.
///
/// Kept as a plain struct so the wire format does not depend on any maths
/// crate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Iq {
    pub re: f32,
    pub im: f32,
}

impl Iq {
    pub const ZERO: Iq = Iq { re: 0.0, im: 0.0 };

    pub fn new(re: f32, im: f32) -> Self {
        Iq { re, im }
    }

    pub fn norm_sqr(self) -> f32 {
        self.re * self.re + self.im * self.im
    }

    pub fn arg(self) -> f32 {
        self.im.atan2(self.re)
    }

    pub fn conj(self) -> Iq {
        Iq {
            re: self.re,
            im: -self.im,
        }
    }

    pub fn scale(self, k: f32) -> Iq {
        Iq {
            re: self.re * k,
            im: self.im * k,
        }
    }
}

/// Complex multiplication.
impl core::ops::Mul for Iq {
    type Output = Iq;
    fn mul(self, o: Iq) -> Iq {
        Iq {
            re: self.re * o.re - self.im * o.im,
            im: self.re * o.im + self.im * o.re,
        }
    }
}

impl core::ops::Add for Iq {
    type Output = Iq;
    fn add(self, o: Iq) -> Iq {
        Iq {
            re: self.re + o.re,
            im: self.im + o.im,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiplication_adds_phases() {
        let a = Iq::new(0.0, 2.0); // 2 at +90 deg
        let b = Iq::new(1.0, 1.0); // sqrt2 at +45 deg
        let p = a * b.conj(); // phase 90 - 45 = 45 deg, magnitude 2*sqrt2
        assert!((p.arg() - core::f32::consts::FRAC_PI_4).abs() < 1e-6);
        assert!((p.norm_sqr() - 8.0).abs() < 1e-5);
    }
}

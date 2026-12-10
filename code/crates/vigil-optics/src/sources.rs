//! Light sources: the camera's 850 nm LED array and optional moonlight.
//!
//! LED: ams OSRAM SFH 4715AS (reference/datasheets/ams-osram/SFH-4715AS.txt)
//! - radiant intensity 900 mW/sr typ. at I_F = 1 A, t_p = 10 ms [DS]
//! - half angle ±40° typ. [DS]; centroid 850 nm, peak 860 nm [DS]
//! - total radiant flux 1530 mW typ. at 1 A, 10 ms [DS] (used as a check)
//! - IEC 62471 exempt risk group [DS]
//!
//! The angular pattern is modelled as I(φ) = I0·cos^m φ with m set so that
//! I(40°) = I0/2. The datasheet's measured polar diagram is not digitised
//! here; the cos^m fit is [D]. The LEDs are strobed only while the sensor
//! integrates, so the 10 ms pulse is the datasheet's characterisation pulse.

use crate::geometry::V3;

/// Radiant intensity of one SFH 4715AS on axis, W/sr, at I_F = 1 A, t_p = 10 ms [DS].
pub const SFH4715AS_I0_W_SR: f64 = 0.900;
/// Half angle (intensity falls to 50%), degrees [DS].
pub const SFH4715AS_HALF_ANGLE_DEG: f64 = 40.0;
/// Total radiant flux at I_F = 1 A, t_p = 10 ms, W [DS]; only used to check the fit.
pub const SFH4715AS_FLUX_W: f64 = 1.530;
/// Centroid wavelength, m [DS] (the peak is 860 nm; the centroid sets photon energy).
pub const SFH4715AS_CENTROID_M: f64 = 850e-9;
/// Number of LEDs around the lens [D] (task brief).
pub const LED_COUNT: u32 = 4;

/// Exponent m of I0·cos^m φ such that the intensity halves at `half_angle_deg`:
/// cos^m(φ½) = ½  ⇒  m = ln ½ / ln cos φ½.
pub fn cos_exponent_for_half_angle(half_angle_deg: f64) -> f64 {
    0.5f64.ln() / half_angle_deg.to_radians().cos().ln()
}

/// Total flux of a cos^m emitter into the forward hemisphere, W:
/// Φ = ∫ I0 cos^m φ dΩ = 2π I0 / (m + 1).
pub fn cos_m_flux(i0_w_sr: f64, m: f64) -> f64 {
    2.0 * std::f64::consts::PI * i0_w_sr / (m + 1.0)
}

/// Co-located LED array treated as one point source on the camera [D]: the
/// 4 LEDs sit within a few centimetres of the lens, which is below one pixel
/// of parallax at room distances, so a single shadow ray per sample is used.
#[derive(Clone, Copy, Debug)]
pub struct LedArray {
    pub position: V3,
    /// Unit emission axis; aligned with the camera's optical axis [D].
    pub axis: V3,
    /// Summed on-axis intensity of all LEDs, W/sr.
    pub i0_w_sr: f64,
    /// Exponent of the cos^m pattern.
    pub m: f64,
}

impl LedArray {
    /// The ceiling node's 4× SFH 4715AS at `position`, pointing along `axis`.
    pub fn ceiling_node(position: V3, axis: V3) -> Self {
        LedArray {
            position,
            axis: axis.normalized(),
            i0_w_sr: LED_COUNT as f64 * SFH4715AS_I0_W_SR,
            m: cos_exponent_for_half_angle(SFH4715AS_HALF_ANGLE_DEG),
        }
    }

    /// Radiant intensity towards unit direction `dir` (from the LED), W/sr.
    /// Zero behind the emitting plane.
    pub fn intensity(&self, dir: V3) -> f64 {
        let c = dir.dot(self.axis);
        if c <= 0.0 {
            0.0
        } else {
            self.i0_w_sr * c.powf(self.m)
        }
    }

    /// Irradiance on a surface at `p` with unit normal `n`, W/m², without
    /// occlusion: E = I(φ)·cos α / d² (inverse-square law, Lambert's cosine).
    pub fn irradiance(&self, p: V3, n: V3) -> f64 {
        let to_led = self.position - p;
        let d2 = to_led.dot(to_led);
        let d = d2.sqrt();
        let cos_alpha = n.dot(to_led) / d;
        if cos_alpha <= 0.0 {
            return 0.0;
        }
        self.intensity(-to_led * (1.0 / d)) * cos_alpha / d2
    }
}

/// Moonlight entering through the window, as a distant directional source [M].
#[derive(Clone, Copy, Debug)]
pub struct Moon {
    /// Unit direction the light travels (from the moon into the room).
    pub travel: V3,
    /// Irradiance on a surface normal to the beam, inside the glazing, W/m².
    pub irradiance_w_m2: f64,
}

/// Moon elevation above the horizon, degrees [M] (scenario choice).
pub const MOON_ELEVATION_DEG: f64 = 35.0;
/// Moon azimuth the light comes from, degrees CCW from east: 270° = due south,
/// in front of the bedroom's south-facing window [M] (scenario choice).
pub const MOON_AZIMUTH_DEG: f64 = 270.0;
/// Full-moon irradiance in the NoIR sensor's band, treated as 850 nm light,
/// W/m² [M]. Estimate: ≈0.2 lx full moon ÷ ≈93 lm/W (sun-like spectrum)
/// ≈ 2.2 mW/m² broadband; × ≈0.6 of it in the 400–1000 nm silicon band
/// × ≈0.8 double-glazing transmission ≈ 1.0 mW/m². To be measured [M].
pub const MOON_IRRADIANCE_W_M2: f64 = 1.0e-3;

impl Moon {
    pub fn full_moon_south() -> Self {
        let (el, az) = (
            MOON_ELEVATION_DEG.to_radians(),
            MOON_AZIMUTH_DEG.to_radians(),
        );
        let towards_moon = V3::new(el.cos() * az.cos(), el.cos() * az.sin(), el.sin());
        Moon {
            travel: -towards_moon,
            irradiance_w_m2: MOON_IRRADIANCE_W_M2,
        }
    }

    /// Unoccluded irradiance on a surface with unit normal `n`, W/m².
    pub fn irradiance(&self, n: V3) -> f64 {
        self.irradiance_w_m2 * (-n.dot(self.travel)).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_angle_exponent_halves_intensity_at_40_degrees() {
        let m = cos_exponent_for_half_angle(SFH4715AS_HALF_ANGLE_DEG);
        assert!((m - 2.6007).abs() < 1e-3, "m = {m}");
        let led = LedArray::ceiling_node(V3::ZERO, V3::new(0.0, 0.0, -1.0));
        let phi = 40f64.to_radians();
        let at_40 = led.intensity(V3::new(phi.sin(), 0.0, -phi.cos()));
        assert!((at_40 / led.i0_w_sr - 0.5).abs() < 1e-12);
        assert_eq!(led.intensity(V3::new(0.0, 0.0, 1.0)), 0.0);
    }

    /// Cross-check the cos^m fit against the datasheet's integrating-sphere
    /// flux: 2π·0.9/(m+1) = 1.571 W against 1.530 W typ. (within 3%).
    #[test]
    fn cos_m_fit_matches_datasheet_total_flux() {
        let m = cos_exponent_for_half_angle(SFH4715AS_HALF_ANGLE_DEG);
        let flux = cos_m_flux(SFH4715AS_I0_W_SR, m);
        assert!(
            (flux / SFH4715AS_FLUX_W - 1.0).abs() < 0.03,
            "flux = {flux} W"
        );
    }

    #[test]
    fn inverse_square_law() {
        let led = LedArray::ceiling_node(V3::new(0.0, 0.0, 4.0), V3::new(0.0, 0.0, -1.0));
        let e1 = led.irradiance(V3::new(0.0, 0.0, 2.0), V3::Z);
        let e2 = led.irradiance(V3::ZERO, V3::Z);
        assert!((e1 / e2 - 4.0).abs() < 1e-12);
        assert!((e1 - led.i0_w_sr / 4.0).abs() < 1e-12);
    }
}

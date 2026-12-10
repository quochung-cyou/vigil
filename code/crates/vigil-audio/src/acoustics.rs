//! Room acoustics of a care-home room: energy impulse responses by the
//! image-source method, per octave band.
//!
//! - Image sources: J. B. Allen and D. A. Berkley, "Image method for
//!   efficiently simulating small-room acoustics", JASA 65(4), 943-950 (1979).
//!   For a shoebox room every image's energy is the source energy times
//!   (1 - alpha) per wall it reflects from, over 4 pi d^2, delayed by d / c.
//!   Only energy is kept (no phase), which is what the STI's modulation
//!   transfer function and the decay curve need (IEC 60268-16 indirect method;
//!   ISO 3382-1 Schroeder integration).
//! - Wall absorption per octave band: PTB's database (data/absorption.json,
//!   tools/audio/ptb_absorption.py), area-weighted per wall where a wall
//!   carries a window and curtain.
//! - Furniture (bed, armchair) absorbs as extra equivalent absorption area A,
//!   applied as the diffuse-field decay exp(-c A t / 4V) [D].
//! - Air absorption: ISO 9613-1:1993 equations (3)-(5).

use serde::{Deserialize, Serialize};

pub const BANDS_HZ: [f64; 7] = [125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0];
pub const NB: usize = 7;

/// Speed of sound in air at `t_c` °C, m/s [P]: 331.3·sqrt(1 + T/273.15).
pub fn speed_of_sound(t_c: f64) -> f64 {
    331.3 * (1.0 + t_c / 273.15).sqrt()
}

/// Air absorption coefficient, dB per metre, ISO 9613-1:1993 eq. (3)-(5).
pub fn air_absorption_db_per_m(f: f64, t_c: f64, rh_percent: f64, pa_kpa: f64) -> f64 {
    let t = t_c + 273.15;
    let t0 = 293.15;
    let t01 = 273.16;
    let pr = 101.325;
    let c = -6.8346 * (t01 / t).powf(1.261) + 4.6151;
    let psat_pr = 10f64.powf(c);
    let h = rh_percent * psat_pr / (pa_kpa / pr);
    let fr_o = (pa_kpa / pr) * (24.0 + 4.04e4 * h * (0.02 + h) / (0.391 + h));
    let fr_n = (pa_kpa / pr) * (t / t0).powf(-0.5) * (9.0 + 280.0 * h * (-4.170 * ((t / t0).powf(-1.0 / 3.0) - 1.0)).exp());
    8.686
        * f
        * f
        * (1.84e-11 * (pa_kpa / pr).recip() * (t / t0).sqrt()
            + (t / t0).powf(-2.5)
                * (0.01275 * (-2239.1 / t).exp() / (fr_o + f * f / fr_o) + 0.1068 * (-3352.0 / t).exp() / (fr_n + f * f / fr_n)))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Room {
    /// Inner dimensions, m.
    pub size: [f64; 3],
    /// Energy absorption per octave band of the six surfaces:
    /// x = 0, x = Lx, y = 0, y = Ly, floor (z = 0), ceiling (z = Lz).
    pub alpha: [[f64; NB]; 6],
    /// Extra equivalent absorption area of furniture, m² Sabine, per band.
    pub furniture_m2: [f64; NB],
    pub temperature_c: f64,
    pub humidity_percent: f64,
}

impl Room {
    pub fn volume(&self) -> f64 {
        self.size[0] * self.size[1] * self.size[2]
    }

    pub fn surface_areas(&self) -> [f64; 6] {
        let [x, y, z] = self.size;
        [y * z, y * z, x * z, x * z, x * y, x * y]
    }

    /// Sabine and Eyring reverberation times per band, s (with air absorption 4mV).
    pub fn rt60_formulas(&self) -> ([f64; NB], [f64; NB]) {
        let s = self.surface_areas();
        let st: f64 = s.iter().sum();
        let v = self.volume();
        let c = speed_of_sound(self.temperature_c);
        let k = 24.0 * std::f64::consts::LN_10 / c;
        let mut sab = [0.0; NB];
        let mut eyr = [0.0; NB];
        for b in 0..NB {
            let a: f64 = (0..6).map(|i| s[i] * self.alpha[i][b]).sum::<f64>() + self.furniture_m2[b];
            let m = air_absorption_db_per_m(BANDS_HZ[b], self.temperature_c, self.humidity_percent, 101.325) / (10.0 * std::f64::consts::LOG10_E);
            sab[b] = k * v / (a + 4.0 * m * v);
            let abar = (a / st).min(0.999);
            eyr[b] = k * v / (-st * (1.0 - abar).ln() + 4.0 * m * v);
        }
        (sab, eyr)
    }
}

/// Energy impulse responses per band, binned at `dt` seconds up to `t_max`.
/// Normalised so that the direct sound at 1 m would be 1.
pub struct Echogram {
    pub dt: f64,
    pub bands: Vec<Vec<f64>>,
    pub direct_distance_m: f64,
}

pub fn image_source_echogram(room: &Room, src: [f64; 3], rcv: [f64; 3], dt: f64, t_max: f64) -> Echogram {
    let c = speed_of_sound(room.temperature_c);
    let n_bins = (t_max / dt).ceil() as usize;
    let mut bands = vec![vec![0.0; n_bins]; NB];
    let l = room.size;
    let d_max = c * t_max;
    let air: Vec<f64> = BANDS_HZ.iter().map(|&f| air_absorption_db_per_m(f, room.temperature_c, room.humidity_percent, 101.325)).collect();
    let refl: Vec<[f64; NB]> = room.alpha.iter().map(|a| {
        let mut r = [0.0; NB];
        for b in 0..NB {
            r[b] = 1.0 - a[b];
        }
        r
    }).collect();
    let nmax: Vec<i64> = (0..3).map(|i| (d_max / (2.0 * l[i])).ceil() as i64 + 1).collect();
    let v = room.volume();
    for nx in -nmax[0]..=nmax[0] {
        for ux in 0..2i64 {
            let x = (1 - 2 * ux) as f64 * src[0] + 2.0 * nx as f64 * l[0] - rcv[0];
            let (ax0, axl) = ((nx - ux).unsigned_abs(), nx.unsigned_abs());
            for ny in -nmax[1]..=nmax[1] {
                for uy in 0..2i64 {
                    let y = (1 - 2 * uy) as f64 * src[1] + 2.0 * ny as f64 * l[1] - rcv[1];
                    let dxy2 = x * x + y * y;
                    if dxy2 > d_max * d_max {
                        continue;
                    }
                    let (ay0, ayl) = ((ny - uy).unsigned_abs(), ny.unsigned_abs());
                    for nz in -nmax[2]..=nmax[2] {
                        for uz in 0..2i64 {
                            let z = (1 - 2 * uz) as f64 * src[2] + 2.0 * nz as f64 * l[2] - rcv[2];
                            let d = (dxy2 + z * z).sqrt();
                            if d > d_max || d < 1e-6 {
                                continue;
                            }
                            let (az0, azl) = ((nz - uz).unsigned_abs(), nz.unsigned_abs());
                            let t = d / c;
                            let bin = (t / dt) as usize;
                            if bin >= n_bins {
                                continue;
                            }
                            let counts = [ax0, axl, ay0, ayl, az0, azl];
                            for b in 0..NB {
                                let mut e = 1.0 / (d * d);
                                for (w, &n) in counts.iter().enumerate() {
                                    if n > 0 {
                                        e *= refl[w][b].powi(n as i32);
                                    }
                                }
                                e *= 10f64.powf(-air[b] * d / 10.0);
                                e *= (-c * room.furniture_m2[b] * t / (4.0 * v)).exp();
                                bands[b][bin] += e;
                            }
                        }
                    }
                }
            }
        }
    }
    let dd = ((src[0] - rcv[0]).powi(2) + (src[1] - rcv[1]).powi(2) + (src[2] - rcv[2]).powi(2)).sqrt();
    Echogram { dt, bands, direct_distance_m: dd }
}

/// T30 per ISO 3382-1 from the Schroeder backward integral: line fit from -5 to -35 dB.
pub fn t30(e: &[f64], dt: f64) -> Option<f64> {
    let total: f64 = e.iter().sum();
    if total <= 0.0 {
        return None;
    }
    let mut rem = total;
    let mut pts = Vec::new();
    for (i, v) in e.iter().enumerate() {
        let db = 10.0 * (rem / total).log10();
        if (-35.0..=-5.0).contains(&db) {
            pts.push((i as f64 * dt, db));
        }
        rem -= v;
        if rem <= 0.0 {
            break;
        }
    }
    if pts.len() < 10 {
        return None;
    }
    let n = pts.len() as f64;
    let (sx, sy) = pts.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x, b + y));
    let (mx, my) = (sx / n, sy / n);
    let (num, den) = pts.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + (x - mx) * (y - my), b + (x - mx) * (x - mx)));
    let slope = num / den;
    if slope >= 0.0 {
        return None;
    }
    Some(-60.0 / slope)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn air_absorption_follows_iso_9613_1() {
        // ISO 9613-1 Table 1 gives about 4.7 dB/km at 1 kHz, 20 °C, 50 % RH.
        let a = air_absorption_db_per_m(1000.0, 20.0, 50.0, 101.325) * 1000.0;
        assert!((a - 4.7).abs() < 0.3, "{a} dB/km");
        let a8 = air_absorption_db_per_m(8000.0, 20.0, 50.0, 101.325);
        assert!(a8 > 10.0 * air_absorption_db_per_m(1000.0, 20.0, 50.0, 101.325));
    }

    #[test]
    fn decay_of_a_uniform_room_is_at_or_above_eyring() {
        // A shoebox with the same absorption on all walls. Eyring assumes a diffuse field; the
        // specular shoebox's grazing paths meet fewer walls per metre, so its late decay is
        // slower: the image-source T30 lies at or a little above Eyring's value (a 5 x 4 x 3 m
        // room with alpha 0.1 gave +16 % in an earlier run of this check).
        let room = Room { size: [4.0, 3.0, 2.5], alpha: [[0.2; NB]; 6], furniture_m2: [0.0; NB], temperature_c: 20.0, humidity_percent: 50.0 };
        let eg = image_source_echogram(&room, [1.1, 0.9, 1.2], [2.9, 2.1, 1.4], 0.001, 0.8);
        let (_sab, eyr) = room.rt60_formulas();
        let t = t30(&eg.bands[3], eg.dt).unwrap();
        assert!(t >= 0.95 * eyr[3] && t <= 1.25 * eyr[3], "ISM {t} s vs Eyring {} s", eyr[3]);
    }
}

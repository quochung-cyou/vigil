//! Each person's stature, from published anthropometric percentiles.
//!
//! Source [S]: Fryar CD, Carroll MD, Gu Q, Afful J, Ogden CL.
//! *Anthropometric reference data for children and adults: United States,
//! 2015–2018.* National Center for Health Statistics, Vital Health Stat 3(46),
//! 2021 (https://www.cdc.gov/nchs/data/series/sr_03/sr03-046-508.pdf,
//! sha256 936396720de7ce66b69e392a3b964d552f3170fc241f91fc9e93efb74c447b2d):
//! Table 9 (height in centimetres, adult females) and Table 11 (adult
//! males), all race and Hispanic-origin groups, measured standing height.
//!
//! Each character uses the row of its sex and age (manifest.json `ageYears`):
//! resident_female (78) women 70–79, resident_male (82) men 80 and over,
//! caregiver (34) women 30–39, resident_female_2 (88) and resident_female_3
//! (84) women 80 and over, resident_male_2 (74) men 70–79, caregiver_male
//! (45) men 40–49, caregiver_2 (26) women 20–29. A person's percentile is fixed by their id;
//! percentiles are drawn between the 5th and the 95th (the tabulated range)
//! [D] and heights interpolated linearly between the tabulated percentiles.
//! The figure is scaled uniformly about its support point by stature over
//! the character's built height (manifest.json `heightM`).

use crate::rig::{hash_id, CharacterId};

/// Tabulated percentiles (fractions).
pub const PERCENTILES: [f32; 9] = [0.05, 0.10, 0.15, 0.25, 0.50, 0.75, 0.85, 0.90, 0.95];

/// Women 70–79 years (Table 9), cm.
pub const WOMEN_70_79_CM: [f32; 9] = [147.5, 150.6, 152.3, 153.9, 157.9, 162.6, 164.8, 165.9, 168.1];
/// Men 80 years and over (Table 11), cm.
pub const MEN_80_PLUS_CM: [f32; 9] = [157.4, 161.0, 163.0, 166.0, 170.3, 175.3, 178.2, 179.6, 182.3];
/// Women 30–39 years (Table 9), cm.
pub const WOMEN_30_39_CM: [f32; 9] = [151.2, 154.1, 155.5, 157.9, 162.6, 167.7, 170.1, 171.3, 173.4];
/// Women 80 years and over (Table 9), cm.
pub const WOMEN_80_PLUS_CM: [f32; 9] = [145.3, 147.1, 149.3, 151.5, 155.8, 159.7, 161.8, 163.5, 166.7];
/// Women 20–29 years (Table 9), cm.
pub const WOMEN_20_29_CM: [f32; 9] = [151.0, 153.8, 155.3, 158.1, 162.8, 167.0, 169.5, 170.8, 172.8];
/// Men 70–79 years (Table 11), cm.
pub const MEN_70_79_CM: [f32; 9] = [161.5, 164.6, 166.2, 168.6, 173.1, 177.5, 179.3, 182.5, 184.7];
/// Men 40–49 years (Table 11), cm.
pub const MEN_40_49_CM: [f32; 9] = [163.6, 166.2, 168.3, 171.5, 176.5, 181.4, 183.0, 184.9, 188.4];

/// The height table a character's people are drawn from.
pub fn table(c: CharacterId) -> &'static [f32; 9] {
    match c {
        CharacterId::ResidentFemale => &WOMEN_70_79_CM,
        CharacterId::ResidentMale => &MEN_80_PLUS_CM,
        CharacterId::Caregiver => &WOMEN_30_39_CM,
        CharacterId::ResidentFemale2 | CharacterId::ResidentFemale3 => &WOMEN_80_PLUS_CM,
        CharacterId::ResidentMale2 => &MEN_70_79_CM,
        CharacterId::CaregiverMale => &MEN_40_49_CM,
        CharacterId::Caregiver2 => &WOMEN_20_29_CM,
    }
}

/// Height at percentile `p` (clamped to the tabulated 5th..95th), m.
pub fn height_at(table: &[f32; 9], p: f32) -> f32 {
    let p = p.clamp(PERCENTILES[0], PERCENTILES[8]);
    for k in 0..8 {
        let (p0, p1) = (PERCENTILES[k], PERCENTILES[k + 1]);
        if p <= p1 {
            let u = (p - p0) / (p1 - p0);
            return (table[k] + (table[k + 1] - table[k]) * u) / 100.0;
        }
    }
    table[8] / 100.0
}

/// A person's percentile, fixed by id: uniform over the 5th..95th.
pub fn percentile_of(id: &str) -> f32 {
    let u = hash_id(&format!("stature:{id}")) as f32 / 4_294_967_296.0;
    PERCENTILES[0] + u * (PERCENTILES[8] - PERCENTILES[0])
}

/// A person's stature, m.
pub fn stature_of(id: &str, c: CharacterId) -> f32 {
    height_at(table(c), percentile_of(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn medians_and_ends_match_the_tables() {
        assert!((height_at(&WOMEN_70_79_CM, 0.5) - 1.579).abs() < 1e-6);
        assert!((height_at(&MEN_80_PLUS_CM, 0.05) - 1.574).abs() < 1e-6);
        assert!((height_at(&MEN_80_PLUS_CM, 0.99) - 1.823).abs() < 1e-6);
        assert!((height_at(&WOMEN_30_39_CM, 0.625) - (162.6 + 167.7) / 200.0).abs() < 1e-5);
    }

    #[test]
    fn percentiles_spread_over_many_ids() {
        let ps: Vec<f32> = (0..2000).map(|i| percentile_of(&format!("resident-{i}"))).collect();
        let below_median = ps.iter().filter(|&&p| p < 0.5).count();
        assert!(ps.iter().all(|&p| (0.05..=0.95).contains(&p)));
        assert!((900..1100).contains(&below_median), "{below_median}");
    }
}

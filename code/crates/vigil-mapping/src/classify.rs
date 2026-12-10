//! What a mapped box is: its footprint and height matched to the product's
//! furniture priors, the size ranges of common care-home furniture [D:
//! ranges of typical products, broad on purpose; staff confirm every item
//! in the onboarding wizard, and confirmed sizes refine the ranges].
//!
//! Membership per dimension is 1 inside the range and falls off as a
//! Gaussian of the distance outside it (σ = 8 cm [D]); the score is the
//! product over long side, short side and, when the depth camera measured
//! it, height. A prior tied to a room kind counts at 0.3 in another room.
//! The runner-up is reported when it scores at least half the best.

use vigil_contract::{FurnitureKind, RoomKind};

#[derive(Clone, Copy, Debug)]
pub struct Prior {
    pub kind: FurnitureKind,
    pub long_m: (f64, f64),
    pub short_m: (f64, f64),
    pub height_m: (f64, f64),
    pub room: Option<RoomKind>,
}

/// Fall-off outside a range, metres [D].
pub const TOLERANCE_M: f64 = 0.08;
/// Weight of a prior in a room of another kind [D].
pub const OTHER_ROOM: f64 = 0.3;

pub fn priors() -> Vec<Prior> {
    use FurnitureKind::*;
    let p = |kind, long_m, short_m, height_m, room| Prior { kind, long_m, short_m, height_m, room };
    vec![
        // Care beds: 2.0–2.2 m long, 0.9–1.4 m wide, mattress 0.40–0.80 m
        // (adjustable); heights here are the item's top as the depth camera
        // sees it, and a head or foot board rises to about 1.2 m [D].
        p(Bed, (1.85, 2.30), (0.80, 1.50), (0.35, 1.20), Some(RoomKind::Bedroom)),
        p(Wardrobe, (0.60, 2.50), (0.40, 0.70), (1.70, 2.40), Some(RoomKind::Bedroom)),
        p(Nightstand, (0.35, 0.60), (0.30, 0.50), (0.45, 0.75), Some(RoomKind::Bedroom)),
        p(Sofa, (1.40, 2.40), (0.70, 1.00), (0.70, 1.00), Some(RoomKind::Living)),
        p(Table, (0.60, 1.80), (0.60, 1.00), (0.65, 0.80), None),
        p(Armchair, (0.65, 1.00), (0.65, 1.00), (0.80, 1.15), None),
        p(DiningChair, (0.38, 0.60), (0.38, 0.60), (0.75, 1.05), None),
        p(Toilet, (0.55, 0.75), (0.35, 0.45), (0.70, 0.85), Some(RoomKind::Bathroom)),
        p(Sink, (0.45, 0.80), (0.30, 0.55), (0.80, 0.95), Some(RoomKind::Bathroom)),
        p(Plant, (0.25, 0.50), (0.25, 0.50), (0.60, 1.50), None),
        p(FloorLamp, (0.20, 0.40), (0.20, 0.40), (1.40, 1.90), None),
        // Rollator walking aid.
        p(Walker, (0.55, 0.70), (0.50, 0.65), (0.80, 0.95), None),
        p(Wheelchair, (0.95, 1.10), (0.60, 0.70), (0.85, 0.95), None),
    ]
}

fn membership(v: f64, (lo, hi): (f64, f64)) -> f64 {
    let d = if v < lo { lo - v } else if v > hi { v - hi } else { 0.0 };
    (-(d / TOLERANCE_M).powi(2) / 2.0).exp()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Classified {
    pub kind: FurnitureKind,
    pub score: f64,
    pub alternative: Option<FurnitureKind>,
}

/// A height as the depth camera measured it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Height {
    /// The item's top was seen.
    Measured(f64),
    /// The camera saw the item up to the top of its view and no further:
    /// the item is at least this tall (a censored measurement).
    AtLeast(f64),
}

impl Height {
    pub fn measured(self) -> Option<f64> {
        match self {
            Height::Measured(h) => Some(h),
            Height::AtLeast(_) => None,
        }
    }

    /// How well a prior's height range fits: as `membership` for a measured
    /// top; for a censored one, any range reaching above it fits fully
    /// (the survival of the prior beyond the bound).
    fn fit(self, range: (f64, f64)) -> f64 {
        match self {
            Height::Measured(h) => membership(h, range),
            Height::AtLeast(h) if h <= range.1 => 1.0,
            Height::AtLeast(h) => membership(h, range),
        }
    }
}

/// Best kind for a box of `long` × `short` (metres) and height (if
/// measured) in a room of kind `room` (if known).
pub fn classify(long: f64, short: f64, height: Option<Height>, room: Option<RoomKind>) -> Classified {
    let (long, short) = if long >= short { (long, short) } else { (short, long) };
    let mut scored: Vec<(f64, FurnitureKind)> = priors()
        .iter()
        .map(|p| {
            let mut s = membership(long, p.long_m) * membership(short, p.short_m);
            if let Some(h) = height {
                s *= h.fit(p.height_m);
            }
            if let (Some(r), Some(pr)) = (room, p.room) {
                if r != pr {
                    s *= OTHER_ROOM;
                }
            }
            (s, p.kind)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (best, kind) = scored[0];
    let alternative = scored.get(1).filter(|(s, _)| *s >= 0.5 * best).map(|(_, k)| *k);
    Classified { kind, score: best, alternative }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_separates_an_armchair_from_a_table() {
        let a = classify(0.8, 0.8, Some(Height::Measured(0.95)), None);
        let t = classify(0.8, 0.8, Some(Height::Measured(0.75)), None);
        assert_eq!(a.kind, FurnitureKind::Armchair);
        assert_eq!(t.kind, FurnitureKind::Table);
        // Footprint alone cannot tell them apart.
        assert!(classify(0.8, 0.8, None, None).alternative.is_some());
        assert_eq!(classify(2.05, 0.95, Some(Height::Measured(0.55)), Some(RoomKind::Bedroom)).kind, FurnitureKind::Bed);
    }

    #[test]
    fn a_censored_height_does_not_count_against_a_tall_kind() {
        // A wardrobe seen only up to 0.95 m (the top of the level camera's view).
        let seen_to_top = classify(1.0, 0.6, Some(Height::AtLeast(0.95)), None);
        let measured = classify(1.0, 0.6, Some(Height::Measured(0.95)), None);
        assert_eq!(seen_to_top.kind, FurnitureKind::Wardrobe);
        assert_ne!(measured.kind, FurnitureKind::Wardrobe);
    }
}

//! The reference walking aid: the walker in the residents' rooms that the
//! product's perception, the simulator and the site map's walker item all
//! draw and recognise.
//!
//! Frames: the walker's own (x forward, away from its user who stands at −x;
//! y left; z up; origin on the floor at the frame's centre), as in
//! vigil-optics' `walker_parts`. All numbers are design decisions [D] (no
//! product datasheet).
//!
//! The robot does not couple to a walker: walker delivery was descoped on
//! 2026-11-15 (docs/results/walker_delivery_descoped.md), and the hitch, its
//! kit and the walker products it was checked against were removed from
//! vigil-hw with it. Their recorded results stay in
//! docs/results/walker_delivery_descoped/.

/// The reference walker: a four-legged frame, front legs on fixed wheels,
/// rear legs to the floor, side frames with a top rail and a low rail, a
/// front cross bar and foam grips. The single source of the walker's numbers
/// (vigil-optics draws it with these; the site map's walker item has this
/// footprint). All [D] (no product datasheet).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walker {
    /// Footprint along its heading and across, and its height (the grips), m.
    pub len_m: f64,
    pub wid_m: f64,
    pub h_m: f64,
    /// Aluminium tube radius (25 mm tube).
    pub tube_r_m: f64,
    /// Front wheel radius and width (the wheel sits under the front leg); both
    /// 0 for a frame whose front legs stand on ferrules.
    pub wheel_r_m: f64,
    pub wheel_width_m: f64,
    /// Top rail below the grips, low rail height, front cross bar height.
    pub rail_drop_m: f64,
    pub low_rail_m: f64,
    pub cross_bar_m: f64,
    /// Foam grips: length forward from the rear post top and radius.
    pub grip_length_m: f64,
    pub grip_r_m: f64,
}

pub const WALKER: Walker = Walker {
    len_m: 0.6,
    wid_m: 0.55,
    h_m: 0.85,
    tube_r_m: 0.0125,
    wheel_r_m: 0.0625,
    wheel_width_m: 0.03,
    rail_drop_m: 0.05,
    low_rail_m: 0.30,
    cross_bar_m: 0.55,
    grip_length_m: 0.14,
    grip_r_m: 0.018,
};

impl Walker {
    /// Leg axes: ±x of the front (+) and rear (−) legs, ±y of the side frames.
    pub fn leg_x(&self) -> f64 {
        self.len_m / 2.0 - self.tube_r_m
    }
    pub fn leg_y(&self) -> f64 {
        self.wid_m / 2.0 - self.tube_r_m
    }
    /// Front wheel contact to rear foot, m.
    pub fn wheelbase(&self) -> f64 {
        2.0 * self.leg_x()
    }
    /// Top of the front wheels (the front leg starts there; the floor for a
    /// walker whose front legs stand on ferrules).
    pub fn wheel_top(&self) -> f64 {
        2.0 * self.wheel_r_m
    }
    /// Front legs on wheels (`wheel_r_m` > 0); a frame on four ferrules has none.
    pub fn has_front_wheels(&self) -> bool {
        self.wheel_r_m > 0.0
    }
    /// Clear width between the side frames' tubes.
    pub fn clear_width(&self) -> f64 {
        2.0 * (self.leg_y() - self.tube_r_m)
    }

    /// The walker's tubes and wheels, walker frame, as vigil-optics'
    /// `walker_parts` draws them: per side the front leg from the wheel top
    /// (the floor on a ferrule frame) to the top rail, the rear post from the
    /// floor to the grip, the top and low rails, the grip and the front
    /// wheel; the cross bar between the front legs.
    pub fn parts(&self) -> Vec<WalkerTube> {
        let (x, y, r) = (self.leg_x(), self.leg_y(), self.tube_r_m);
        let (h, rail) = (self.h_m, self.h_m - self.rail_drop_m);
        let t = |kind, a, b, r| WalkerTube { kind, a, b, r };
        let mut v = Vec::new();
        for s in [-y, y] {
            v.push(t(TubeKind::FrontLeg, [x, s, self.wheel_top()], [x, s, rail], r));
            v.push(t(TubeKind::RearPost, [-x, s, 0.0], [-x, s, h], r));
            v.push(t(TubeKind::Rail, [-x, s, rail], [x, s, rail], r));
            v.push(t(TubeKind::Rail, [-x, s, self.low_rail_m], [x, s, self.low_rail_m], r));
            v.push(t(TubeKind::Grip, [-x, s, h], [-x + self.grip_length_m, s, h], self.grip_r_m));
            if self.has_front_wheels() {
                let half = self.wheel_width_m / 2.0;
                v.push(t(TubeKind::Wheel, [x, s - half, self.wheel_r_m], [x, s + half, self.wheel_r_m], self.wheel_r_m));
            }
        }
        v.push(t(TubeKind::Rail, [x, -y, self.cross_bar_m], [x, y, self.cross_bar_m], r));
        v
    }
}

/// What a walker tube is (what touches the floor, what the grips are).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TubeKind {
    FrontLeg,
    RearPost,
    Rail,
    Grip,
    Wheel,
}

/// One cylinder of the walker, from `a` to `b` (walker frame), radius `r`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkerTube {
    pub kind: TubeKind,
    pub a: [f64; 3],
    pub b: [f64; 3],
    pub r: f64,
}

impl WalkerTube {
    pub fn length_m(&self) -> f64 {
        ((self.b[0] - self.a[0]).powi(2) + (self.b[1] - self.a[1]).powi(2) + (self.b[2] - self.a[2]).powi(2)).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reference_walker_is_the_one_the_scene_draws() {
        // Pinned values: vigil-optics' walker constants and the site map's
        // walker item (sizeM [0.6, 0.55, 0.85]) must equal these; a change
        // here is a change of the reference walker everywhere.
        assert_eq!((WALKER.len_m, WALKER.wid_m, WALKER.h_m), (0.6, 0.55, 0.85));
        assert_eq!((WALKER.tube_r_m, WALKER.wheel_r_m, WALKER.wheel_width_m), (0.0125, 0.0625, 0.03));
        assert_eq!((WALKER.rail_drop_m, WALKER.low_rail_m, WALKER.cross_bar_m), (0.05, 0.30, 0.55));
        assert_eq!((WALKER.grip_length_m, WALKER.grip_r_m), (0.14, 0.018));
        assert!((WALKER.wheelbase() - 0.575).abs() < 1e-12);
    }
}

//! Where every part of the robot is: solid envelopes with their cut-outs, in
//! the robot frame (x forward, y left, z up; origin on the floor under the
//! base centre) at a given neck extension.
//!
//! This is the one source of the robot's physical arrangement. The mass
//! model takes its positions and sizes from here, the URDF and MJCF from the
//! mass model, and the website's 3D assembly reads the layout export. The
//! clearance checks (`findings`) run on the same solids:
//! - every part stays inside the shell (recessed skirt at bumper height,
//!   cylindrical wall, domed top), except parts that belong outside it;
//! - no two solid parts overlap, at the neck retracted, half and fully out;
//! - nothing but the declared blind sector crosses the LiDAR's optical band
//!   between the LiDAR and its window.
//!
//! Numbers are design decisions [D] unless their comment names a datasheet.

use crate::design::RobotDesign;

/// Clearance kept between neighbouring parts and to the shell [D].
pub const CLEARANCE_M: f64 = 0.003;
/// Grid step of the solid sampling in the checks [D]: overlaps thinner than
/// this can be missed, so it is kept below `CLEARANCE_M`.
pub const SAMPLE_M: f64 = 0.002;

/// Densities for the plates whose mass follows from their size, kg/m³ (handbook values).
pub const STEEL_KG_M3: f64 = 7850.0;
pub const ALUMINIUM_KG_M3: f64 = 2700.0;

/// Lower deck: the steel ballast plate under the drivetrain [D]. Its
/// bottom keeps this ground clearance (above the 20 mm thresholds the robot
/// crosses, PLAN §5.4); its thickness is solved for the mass target.
pub const LOWER_DECK_BOTTOM_M: f64 = 0.028;
/// Upper deck: aluminium plate above the casters and the drivetrain [D].
pub const UPPER_DECK_Z_M: f64 = 0.140;
pub const UPPER_DECK_THICKNESS_M: f64 = 0.003;
/// A pass-through panel grommet, every number from its datasheet (index id "heyco-strg": Heyco
/// pass-through TPE grommets, 6-SBTRG r3; TPE 80 Shore A, UL 94 V-0, −60 to +135 °C).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grommet {
    pub part: &'static str,
    /// The mounting hole (Heyco states one diameter and no tolerance).
    pub hole_m: f64,
    /// The cable bore (B, inner diameter).
    pub bore_m: f64,
    /// Head (A) and overall height (C).
    pub head_m: f64,
    pub height_m: f64,
}

impl Grommet {
    /// The deck is cut at the stated mounting hole.
    pub const fn cut_m(&self) -> f64 {
        self.hole_m
    }
}

/// STRG's rated panel thickness for mounting holes of 19.1 mm and up (heyco-strg); the 3.0 mm deck
/// sits 0.2 mm under its top. No open-bore series found puts 3.0 mm mid-range (Takachi NG -30 tops at 3.0).
pub const GROMMET_PANEL_M: [f64; 2] = [0.0008, 0.0032];
pub const STRG_750_4: Grommet = Grommet { part: "Heyco STRG 750-4 (13918)", hole_m: 0.0191, bore_m: 0.0064, head_m: 0.0279, height_m: 0.0107 };
pub const STRG_875_7: Grommet = Grommet { part: "Heyco STRG 875-7 (13920)", hole_m: 0.0222, bore_m: 0.0112, head_m: 0.0310, height_m: 0.0107 };
pub const STRG_1093_10: Grommet = Grommet { part: "Heyco STRG 1093-10 (13924)", hole_m: 0.0278, bore_m: 0.0160, head_m: 0.0366, height_m: 0.0107 };
/// The sizes the deck uses.
pub const DECK_GROMMET_SIZES: [Grommet; 3] = [STRG_750_4, STRG_875_7, STRG_1093_10];
/// A bundle's bore margin: the bore at least this much over the bundle [D].
pub const GROMMET_BORE_MARGIN_M: f64 = 0.001;

/// The upper deck's grommeted harness holes: centre (x, y) and cut diameter, m. Each hole carries the
/// smallest STRG size whose bore takes its bundle with GROMMET_BORE_MARGIN_M and passes the pre-terminated
/// plugs pulled through it (the GMSL2 coax's 12.7 mm plug through grommet 3); the bundles are the
/// harness router's, each hole where its grommet's head has room (grommet_blocked). The router seeds its
/// holes with these and opens a new pending hole for any crossing outside them: this table is its fixed
/// point (no hole pending, every hole used); assembly's grommet test checks each bundle, plug and head.
pub const DECK_GROMMETS_M: &[([f64; 2], f64)] = &[
    ([0.172, -0.112], STRG_750_4.cut_m()),
    ([-0.123, 0.158], STRG_875_7.cut_m()),
    ([0.181, 0.089], STRG_1093_10.cut_m()),
    ([-0.188, -0.073], STRG_1093_10.cut_m()),
    ([-0.076, -0.034], STRG_1093_10.cut_m()),
    ([-0.080, 0.034], STRG_1093_10.cut_m()),
    ([0.094, 0.031], STRG_1093_10.cut_m()),
    ([-0.0944, -0.1435], STRG_875_7.cut_m()),
];

/// The grommet a deck hole of this cut diameter carries.
pub fn deck_grommet(cut_m: f64) -> &'static Grommet {
    DECK_GROMMET_SIZES.iter().find(|g| (g.cut_m() - cut_m).abs() < 1e-9).expect("every deck hole is cut for a STRG size")
}

/// The smallest deck grommet whose bore takes a bundle of diameter `bundle_m` with
/// GROMMET_BORE_MARGIN_M and passes a pre-terminated plug `plug_m` across (0 for none): the one
/// size choice the deck's table and the harness router share. None when even the largest won't.
pub fn grommet_for(bundle_m: f64, plug_m: f64) -> Option<&'static Grommet> {
    DECK_GROMMET_SIZES.iter().find(|g| bundle_m + GROMMET_BORE_MARGIN_M <= g.bore_m + 1e-9 && plug_m < g.bore_m)
}

/// Why a grommet at `c` cannot sit there (None when it can): its head (head Ø, CLEARANCE_M around
/// it, the overall height split about the deck) must stay on the deck and clear every other part.
pub fn grommet_blocked(parts: &[LayoutPart], c: [f64; 2], g: &Grommet) -> Option<String> {
    let deck = parts.iter().find(|p| p.id == "chassis")?;
    let deck_r = deck.solid.aabb().1[0] - deck.solid.pos[0];
    let deck_z = deck.solid.pos[2];
    let head = g.head_m / 2.0 + CLEARANCE_M;
    if c[0].hypot(c[1]) + head > deck_r {
        return Some(format!("its head runs off the deck ({:.1} mm out of {:.1} mm)", (c[0].hypot(c[1]) + head) * 1e3, deck_r * 1e3));
    }
    let reach = UPPER_DECK_THICKNESS_M / 2.0 + (g.height_m - UPPER_DECK_THICKNESS_M) / 2.0 * 0.9;
    // The deck without this grommet's own hole (a hole centred within 1 mm of `c`).
    let own = |s: &Solid| matches!(s.prim, Prim::CylZ { .. }) && (s.pos[0] - c[0]).hypot(s.pos[1] - c[1]) < 0.001;
    let on_deck = |q: [f64; 3]| deck.solid.contains(q) && !deck.cutouts.iter().any(|s| !own(s) && s.contains(q));
    for k in 0..24 {
        let a = k as f64 * std::f64::consts::TAU / 24.0;
        // The hole and the head bear on deck material: not over another cut-out (the neck bore, a wheel well,
        // a notch, another grommet's hole).
        for rr in [g.cut_m() / 2.0 + 0.0005, (g.cut_m() / 2.0 + head) / 2.0, head] {
            if !on_deck([c[0] + rr * a.cos(), c[1] + rr * a.sin(), deck_z]) {
                return Some("its hole or head is not on deck material (another cut-out or the deck edge)".into());
            }
        }
        for rr in [g.bore_m / 2.0, head] {
            for dz in [reach, -reach] {
                let q = [c[0] + rr * a.cos(), c[1] + rr * a.sin(), deck_z + dz];
                if let Some(p) = parts.iter().find(|p| p.id != "chassis" && p.contains(q)) {
                    return Some(format!("its head hits {}", p.id));
                }
            }
        }
    }
    None
}

/// The clear grommet centre nearest `c` (2 mm rings out to 120 mm), if any.
pub fn nearest_clear_grommet(parts: &[LayoutPart], c: [f64; 2], g: &Grommet) -> Option<[f64; 2]> {
    // Candidates are judged on the deck without the hole at `c` (it moves).
    let mut parts = parts.to_vec();
    if let Some(deck) = parts.iter_mut().find(|p| p.id == "chassis") {
        deck.cutouts.retain(|s| !(matches!(s.prim, Prim::CylZ { .. }) && (s.pos[0] - c[0]).hypot(s.pos[1] - c[1]) < 0.001));
    }
    let parts = &parts;
    (1..=60).flat_map(|i| (0..72).map(move |k| (i as f64 * 0.002, k as f64 * std::f64::consts::TAU / 72.0))).map(|(r, a)| [c[0] + r * a.cos(), c[1] + r * a.sin()]).find(|q| grommet_blocked(parts, *q, g).is_none())
}

/// Bumper band radial thickness (TPU) [D]; the skirt behind it is recessed
/// by the band thickness and its full travel.
pub const BUMPER_BAND_THICKNESS_M: f64 = 0.006;

/// Slamtec RPLIDAR C1 (datasheet Fig. 4-1, index id slamtec-c1): 55.6 mm
/// square base, 41.3 mm tall, laser plane 29.8 mm above its base; the
/// optical window (receiving and emitting) spans 23.1-41.3 mm.
pub const C1_SIDE_M: f64 = 0.0556;
pub const C1_HEIGHT_M: f64 = 0.0413;
pub const C1_PLANE_M: f64 = 0.0298;
pub const C1_WINDOW_M: [f64; 2] = [0.0231, 0.0413];

/// Telescoping neck tubes [D]: wall thickness and the radius step between
/// nested tubes (wall + sliding clearance).
pub const NECK_WALL_M: f64 = 0.0015;
pub const NECK_STEP_M: f64 = 0.004;

/// Battery pack enclosure: a bought Bopla Euromas M 226-V0 (02226094), polycarbonate Lexan 945U
/// rated UL 94 V-0 at 1.5 mm and up (index ids "bopla-m226-v0", "sabic-lexan-945u-ul"): outer
/// 120 × 80 × 85 mm, inside 113 × 73 mm at the floor, 94 mm clear between the corner pillars
/// lengthwise, 79.5 mm assembly height. The cells lie between the pillars, the BMS on them.
pub const PACK_ENCLOSURE_M: [f64; 3] = [0.120, 0.080, 0.085];
pub const PACK_INSIDE_M: [f64; 3] = [0.113, 0.073, 0.0795];
pub const PACK_PILLAR_CLEAR_M: f64 = 0.094;
/// The enclosure's side wall: outer less inside at the same height, (120 − 114) / 2 = (119 − 113) / 2
/// = (80 − 74) / 2 = 3.0 mm (bopla-m226-v0, drawing 2K 226.007.03: 120/119 × 80/79 outer, 114/113 ×
/// 74/73 inside, rim/floor); the floor is drawn 3 mm. The cells stand on the floor's bosses,
/// PACK_FLOOR_M above it [D].
pub const PACK_WALL_M: f64 = (0.120 - 0.114) / 2.0;
pub const PACK_FLOOR_M: f64 = 0.0055;

/// Each pack's cable entries: HUMMEL HSK-K M20 × 1.5 cable glands (index id "hummel-cg-2025",
/// Cable Glands catalogue 2025-12), each with a multiple seal insert, in the pack's end wall toward
/// the robot's centre (its x face nearer x = 0), on the wall's vertical centre line.
#[derive(Clone, Copy, Debug)]
pub struct PackGland {
    /// The multiple seal insert (HSK-ME for the M20 body's 16 mm insert seat, p.93).
    pub insert: &'static str,
    /// Its holes' diameters (p.93).
    pub holes_m: &'static [f64],
    /// Its centre above the pack's centre [D: the two locknuts, 27 mm across flats, 31.2 mm across
    /// corners, one above the other inside the 36 mm wall flat between the corner pillars].
    pub dz_m: f64,
}

/// The gland's body, locknut and seal (hummel-cg-2025: HSK-K pp.11 and 16, GM-FS p.66, O-ring p.94).
pub const PACK_GLAND_BODY: &str = "HUMMEL HSK-K M20 × 1.5 cable gland, polyamide UL 94 V0, black (1.219.2001.50), with GM-FS M20 locknut (1.262.2001.50) and NBR O-ring 17 × 1.8 (1.321.2000.57) for IP68";
/// Through hole for M20 × 1.5 (p.174), thread length GL (p.11), locknut height (p.66), across flats
/// (p.11, p.66), the body's height above the wall (p.11), its insert seat (M20 / 16, p.93).
pub const PACK_GLAND_HOLE_M: f64 = 0.0202;
pub const PACK_GLAND_THREAD_M: f64 = 0.009;
pub const PACK_GLAND_NUT_M: f64 = 0.006;
pub const PACK_GLAND_AF_M: f64 = 0.027;
pub const PACK_GLAND_HEIGHT_M: f64 = 0.028;
pub const PACK_GLAND_INSERT_M: f64 = 0.016;
/// The glands' seal between two holes and to the insert's rim [D: HUMMEL draws no hole positions].
pub const PACK_GLAND_WEB_M: f64 = 0.001;
pub const PACK_GLANDS: [PackGland; 2] = [
    PackGland { insert: "HSK-ME 1.089.1601.19, 3 × 4 mm", holes_m: &[0.004, 0.004, 0.004], dz_m: 0.016 },
    PackGland { insert: "HSK-ME 1.089.1614.19, 2 × 4.5 mm", holes_m: &[0.0045, 0.0045], dz_m: -0.016 },
];

/// HUMMEL's sealing rule (hummel-cg-2025 p.6): a cable may be up to 20 % smaller than its hole, and
/// at most 1 mm smaller.
pub fn gland_hole_takes(hole_m: f64, cable_m: f64) -> bool {
    cable_m <= hole_m + 1e-9 && cable_m + 1e-9 >= hole_m - (0.2 * hole_m).min(0.001)
}

/// The gland's thread takes the wall and the locknut behind it (GL ≥ wall + nut).
pub fn gland_takes_wall(wall_m: f64) -> bool {
    wall_m + PACK_GLAND_NUT_M <= PACK_GLAND_THREAD_M + 1e-9
}

/// The holes' centres in an insert, (across, up) from its centre [D]: on a circle, PACK_GLAND_WEB_M
/// of seal between neighbours; two side by side, three at 120° from the top.
pub fn gland_hole_offsets(holes_m: &[f64]) -> Vec<[f64; 2]> {
    let n = holes_m.len();
    if n <= 1 {
        return vec![[0.0, 0.0]; n];
    }
    let big = holes_m.iter().copied().fold(0.0, f64::max);
    let r = (big + PACK_GLAND_WEB_M) / (2.0 * (std::f64::consts::PI / n as f64).sin());
    let start = if n % 2 == 0 { std::f64::consts::FRAC_PI_2 - std::f64::consts::PI / n as f64 } else { std::f64::consts::FRAC_PI_2 };
    (0..n)
        .map(|k| {
            let a = start + 2.0 * std::f64::consts::PI * k as f64 / n as f64;
            [r * a.cos(), r * a.sin()]
        })
        .collect()
}

/// Each of a pack's glands where it sits: the gland, the centre of its hole on the end wall's outer
/// face, and the wall's outward normal (toward the robot's centre).
pub fn pack_gland_places(pack: &Solid) -> Vec<(&'static PackGland, [f64; 3], [f64; 3])> {
    let (lo, hi) = pack.aabb();
    let s = if pack.pos[0] > 0.0 { -1.0 } else { 1.0 };
    let x = if s < 0.0 { lo[0] } else { hi[0] };
    PACK_GLANDS.iter().map(|g| (g, [x, pack.pos[1], pack.pos[2] + g.dz_m], [s, 0.0, 0.0])).collect()
}

/// The glands' through holes in a pack's end wall, as the pack's cut-outs.
fn pack_gland_holes(pack: &Solid) -> Vec<Solid> {
    pack_gland_places(pack)
        .into_iter()
        .map(|(_, c, n)| Solid { prim: Prim::CylZ { d: PACK_GLAND_HOLE_M, h: 2.0 * PACK_WALL_M + 0.002 }, pos: c, rpy: [0.0, n[0] * std::f64::consts::FRAC_PI_2, 0.0] })
        .collect()
}
/// Cells per pack laid out [along x, across y, layers in z] (6S1P), cell axis along x.
pub const PACK_GRID: [usize; 3] = [1, 3, 2];
/// Molicel INR-21700-P42A cell (datasheet: Ø21.7 mm, 70.2 mm long).
pub const CELL_DIAMETER_M: f64 = 0.0217;
pub const CELL_LENGTH_M: f64 = 0.0702;

/// Electronics bay upper level: an aluminium plate on stand-offs above the
/// level-A boards on the upper deck [D] (radius inside the wall, thickness).
pub const BAY_PLATE_RADIUS_M: f64 = 0.19;
pub const BAY_PLATE_THICKNESS_M: f64 = 0.002;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Prim {
    /// size = [x, y, z].
    Box([f64; 3]),
    /// Axis along local z: diameter, height.
    CylZ { d: f64, h: f64 },
    /// Axis along local y: diameter, length.
    CylY { d: f64, len: f64 },
    /// Tube about local z: outer and inner diameter, height.
    Band { d_out: f64, d_in: f64, h: f64 },
    Sphere { d: f64 },
    /// Spherical cap shell about local z: base radius, rise and wall; the
    /// local origin is the centre of its base circle.
    Cap { r: f64, rise: f64, wall: f64 },
}

/// A primitive placed in the robot frame: centre, then roll-pitch-yaw
/// (R = Rz·Ry·Rx, as in the URDF).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solid {
    pub prim: Prim,
    pub pos: [f64; 3],
    pub rpy: [f64; 3],
}

impl Solid {
    pub fn at(prim: Prim, pos: [f64; 3]) -> Self {
        Solid { prim, pos, rpy: [0.0; 3] }
    }

    fn local(&self, p: [f64; 3]) -> [f64; 3] {
        let d = [p[0] - self.pos[0], p[1] - self.pos[1], p[2] - self.pos[2]];
        // R^T d with R = Rz(yaw) Ry(pitch) Rx(roll).
        let (sr, cr) = self.rpy[0].sin_cos();
        let (sp, cp) = self.rpy[1].sin_cos();
        let (sy, cy) = self.rpy[2].sin_cos();
        let a = [cy * d[0] + sy * d[1], -sy * d[0] + cy * d[1], d[2]];
        let b = [cp * a[0] - sp * a[2], a[1], sp * a[0] + cp * a[2]];
        [b[0], cr * b[1] + sr * b[2], -sr * b[1] + cr * b[2]]
    }

    pub fn contains(&self, p: [f64; 3]) -> bool {
        let l = self.local(p);
        match self.prim {
            Prim::Box(s) => (0..3).all(|k| l[k].abs() <= s[k] / 2.0),
            Prim::CylZ { d, h } => l[0].hypot(l[1]) <= d / 2.0 && l[2].abs() <= h / 2.0,
            Prim::CylY { d, len } => l[0].hypot(l[2]) <= d / 2.0 && l[1].abs() <= len / 2.0,
            Prim::Band { d_out, d_in, h } => {
                let r = l[0].hypot(l[1]);
                r <= d_out / 2.0 && r >= d_in / 2.0 && l[2].abs() <= h / 2.0
            }
            Prim::Sphere { d } => (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt() <= d / 2.0,
            Prim::Cap { r, rise, wall } => {
                let rs = cap_sphere_radius(r, rise);
                let c = rise - rs; // sphere centre, local z
                let q = (l[0] * l[0] + l[1] * l[1] + (l[2] - c) * (l[2] - c)).sqrt();
                l[2] >= 0.0 && q <= rs && q >= rs - wall
            }
        }
    }

    /// Axis-aligned bounds in the robot frame (from the rotated envelope corners).
    pub fn aabb(&self) -> ([f64; 3], [f64; 3]) {
        let h = match self.prim {
            Prim::Box(s) => [s[0] / 2.0, s[1] / 2.0, s[2] / 2.0],
            Prim::CylZ { d, h } => [d / 2.0, d / 2.0, h / 2.0],
            Prim::CylY { d, len } => [d / 2.0, len / 2.0, d / 2.0],
            Prim::Band { d_out, h, .. } => [d_out / 2.0, d_out / 2.0, h / 2.0],
            Prim::Sphere { d } => [d / 2.0; 3],
            Prim::Cap { r, rise, .. } => [r, r, rise / 2.0],
        };
        let off = match self.prim {
            Prim::Cap { rise, .. } => rise / 2.0,
            _ => 0.0,
        };
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for sx in [-1.0, 1.0] {
            for sy in [-1.0, 1.0] {
                for sz in [-1.0, 1.0] {
                    let w = rotate(self.rpy, [sx * h[0], sy * h[1], off + sz * h[2]]);
                    for k in 0..3 {
                        lo[k] = lo[k].min(self.pos[k] + w[k]);
                        hi[k] = hi[k].max(self.pos[k] + w[k]);
                    }
                }
            }
        }
        (lo, hi)
    }
}

/// R = Rz·Ry·Rx applied to a vector.
pub fn rotate(rpy: [f64; 3], p: [f64; 3]) -> [f64; 3] {
    let (sr, cr) = rpy[0].sin_cos();
    let (sp, cp) = rpy[1].sin_cos();
    let (sy, cy) = rpy[2].sin_cos();
    let x1 = [p[0], cr * p[1] - sr * p[2], sr * p[1] + cr * p[2]];
    let x2 = [cp * x1[0] + sp * x1[2], x1[1], -sp * x1[0] + cp * x1[2]];
    [cy * x2[0] - sy * x2[1], sy * x2[0] + cy * x2[1], x2[2]]
}

/// Radius of the sphere whose cap has base radius `r` and rise `h`.
pub fn cap_sphere_radius(r: f64, h: f64) -> f64 {
    (r * r + h * h) / (2.0 * h)
}

/// What a part is to the checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A solid part inside the shell.
    Inside,
    /// Mounted in the shell wall or dome: may reach the shell's outer surface.
    Wall,
    /// Belongs outside the shell (bumper band, e-stop head, dock contacts) or
    /// is the shell itself: not checked against the shell.
    Outside,
    /// A budget envelope whose contents are laid out elsewhere (the
    /// electronics bay): checked like `Inside`.
    Envelope,
}

#[derive(Clone, Debug)]
pub struct LayoutPart {
    pub id: &'static str,
    pub label: &'static str,
    /// Rigid body: "base", "neck_k" (telescope section k), "head", "left_wheel", "right_wheel", "caster_N".
    pub body: String,
    pub solid: Solid,
    /// Volumes removed from the solid (wheel wells, bores, the LiDAR window).
    pub cutouts: Vec<Solid>,
    pub role: Role,
    /// Ids of parts this one may share volume with (a ball in its cup).
    pub nests: &'static [&'static str],
    pub source: String,
}

impl LayoutPart {
    pub fn contains(&self, p: [f64; 3]) -> bool {
        self.solid.contains(p) && !self.cutouts.iter().any(|c| c.contains(p))
    }

    fn may_overlap(&self, other: &LayoutPart) -> bool {
        self.nests.contains(&other.id) || other.nests.contains(&self.id)
    }
}

// ----- design-derived geometry ----------------------------------------------

/// Inner radius of the shell at height z: the recessed skirt behind the
/// bumper band, the cylindrical wall, then the domed top. Above the dome
/// (or below the floor) nothing inside is allowed: returns 0.
pub fn shell_inner_radius(d: &RobotDesign, z: f64) -> f64 {
    if z < 0.0 {
        0.0
    } else if z <= d.bumper_z1 {
        skirt_outer_radius(d) - d.shell_thickness
    } else if z <= wall_top(d) {
        d.base_radius - d.shell_thickness
    } else if z <= d.base_height {
        let rs = cap_sphere_radius(d.base_radius, d.dome_rise);
        let c = d.base_height - rs; // sphere centre height
        let r_out = (rs * rs - (z - c) * (z - c)).max(0.0).sqrt();
        (r_out - d.shell_thickness).max(0.0)
    } else {
        0.0
    }
}

/// Outer radius of the skirt behind the bumper band: the band's inner face
/// less its full travel.
pub fn skirt_outer_radius(d: &RobotDesign) -> f64 {
    d.bumper_radius - BUMPER_BAND_THICKNESS_M - d.bumper_travel
}

/// Top of the cylindrical wall, where the dome starts.
pub fn wall_top(d: &RobotDesign) -> f64 {
    d.base_height - d.dome_rise
}

/// Number of telescope tubes, their common length, and the height of the
/// fixed tube's foot. The foot must clear the drivetrain under the centre;
/// with that bound, the fewest tubes whose moving sections cover the stroke
/// with `neck_overlap` each.
pub fn neck_tubes(d: &RobotDesign) -> (usize, f64, f64) {
    let min_foot = neck_foot_min(d);
    for n in 2..=8usize {
        let len = d.neck_max / (n - 1) as f64 + d.neck_overlap;
        let foot = d.base_height - len;
        if foot >= min_foot {
            return (n, len, foot);
        }
    }
    let len = d.neck_max / 7.0 + d.neck_overlap;
    (8, len, d.base_height - len)
}

/// Lowest the neck's fixed tube may reach: above the drive motors and
/// brakes, which pass under the centre [D].
pub fn neck_foot_min(d: &RobotDesign) -> f64 {
    d.wheel_radius + d.motor_diameter.max(d.brake_diameter) / 2.0 + CLEARANCE_M
}

/// Each telescope tube at a neck extension: (outer radius, z bottom, z top, travel fraction).
pub fn neck_sections(d: &RobotDesign, neck: f64) -> Vec<(f64, f64, f64, f64)> {
    let (n, len, _) = neck_tubes(d);
    let e = neck.clamp(0.0, d.neck_max);
    (0..n)
        .map(|k| {
            let frac = k as f64 / (n - 1) as f64;
            let top = d.base_height + e * frac;
            (d.neck_radius - k as f64 * NECK_STEP_M, top - len, top, frac)
        })
        .collect()
}

/// The LiDAR's base height (the C1 sits so its laser plane is at `lidar_height`).
pub fn lidar_base_z(d: &RobotDesign) -> f64 {
    d.lidar_height - C1_PLANE_M
}

/// The C1's optical band (bottom and top of its window), robot frame z.
pub fn lidar_band(d: &RobotDesign) -> [f64; 2] {
    let b = lidar_base_z(d);
    [b + C1_WINDOW_M[0], b + C1_WINDOW_M[1]]
}

/// Half-width of the rear sector the neck's fixed tube hides from the LiDAR, degrees.
pub fn lidar_blind_half_deg(d: &RobotDesign) -> f64 {
    (d.neck_radius / d.lidar_x).asin().to_degrees()
}

/// The blind sector: centre azimuth (degrees from the robot's +x, measured
/// at the LiDAR) and full width.
pub fn lidar_blind_sector_deg(d: &RobotDesign) -> (f64, f64) {
    (180.0, 2.0 * lidar_blind_half_deg(d))
}

/// Battery pack envelope: the bought enclosure (PACK_ENCLOSURE_M).
pub fn pack_size(_d: &RobotDesign) -> [f64; 3] {
    PACK_ENCLOSURE_M
}

/// The cell block inside a pack (cells side by side, no spacers).
pub fn cell_block_m() -> [f64; 3] {
    [PACK_GRID[0] as f64 * CELL_LENGTH_M, PACK_GRID[1] as f64 * CELL_DIAMETER_M, PACK_GRID[2] as f64 * CELL_DIAMETER_M]
}

/// The cell block inside a pack's enclosure `pack` (its layout solid): centred in plan, on the
/// enclosure's floor (wall and floor plate under it), as the BMS above it is placed.
pub fn pack_cells(pack: &Solid) -> Solid {
    let b = cell_block_m();
    let (lo, _) = pack.aabb();
    Solid::at(Prim::Box(b), [pack.pos[0], pack.pos[1], lo[2] + PACK_WALL_M + PACK_FLOOR_M + b[2] / 2.0])
}

/// Problems fitting the cell block and the BMS board (on the cells) in the enclosure; empty when it fits.
pub fn pack_fit(bms_m: [f64; 3]) -> Vec<String> {
    let c = cell_block_m();
    let mut f = Vec::new();
    if c[0] + 2.0 * CLEARANCE_M > PACK_PILLAR_CLEAR_M {
        f.push(format!("the {:.1} mm cell block does not pass between the enclosure's pillars ({:.0} mm)", c[0] * 1e3, PACK_PILLAR_CLEAR_M * 1e3));
    }
    if c[1] + 2.0 * CLEARANCE_M > PACK_INSIDE_M[1] {
        f.push(format!("the {:.1} mm cell block is wider than the enclosure's {:.0} mm inside", c[1] * 1e3, PACK_INSIDE_M[1] * 1e3));
    }
    let stack = PACK_FLOOR_M + c[2] + CLEARANCE_M + bms_m[2] + CLEARANCE_M;
    if stack > PACK_INSIDE_M[2] {
        f.push(format!("cells and BMS stack {:.1} mm, over the enclosure's {:.1} mm assembly height", stack * 1e3, PACK_INSIDE_M[2] * 1e3));
    }
    if bms_m[0] > PACK_PILLAR_CLEAR_M || bms_m[1] + 2.0 * CLEARANCE_M > PACK_INSIDE_M[1] {
        f.push("the BMS board does not lie inside the enclosure".into());
    }
    f
}

/// Lower deck thickness: the steel plate's mass is what is left of the mass
/// target after every other part.
pub fn lower_deck_thickness(d: &RobotDesign, other_mass_kg: f64) -> f64 {
    (d.total_mass - other_mass_kg) / (STEEL_KG_M3 * lower_deck_area(d))
}

fn wheel_well(d: &RobotDesign, sign: f64, z: f64, h: f64) -> Solid {
    let c = CLEARANCE_M + 0.002;
    Solid::at(Prim::Box([2.0 * d.wheel_radius + 2.0 * c, d.wheel_width + 2.0 * c, h + 0.002]), [0.0, sign * d.wheel_offset, z])
}

/// Lower deck radius: inside the skirt.
pub fn lower_deck_radius(d: &RobotDesign) -> f64 {
    shell_inner_radius(d, LOWER_DECK_BOTTOM_M) - CLEARANCE_M
}

/// The caster housing passes through the lower deck (its ball sits below
/// the deck bottom), so the deck is bored for the housing.
fn caster_hole_radius(d: &RobotDesign) -> f64 {
    d.caster_housing_radius.max(d.caster_radius) + CLEARANCE_M
}

/// Plan area of the lower deck less its wheel wells, drive wells and caster holes.
pub fn lower_deck_area(d: &RobotDesign) -> f64 {
    let r = lower_deck_radius(d);
    let c = CLEARANCE_M + 0.002;
    let well = (2.0 * d.wheel_radius + 2.0 * c) * (d.wheel_width + 2.0 * c);
    let hole = std::f64::consts::PI * caster_hole_radius(d).powi(2);
    std::f64::consts::PI * r * r - 2.0 * well - 2.0 * drive_well_area(d) - 4.0 * hole
}

/// Upper deck radius and plan area (less wheel wells and the neck bore).
pub fn upper_deck_radius(d: &RobotDesign) -> f64 {
    shell_inner_radius(d, UPPER_DECK_Z_M) - CLEARANCE_M
}

pub fn upper_deck_area(d: &RobotDesign) -> f64 {
    let r = upper_deck_radius(d);
    let c = CLEARANCE_M + 0.002;
    let well = (2.0 * d.wheel_radius + 2.0 * c) * (d.wheel_width + 2.0 * c);
    let bore = std::f64::consts::PI * (d.neck_radius + CLEARANCE_M).powi(2);
    std::f64::consts::PI * r * r - 2.0 * well - bore
}

/// Plan area of the bay's upper plate less its bores (neck tube, neck drive).
pub fn bay_plate_area(d: &RobotDesign) -> f64 {
    let pi = std::f64::consts::PI;
    pi * BAY_PLATE_RADIUS_M.powi(2) - pi * (d.neck_radius + CLEARANCE_M).powi(2) - pi * (d.motor_diameter / 2.0 + CLEARANCE_M).powi(2)
}

/// Where the drive stack sits along y, per side (sign +1 left): wheel, then
/// the holding brake on the axle, then the gearmotor, inward.
pub fn drive_stack_y(d: &RobotDesign, sign: f64) -> (f64, f64) {
    let inner_face = d.wheel_offset - d.wheel_width / 2.0;
    let brake_c = inner_face - CLEARANCE_M - d.brake_length / 2.0;
    let motor_c = inner_face - CLEARANCE_M - d.brake_length - CLEARANCE_M - d.motor_length / 2.0;
    (sign * brake_c, sign * motor_c)
}

/// Drive-wheel suspension parts (suspension.rs) [D]:
/// - the carrier plate fills the gap between each holding brake and its gearmotor (both
///   bolt to it, the gearhead's shaft passes through it), square to the brake's Ø81 face;
/// - the arm beam, a 10 × 20 mm aluminium bar (y × z), runs from the carrier's front down
///   to the pivot; its rear end sits at `ARM_BEAM_REAR_M` (x, z), ahead of the gearmotor;
/// - the pivot bracket on the ballast plate: two 6 mm lugs either side of the beam with
///   the Ø8 shaft, its plain bearings and the arm's elastomer end stops, 20 mm long in x;
/// - the spring stands on a 3 mm seat on the beam's top, its upper seat (shimmed to the
///   preload at assembly) under the upper deck.
pub const CARRIER_THICKNESS_M: f64 = CLEARANCE_M;
pub const ARM_BEAM_M: [f64; 2] = [0.010, 0.020];
pub const ARM_BEAM_REAR_M: [f64; 2] = [0.030, 0.072];
pub const PIVOT_LUG_M: f64 = 0.006;
pub const PIVOT_LEN_M: f64 = 0.020;
pub const SPRING_SEAT_M: f64 = 0.003;
/// Room in x the drive wells in the ballast leave around the brake for its swing (the
/// brake's underside moves ≤ 2 mm along x over the travel) [D].
pub const DRIVE_WELL_SWING_M: f64 = 0.005;

/// The carrier plate's y range on side `sign` (between the brake and the gearmotor).
pub fn carrier_y(d: &RobotDesign, sign: f64) -> (f64, f64) {
    let (by, _) = drive_stack_y(d, sign);
    let outer = by.abs() - d.brake_length / 2.0;
    (sign * (outer - CARRIER_THICKNESS_M), sign * outer)
}

/// Centre y of the arm beam (inboard of the carrier, on the gearmotor's side).
pub fn arm_beam_y(d: &RobotDesign, sign: f64) -> f64 {
    let (inner, _) = carrier_y(d, sign);
    sign * (inner.abs() - ARM_BEAM_M[0] / 2.0)
}

/// The pivot of side `sign`, robot frame.
pub fn arm_pivot(d: &RobotDesign, sign: f64) -> [f64; 3] {
    [d.arm_pivot_x, arm_beam_y(d, sign), d.arm_pivot_z]
}

/// Slope of the arm beam (rad, + descending forward) and its centreline height at x.
fn beam_line(d: &RobotDesign) -> (f64, impl Fn(f64) -> f64) {
    let [rx, rz] = ARM_BEAM_REAR_M;
    let pitch = (rz - d.arm_pivot_z).atan2(d.arm_pivot_x - rx);
    (pitch, move |x: f64| rz - (x - rx) * pitch.tan())
}

/// The arm beam on side `sign`: from 4 mm behind its rear end to its boss round the pivot.
pub fn arm_beam(d: &RobotDesign, sign: f64) -> Solid {
    let [rx, rz] = ARM_BEAM_REAR_M;
    let (pitch, _) = beam_line(d);
    let run = (d.arm_pivot_x - rx).hypot(rz - d.arm_pivot_z);
    let (behind, boss) = (0.004, ARM_BEAM_M[1] / 2.0 + 0.001);
    let len = behind + run + boss;
    let (ux, uz) = (pitch.cos(), -pitch.sin());
    let c = len / 2.0 - behind;
    Solid { prim: Prim::Box([len, ARM_BEAM_M[0], ARM_BEAM_M[1]]), pos: [rx + c * ux, arm_beam_y(d, sign), rz + c * uz], rpy: [0.0, pitch, 0.0] }
}

/// The spring on side `sign` at a wheel bump (m, + up): from its seat on the beam up to its
/// length at that bump (its upper end fixed under the deck). The seat levels the sloping beam:
/// it stands `SPRING_SEAT_M` over the beam's top at the spring's rear edge, where it is highest.
pub fn spring_solid(d: &RobotDesign, sign: f64, bump: f64) -> Solid {
    let xs = d.arm_pivot_x - d.spring_lever;
    let (pitch, line) = beam_line(d);
    let bottom = line(xs - d.susp_spring.outer_d / 2.0) + ARM_BEAM_M[1] / 2.0 / pitch.cos() + SPRING_SEAT_M;
    let top = bottom + d.spring_installed_len;
    let len = crate::suspension::spring_len_m(d, bump);
    Solid::at(Prim::CylZ { d: d.susp_spring.outer_d, h: len }, [xs, arm_beam_y(d, sign), top - len / 2.0])
}

/// The drive well cut in the ballast plate under each brake, so the brake and the carrier can
/// droop below the plate's top (the wheel's own well is outboard of it).
fn drive_well(d: &RobotDesign, sign: f64, z: f64, h: f64) -> Solid {
    let c = CLEARANCE_M + 0.002;
    let (inner, _) = carrier_y(d, sign);
    let y0 = inner.abs() - CLEARANCE_M;
    let y1 = d.wheel_offset - d.wheel_width / 2.0 - c;
    let w = d.brake_diameter + 2.0 * (CLEARANCE_M + DRIVE_WELL_SWING_M);
    Solid::at(Prim::Box([w, y1 - y0, h + 0.002]), [0.0, sign * (y0 + y1) / 2.0, z])
}

/// Plan area of one drive well.
fn drive_well_area(d: &RobotDesign) -> f64 {
    match drive_well(d, 1.0, 0.0, 0.0).prim {
        Prim::Box(b) => b[0] * b[1],
        _ => unreachable!(),
    }
}

/// Battery pack centre x (front pack; the rear one is mirrored): just ahead
/// of the drivetrain.
pub fn pack_x(d: &RobotDesign) -> f64 {
    d.motor_diameter.max(d.brake_diameter) / 2.0 + CLEARANCE_M + 0.002 + pack_size(d)[0] / 2.0
}

/// The robot's parts at neck extension `neck`, robot frame.
pub fn parts(d: &RobotDesign, neck: f64) -> Vec<LayoutPart> {
    let mut v = Vec::new();
    let p = |id: &'static str, label: &'static str, body: &str, solid: Solid, cutouts: Vec<Solid>, role: Role, nests: &'static [&'static str], source: &str| LayoutPart {
        id,
        label,
        body: body.to_string(),
        solid,
        cutouts,
        role,
        nests,
        source: source.to_string(),
    };
    let wz = d.wheel_radius;

    // Shell: skirt behind the bumper, wall, dome with the LiDAR window.
    let skirt_r = skirt_outer_radius(d);
    v.push(p("skirt", "Shell skirt behind the bumper", "base", Solid::at(Prim::Band { d_out: 2.0 * skirt_r, d_in: 2.0 * (skirt_r - d.shell_thickness), h: d.bumper_z1 - d.bumper_z0 }, [0.0, 0.0, (d.bumper_z0 + d.bumper_z1) / 2.0]), vec![], Role::Outside, &[], "recessed by the bumper band and its travel [D]"));
    let wt = wall_top(d);
    v.push(p("shell", "Shell wall (ASA)", "base", Solid::at(Prim::Band { d_out: 2.0 * d.base_radius, d_in: 2.0 * (d.base_radius - d.shell_thickness), h: wt - d.bumper_z1 }, [0.0, 0.0, (wt + d.bumper_z1) / 2.0]), vec![], Role::Outside, &[], "design: base radius, shell thickness"));
    let band = lidar_band(d);
    // The window runs from the dome's base (the shell top) to clear above the LiDAR band: the printed
    // dome is the cap above it, no ring left below the window.
    let (w_lo, w_hi) = ((band[0] - CLEARANCE_M).min(wt) - 0.001, band[1] + CLEARANCE_M);
    let window = Solid::at(Prim::CylZ { d: 2.0 * d.base_radius + 0.01, h: w_hi - w_lo }, [0.0, 0.0, (w_lo + w_hi) / 2.0]);
    let mut dome_cuts = vec![window];
    dome_cuts.extend(pass_throughs(d).into_iter().map(|(s, _)| s));
    v.push(p("dome", "Domed top with the 360° LiDAR window", "base", Solid::at(Prim::Cap { r: d.base_radius, rise: d.dome_rise, wall: d.shell_thickness }, [0.0, 0.0, wt]), dome_cuts, Role::Outside, &[], "design: dome rise; window band = C1 optical window (slamtec-c1 Fig. 4-1) + clearance; neck bore and e-stop hole"));
    v.push(p("bumper", "Bumper band (4 switch segments)", "base", Solid::at(Prim::Band { d_out: 2.0 * d.bumper_radius, d_in: 2.0 * (d.bumper_radius - BUMPER_BAND_THICKNESS_M), h: d.bumper_z1 - d.bumper_z0 }, [0.0, 0.0, (d.bumper_z0 + d.bumper_z1) / 2.0]), vec![], Role::Outside, &[], "design: bumper radius and height"));

    // Decks.
    let t_low = lower_deck_thickness(d, crate::mass::MassModel::others_than_ballast(d, neck));
    let low_z = LOWER_DECK_BOTTOM_M + t_low / 2.0;
    let mut low_cuts = vec![wheel_well(d, 1.0, low_z, t_low), wheel_well(d, -1.0, low_z, t_low), drive_well(d, 1.0, low_z, t_low), drive_well(d, -1.0, low_z, t_low)];
    for c in d.caster_positions() {
        low_cuts.push(Solid::at(Prim::CylZ { d: 2.0 * caster_hole_radius(d), h: t_low + 0.002 }, [c[0], c[1], low_z]));
    }
    v.push(p("ballast", "Lower deck: steel ballast plate", "base", Solid::at(Prim::CylZ { d: 2.0 * lower_deck_radius(d), h: t_low }, [0.0, 0.0, low_z]), low_cuts, Role::Inside, &[], "thickness solved for the mass target (steel 7850 kg/m³)"));
    let up_z = UPPER_DECK_Z_M + UPPER_DECK_THICKNESS_M / 2.0;
    let mut up_cuts = vec![
        wheel_well(d, 1.0, up_z, UPPER_DECK_THICKNESS_M),
        wheel_well(d, -1.0, up_z, UPPER_DECK_THICKNESS_M),
        Solid::at(Prim::CylZ { d: 2.0 * (d.neck_radius + CLEARANCE_M), h: UPPER_DECK_THICKNESS_M + 0.002 }, [0.0, 0.0, up_z]),
    ];
    // The harness's grommeted holes (asm.rs names them grommet_1 …).
    up_cuts.extend(DECK_GROMMETS_M.iter().map(|(c, dia)| Solid::at(Prim::CylZ { d: *dia, h: UPPER_DECK_THICKNESS_M + 0.002 }, [c[0], c[1], up_z])));
    v.push(p("chassis", "Upper deck: aluminium chassis plate", "base", Solid::at(Prim::CylZ { d: 2.0 * upper_deck_radius(d), h: UPPER_DECK_THICKNESS_M }, [0.0, 0.0, up_z]), up_cuts, Role::Inside, &[], "3 mm aluminium [D]"));

    // Drive: wheel, holding brake on the axle, gearmotor.
    for (sign, side, w, b, m) in [(1.0, "left", "wheel_l", "brake_l", "motor_l"), (-1.0, "right", "wheel_r", "brake_r", "motor_r")] {
        let (by, my) = drive_stack_y(d, sign);
        let body = format!("{side}_wheel");
        v.push(p(w, if sign > 0.0 { "Left drive wheel" } else { "Right drive wheel" }, &body, Solid::at(Prim::CylY { d: 2.0 * d.wheel_radius, len: d.wheel_width }, [0.0, sign * d.wheel_offset, wz]), vec![], Role::Inside, &[], "design: wheel radius, width, offset"));
        v.push(p(b, if sign > 0.0 { "Left holding brake" } else { "Right holding brake" }, "base", Solid::at(Prim::CylY { d: d.brake_diameter, len: d.brake_length }, [0.0, by, wz]), vec![], Role::Inside, &[], "mayr-roba-stop-m: size 2 outer Ø D1 81 mm; length [D] envelope"));
        v.push(p(m, if sign > 0.0 { "Left gearmotor" } else { "Right gearmotor" }, "base", Solid::at(Prim::CylY { d: d.motor_diameter, len: d.motor_length }, [0.0, my, wz]), vec![], Role::Inside, &[], "gearmotor envelope (design: motor diameter, length)"));
    }
    // Suspension: per side the carrier plate and arm beam (riding on the arm with the wheel, brake and
    // gearmotor: suspension::ARM_PARTS), the pivot bracket on the ballast and the spring under the deck.
    for (sign, side) in [(1.0, 0usize), (-1.0, 1usize)] {
        let [carrier, arm, pivot, spring] = SUSPENSION_IDS[side];
        let left = sign > 0.0;
        let (ci, co) = carrier_y(d, sign);
        let carrier_solid = Solid::at(Prim::Box([d.brake_diameter, CARRIER_THICKNESS_M, d.brake_diameter]), [0.0, (ci + co) / 2.0, wz]);
        v.push(p(carrier, if left { "Left drive carrier plate (brake and gearmotor bolt to it)" } else { "Right drive carrier plate (brake and gearmotor bolt to it)" }, "base", carrier_solid, vec![], Role::Inside, &CARRIER_NESTS[side], "3 mm aluminium [D] in the brake-gearmotor gap, the brake's Ø81 face square (mayr-roba-stop-m D1)"));
        v.push(p(arm, if left { "Left swing arm beam" } else { "Right swing arm beam" }, "base", arm_beam(d, sign), vec![], Role::Inside, &ARM_NESTS[side], "10 × 20 mm aluminium bar [D] from the carrier down to the pivot (design: arm pivot)"));
        let y0 = arm_beam_y(d, sign).abs() - ARM_BEAM_M[0] / 2.0 - CLEARANCE_M - PIVOT_LUG_M;
        let y1 = arm_beam_y(d, sign).abs() + ARM_BEAM_M[0] / 2.0 + CLEARANCE_M + PIVOT_LUG_M;
        let z0 = low_z + t_low / 2.0 + 1e-6;
        let z1 = d.arm_pivot_z + ARM_BEAM_M[1] / 2.0;
        v.push(p(pivot, if left { "Left arm pivot bracket (lugs, Ø8 shaft, bearings, stops)" } else { "Right arm pivot bracket (lugs, Ø8 shaft, bearings, stops)" }, "base", Solid::at(Prim::Box([PIVOT_LEN_M, y1 - y0, z1 - z0]), [d.arm_pivot_x, sign * (y0 + y1) / 2.0, (z0 + z1) / 2.0]), vec![], Role::Inside, &PIVOT_NESTS[side], "two 6 mm aluminium lugs [D] on the ballast either side of the beam"));
        v.push(p(spring, if left { "Left suspension spring (Gutekunst D-276)" } else { "Right suspension spring (Gutekunst D-276)" }, "base", spring_solid(d, sign, 0.0), vec![], Role::Inside, &[], "gutekunst-d276: De 22.5 mm; installed length [D] (design: spring_installed_len)"));
    }

    // Casters: the ball, and its housing through the lower deck up to its mounting face.
    for (i, c) in d.caster_positions().iter().enumerate() {
        let id = CASTERS[i];
        v.push(p(id, "Caster ball", id, Solid::at(Prim::Sphere { d: 2.0 * d.caster_radius }, [c[0], c[1], d.caster_radius]), vec![], Role::Inside, &CUP_OF[i], "omnitrack OC50: ball Ø50.8 mm (OC50_2D.pdf)"));
        let h = d.caster_mount_height - d.caster_housing_bottom;
        v.push(p(CASTER_CUPS[i], "Caster housing: Omnitrack OC50", "base", Solid::at(Prim::CylZ { d: 2.0 * d.caster_housing_radius, h }, [c[0], c[1], d.caster_housing_bottom + h / 2.0]), vec![], Role::Inside, &BALL_OF[i], "omnitrack OC50: housing Ø75 mm, 77 mm floor to mounting face (OC50_2D.pdf, catalogue p.17)"));
    }

    // Battery packs, front and rear of the drivetrain, standing on the lower deck.
    let ps = pack_size(d);
    // Standing on the ballast: 1 µm above its top, so float rounding never puts the box inside it.
    let pz = low_z + t_low / 2.0 + 1e-6 + ps[2] / 2.0;
    let px = pack_x(d);
    // Each with its cable glands' holes in the end wall toward the centre (PACK_GLANDS).
    let (box_a, box_b) = (Solid::at(Prim::Box(ps), [px, 0.0, pz]), Solid::at(Prim::Box(ps), [-px, 0.0, pz]));
    v.push(p("battery_a", "Battery pack A (6S1P P42A)", "base", box_a, pack_gland_holes(&box_a), Role::Inside, &["bms_a"], "bopla-m226-v0: Euromas M 226-V0 120 × 80 × 85 mm (UL 94 V-0 PC); molicel-p42a: 1 × 3 × 2 cells Ø21.7 × 70.2 mm inside"));
    v.push(p("battery_b", "Battery pack B (6S1P P42A)", "base", box_b, pack_gland_holes(&box_b), Role::Inside, &["bms_b"], "bopla-m226-v0: Euromas M 226-V0 120 × 80 × 85 mm (UL 94 V-0 PC); molicel-p42a: 1 × 3 × 2 cells Ø21.7 × 70.2 mm inside"));

    // Neck: fixed tube in the base, moving sections; the head on the last.
    let secs = neck_sections(d, neck);
    let ids: [&'static str; 8] = ["neck_1", "neck_2", "neck_3", "neck_4", "neck_5", "neck_6", "neck_7", "neck_8"];
    for (k, &(r, z0, z1, _)) in secs.iter().enumerate() {
        let body = if k == 0 { "base".to_string() } else { format!("neck_{}", k + 1) };
        let label = if k == 0 { "Neck: fixed outer tube" } else { "Neck: telescope section" };
        v.push(p(ids[k], label, &body, Solid::at(Prim::Band { d_out: 2.0 * r, d_in: 2.0 * (r - NECK_WALL_M), h: z1 - z0 }, [0.0, 0.0, (z0 + z1) / 2.0]), vec![], Role::Inside, &[], "telescope [D]: tube count and length from the stroke, the overlap and the drivetrain below"));
    }
    v.push(p("head", "Head shell", "head", Solid::at(Prim::CylZ { d: 2.0 * d.head_radius, h: d.head_height }, [0.0, 0.0, d.head_z(neck)]), vec![], Role::Outside, &[], "design: head radius, height"));

    // Electronics bay: every board where it sits, on two levels between the
    // upper deck and the LiDAR (layout [D]; sizes from the boards' drawings).
    let za = UPPER_DECK_Z_M + UPPER_DECK_THICKNESS_M;
    let box_on = |z0: f64, s: [f64; 3], x: f64, y: f64| Solid::at(Prim::Box(s), [x, y, z0 + s[2] / 2.0]);
    let epos = crate::boards::epos4().size_m;
    let g9 = crate::boards::g9se().size_m;
    v.push(p("epos4_l", "Left drive driver: EPOS4 Compact 60/20", "base", box_on(za, epos, -0.085, 0.09), vec![], Role::Inside, &[], "maxon-epos4-6020-sto: 80 × 69 × 35 mm"));
    v.push(p("epos4_r", "Right drive driver: EPOS4 Compact 60/20", "base", box_on(za, epos, -0.085, -0.09), vec![], Role::Inside, &[], "maxon-epos4-6020-sto: 80 × 69 × 35 mm"));
    v.push(p("epos4_neck", "Neck driver: EPOS4 Compact 60/20", "base", box_on(za, epos, 0.085, 0.09), vec![], Role::Inside, &[], "maxon-epos4-6020-sto: 80 × 69 × 35 mm"));
    v.push(p("relay", "Safety relay: Omron G9SE-221-T05 (lying flat)", "base", box_on(za, g9, 0.096, -0.095), vec![], Role::Inside, &[], "omron-g9se: 22.5 × 124 × 111.6 mm"));
    v.push(p("charger_a", "Charger A: BQ25756 + power stage", "base", box_on(za, [0.060, 0.050, 0.015], 0.0, 0.135), vec![], Role::Inside, &[], "allocation: board envelope [D] (ti-bq25756 + its EVM power stage)"));
    v.push(p("charger_b", "Charger B: BQ25756 + power stage", "base", box_on(za, [0.060, 0.050, 0.015], 0.0, -0.135), vec![], Role::Inside, &[], "allocation: board envelope [D] (ti-bq25756 + its EVM power stage)"));
    v.push(p("dcdc5", "DC-DC 5 V: TPSM63610 board", "base", box_on(za, [0.025, 0.025, 0.006], 0.0, 0.07), vec![], Role::Inside, &[], "allocation: board envelope [D] (ti-tpsm63610 module 7.5 × 6.5 × 4 mm)"));
    v.push(p("dcdc12", "DC-DC 12 V: RPMB12-3.0 board", "base", box_on(za, [0.025, 0.025, 0.006], 0.0, -0.07), vec![], Role::Inside, &[], "allocation: board envelope [D] (recom-rpmb12 12.2 × 12.2 × 3.75 mm)"));
    v.push(p("dcdc24", "DC-DC 24 V: LTM8056 board", "base", box_on(za, [0.030, 0.030, 0.008], -0.055, 0.0), vec![], Role::Inside, &[], "allocation: board envelope [D] (adi-ltm8056 BGA 15 × 15 × 4.92 mm)"));
    v.push(p("lift_drive", "Neck drive: maxon EC-i 40 + GP 42 C (standing)", "base", Solid::at(Prim::CylZ { d: d.motor_diameter, h: d.motor_length }, [0.065, 0.0, za + d.motor_length / 2.0]), vec![], Role::Inside, &[], "maxon-gp42c: Ø42 × 93.3 mm combination (p.441)"));
    let zb = za + d.bay_standoff;
    v.push(p("bay_plate", "Bay upper level: aluminium plate", "base", Solid::at(Prim::CylZ { d: 2.0 * BAY_PLATE_RADIUS_M, h: BAY_PLATE_THICKNESS_M }, [0.0, 0.0, zb - BAY_PLATE_THICKNESS_M / 2.0]), vec![
        Solid::at(Prim::CylZ { d: 2.0 * (d.neck_radius + CLEARANCE_M), h: BAY_PLATE_THICKNESS_M + 0.002 }, [0.0, 0.0, zb - BAY_PLATE_THICKNESS_M / 2.0]),
        Solid::at(Prim::CylZ { d: d.motor_diameter + 2.0 * CLEARANCE_M, h: BAY_PLATE_THICKNESS_M + 0.002 }, [0.065, 0.0, zb - BAY_PLATE_THICKNESS_M / 2.0]),
    ], Role::Inside, &[], "2 mm aluminium on stand-offs [D]; bores for the neck tube and the neck drive"));
    let lp = crate::boards::launchpad_tms570().size_m;
    v.push(p("tms570", "Safety controller: LAUNCHXL2-570LC43 (turned 90°)", "base", Solid { prim: Prim::Box(lp), pos: [-0.09, 0.0, zb + lp[2] / 2.0], rpy: [0.0, 0.0, std::f64::consts::FRAC_PI_2] }, vec![], Role::Inside, &[], "ti-launchxl2-570lc43: 130.81 × 67.31 mm board"));
    let pi = crate::boards::pi5().size_m;
    v.push(p("pi5", "Main computer: Raspberry Pi 5", "base", box_on(zb, pi, 0.075, 0.07), vec![], Role::Inside, &[], "rpi5-mech: 85 × 56 mm board"));
    v.push(p("des", "Camera deserializer: MAX96714 board", "base", box_on(zb, [0.040, 0.030, 0.006], 0.08, 0.125), vec![], Role::Inside, &[], "allocation: board envelope [D] (adi-max96714), within 200 mm of the Pi's CSI connector as routed"));
    v.push(p("brake_driver", "Brake driver: TPS272C45 board", "base", box_on(zb, [0.025, 0.020, 0.003], 0.075, -0.10), vec![], Role::Inside, &[], "allocation: board envelope [D] (ti-tps272c45 QFN-24 5 × 4 mm)"));
    // The BMS boards lie on their cells inside each pack's enclosure (pack_fit checks the stack).
    let cells_top = LOWER_DECK_BOTTOM_M + t_low + PACK_WALL_M + PACK_FLOOR_M + cell_block_m()[2] + CLEARANCE_M;
    v.push(p("bms_a", "BMS A: BQ76942 board", "base", box_on(cells_top, [0.060, 0.040, 0.008], pack_x(d), 0.0), vec![], Role::Inside, &["battery_a"], "allocation: board envelope [D] (ti-bq76942 TQFP-48 7 × 7 mm), inside pack A's enclosure"));
    v.push(p("bms_b", "BMS B: BQ76942 board", "base", box_on(cells_top, [0.060, 0.040, 0.008], -pack_x(d), 0.0), vec![], Role::Inside, &["battery_b"], "allocation: board envelope [D] (ti-bq76942 TQFP-48 7 × 7 mm), inside pack B's enclosure"));

    // LiDAR, depth camera, cliff sensors, e-stop, light ring.
    v.push(p("lidar", "LiDAR: RPLIDAR C1", "base", Solid::at(Prim::Box([C1_SIDE_M, C1_SIDE_M, C1_HEIGHT_M]), [d.lidar_x, 0.0, lidar_base_z(d) + C1_HEIGHT_M / 2.0]), vec![], Role::Inside, &[], "slamtec-c1: 55.6 × 55.6 × 41.3 mm, laser plane 29.8 mm (Fig. 4-1)"));
    let dm = d.depth_camera_mount();
    v.push(p("d435", "Depth camera: RealSense D435", "base", Solid { prim: Prim::Box([0.025, 0.090, 0.025]), pos: dm, rpy: [0.0, -d.depth_camera_tilt_deg.to_radians(), 0.0] }, vec![], Role::Inside, &[], "realsense-d400: D43x camera 90 × 25 × 25 mm; tilted up [D]"));
    for (i, (xy, a)) in d.cliff_positions().iter().zip(d.cliff_angles_deg).enumerate() {
        let id: &'static str = ["cliff_1", "cliff_2", "cliff_3", "cliff_4"][i];
        v.push(p(id, "Cliff ToF: VL53L4CD on its carrier", "base", Solid { prim: Prim::Box([0.020, 0.020, 0.005]), pos: [xy[0], xy[1], d.cliff_height], rpy: [0.0, std::f64::consts::FRAC_PI_2 + d.cliff_tilt_deg.to_radians(), a.to_radians()] }, vec![], Role::Wall, &[], "carrier 20 × 20 × 5 mm [D] (st-vl53l4cd package 4.4 × 2.4 × 1 mm)"));
    }
    let ea = d.estop_angle_deg.to_radians();
    let exy = [d.estop_radius * ea.cos(), d.estop_radius * ea.sin()];
    let ez = dome_surface_z(d, d.estop_radius);
    v.push(p("estop", "Emergency stop: body below the dome", "base", Solid::at(Prim::CylZ { d: d.estop_body_diameter, h: d.estop_body_depth }, [exy[0], exy[1], ez - d.estop_body_depth / 2.0]), vec![], Role::Inside, &[], "e-stop body below the panel (design: body diameter, depth)"));
    v.push(p("estop_head", "Emergency stop: mushroom head", "base", Solid::at(Prim::CylZ { d: 0.040, h: 0.025 }, [exy[0], exy[1], ez + 0.0125]), vec![], Role::Outside, &[], "Ø40 mm head [D]"));
    let ring_z = d.ring_z;
    v.push(p("ring", "Amber light ring", "base", Solid::at(Prim::Band { d_out: 2.0 * (d.base_radius - d.shell_thickness - CLEARANCE_M), d_in: 2.0 * (d.base_radius - d.shell_thickness - CLEARANCE_M - 0.006), h: 0.006 }, [0.0, 0.0, ring_z]), vec![], Role::Inside, &[], "LED strip on a 6 mm ring under the dome edge [D]"));
    // The charging contacts: two spring contacts in a boss on the shell's rear, above the bumper band.
    v.extend(crate::charge::contact_parts(d));
    v
}

/// Suspension part ids per side (left, right): carrier, arm beam, pivot bracket, spring.
pub const SUSPENSION_IDS: [[&str; 4]; 2] = [["carrier_l", "arm_l", "pivot_l", "spring_l"], ["carrier_r", "arm_r", "pivot_r", "spring_r"]];
/// The brake and the gearmotor bolt to the carrier, the beam to the carrier, the beam runs between the pivot's lugs.
const CARRIER_NESTS: [[&str; 3]; 2] = [["brake_l", "motor_l", "arm_l"], ["brake_r", "motor_r", "arm_r"]];
const ARM_NESTS: [[&str; 2]; 2] = [["carrier_l", "pivot_l"], ["carrier_r", "pivot_r"]];
const PIVOT_NESTS: [[&str; 1]; 2] = [["arm_l"], ["arm_r"]];

/// The parts with the drive on both sides at a wheel bump (m, + up; − is droop): the parts
/// riding on each arm (suspension::ARM_PARTS and the wheel) turned about the arm's pivot by
/// bump / pivot x, the springs at their length there. What the wells and stops must allow.
/// A drooped tyre reaches below the base's floor plane (it follows a floor lower than the
/// casters'): that part of it is cut away, nothing inside the robot is down there.
pub fn parts_at_travel(d: &RobotDesign, neck: f64, bump: f64) -> Vec<LayoutPart> {
    let theta = bump / d.arm_pivot_x;
    let mut v = parts(d, neck);
    let below_floor = Solid::at(Prim::Box([2.0, 2.0, 1.0]), [0.0, 0.0, -0.5]);
    for (side, sign) in [(0usize, 1.0), (1usize, -1.0)] {
        let pv = arm_pivot(d, sign);
        let riding: Vec<&str> = crate::suspension::ARM_PARTS[side].iter().copied().chain([crate::suspension::WHEEL_PARTS[side]]).collect();
        for part in v.iter_mut() {
            if riding.contains(&part.id) {
                let r = [part.solid.pos[0] - pv[0], part.solid.pos[1] - pv[1], part.solid.pos[2] - pv[2]];
                let q = rotate([0.0, theta, 0.0], r);
                part.solid.pos = [pv[0] + q[0], pv[1] + q[1], pv[2] + q[2]];
                part.solid.rpy[1] += theta;
                if part.id == crate::suspension::WHEEL_PARTS[side] {
                    part.cutouts.push(below_floor);
                }
            } else if part.id == SUSPENSION_IDS[side][3] {
                part.solid = spring_solid(d, sign, bump);
            }
        }
    }
    v
}

const CASTERS: [&str; 4] = ["caster_1", "caster_2", "caster_3", "caster_4"];
const CASTER_CUPS: [&str; 4] = ["caster_1_cup", "caster_2_cup", "caster_3_cup", "caster_4_cup"];
/// A caster ball sits in its own cup (they share volume by construction).
const CUP_OF: [[&str; 1]; 4] = [["caster_1_cup"], ["caster_2_cup"], ["caster_3_cup"], ["caster_4_cup"]];
const BALL_OF: [[&str; 1]; 4] = [["caster_1"], ["caster_2"], ["caster_3"], ["caster_4"]];

/// Height of the dome's outer surface at radius `r` from the centre.
pub fn dome_surface_z(d: &RobotDesign, r: f64) -> f64 {
    let rs = cap_sphere_radius(d.base_radius, d.dome_rise);
    let c = d.base_height - rs;
    c + (rs * rs - r * r).max(0.0).sqrt()
}

// ----- checks ----------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub id: String,
    pub text: String,
    pub parts: Vec<String>,
}

fn grid(lo: [f64; 3], hi: [f64; 3], step: f64, mut f: impl FnMut([f64; 3]) -> bool) {
    let n = |k: usize| (((hi[k] - lo[k]) / step).ceil() as usize).max(1);
    let (nx, ny, nz) = (n(0), n(1), n(2));
    for i in 0..=nx {
        for j in 0..=ny {
            for k in 0..=nz {
                let q = [
                    lo[0] + (hi[0] - lo[0]) * i as f64 / nx as f64,
                    lo[1] + (hi[1] - lo[1]) * j as f64 / ny as f64,
                    lo[2] + (hi[2] - lo[2]) * k as f64 / nz as f64,
                ];
                if !f(q) {
                    return;
                }
            }
        }
    }
}

/// Deepest extent (smallest side of the overlap's bounding box) of the volume
/// two parts share, or None.
pub fn overlap(a: &LayoutPart, b: &LayoutPart) -> Option<f64> {
    let (alo, ahi) = a.solid.aabb();
    let (blo, bhi) = b.solid.aabb();
    let lo = [alo[0].max(blo[0]), alo[1].max(blo[1]), alo[2].max(blo[2])];
    let hi = [ahi[0].min(bhi[0]), ahi[1].min(bhi[1]), ahi[2].min(bhi[2])];
    if (0..3).any(|k| hi[k] <= lo[k]) {
        return None;
    }
    let mut olo = [f64::INFINITY; 3];
    let mut ohi = [f64::NEG_INFINITY; 3];
    let mut any = false;
    grid(lo, hi, SAMPLE_M, |q| {
        if a.contains(q) && b.contains(q) {
            any = true;
            for k in 0..3 {
                olo[k] = olo[k].min(q[k]);
                ohi[k] = ohi[k].max(q[k]);
            }
        }
        true
    });
    any.then(|| (0..3).map(|k| ohi[k] - olo[k]).fold(f64::INFINITY, f64::min).max(SAMPLE_M))
}

/// Openings in the shell and the parts that pass through each: the neck
/// bore in the dome and the e-stop's panel hole.
pub fn pass_throughs(d: &RobotDesign) -> Vec<(Solid, &'static [&'static str])> {
    const NECK: &[&str] = &["neck_1", "neck_2", "neck_3", "neck_4", "neck_5", "neck_6", "neck_7", "neck_8"];
    const ESTOP: &[&str] = &["estop"];
    let wt = wall_top(d);
    let h = d.base_height - wt + 0.02;
    // The neck's bore runs from the dome up through the whole stroke (free air above the base).
    let hn = d.base_height + d.neck_max + 0.01 - wt;
    let ea = d.estop_angle_deg.to_radians();
    vec![
        (Solid::at(Prim::CylZ { d: 2.0 * (d.neck_radius + CLEARANCE_M), h: hn }, [0.0, 0.0, wt + hn / 2.0]), NECK),
        (Solid::at(Prim::CylZ { d: d.estop_body_diameter + 2.0 * CLEARANCE_M, h }, [d.estop_radius * ea.cos(), d.estop_radius * ea.sin(), wt + h / 2.0]), ESTOP),
    ]
}

/// Farthest a part reaches past the shell's inner surface (inside parts) or
/// its outer surface (wall-mounted parts), metres; None when it stays inside.
pub fn outside_shell(d: &RobotDesign, p: &LayoutPart) -> Option<f64> {
    if matches!(p.role, Role::Outside) {
        return None;
    }
    let holes: Vec<Solid> = pass_throughs(d).into_iter().filter(|(_, who)| who.contains(&p.id)).map(|(s, _)| s).collect();
    let (lo, hi) = p.solid.aabb();
    let mut worst: f64 = 0.0;
    grid(lo, hi, SAMPLE_M, |q| {
        if p.contains(q) && !holes.iter().any(|h| h.contains(q)) {
            let mut lim = shell_inner_radius(d, q[2]);
            if p.role == Role::Wall {
                lim += d.shell_thickness;
            }
            let r = q[0].hypot(q[1]);
            if q[2] > d.base_height || r > lim {
                worst = worst.max(if q[2] > d.base_height { q[2] - d.base_height } else { r - lim });
            }
        }
        true
    });
    (worst > 1e-9).then_some(worst)
}

/// Azimuths (degrees from +x, measured at the LiDAR, −180..180) at which a
/// part crosses the LiDAR's optical band between the LiDAR body and the shell.
pub fn band_azimuths(d: &RobotDesign, p: &LayoutPart) -> Vec<f64> {
    let band = lidar_band(d);
    let (lo, hi) = p.solid.aabb();
    if hi[2] < band[0] || lo[2] > band[1] {
        return vec![];
    }
    let lo = [lo[0], lo[1], lo[2].max(band[0])];
    let hi = [hi[0], hi[1], hi[2].min(band[1])];
    let mut az = Vec::new();
    let half = C1_SIDE_M / 2.0;
    grid(lo, hi, SAMPLE_M, |q| {
        let (dx, dy) = (q[0] - d.lidar_x, q[1]);
        if p.contains(q) && (dx.abs() > half || dy.abs() > half) {
            az.push(dy.atan2(dx).to_degrees());
        }
        true
    });
    az
}

/// The extensions the overlap check runs at: retracted, half, fully out.
pub fn check_extensions(d: &RobotDesign) -> [f64; 3] {
    [0.0, d.neck_max / 2.0, d.neck_max]
}

/// Every clearance problem in a part list (one neck extension).
pub fn findings_for(d: &RobotDesign, parts: &[LayoutPart], neck: f64) -> Vec<Finding> {
    let mut f = Vec::new();
    for p in parts {
        if let Some(w) = outside_shell(d, p) {
            f.push(Finding { id: format!("outside-shell-{}", p.id), text: format!("{} reaches {:.1} mm past the shell (neck {:.2} m).", p.label, w * 1000.0, neck), parts: vec![p.id.into(), "shell".into()] });
        }
    }
    let solid = |p: &LayoutPart| !matches!(p.role, Role::Outside) || p.id == "head";
    for i in 0..parts.len() {
        for j in i + 1..parts.len() {
            let (a, b) = (&parts[i], &parts[j]);
            if !solid(a) || !solid(b) || a.may_overlap(b) {
                continue;
            }
            if let Some(depth) = overlap(a, b) {
                f.push(Finding { id: format!("clash-{}-{}", a.id, b.id), text: format!("{} and {} overlap by {:.1} mm (neck {:.2} m).", a.label, b.label, depth * 1000.0, neck), parts: vec![a.id.into(), b.id.into()] });
            }
        }
    }
    // The LiDAR band: only the blind sector behind the neck may be crossed.
    let (centre, width) = lidar_blind_sector_deg(d);
    let half = width / 2.0;
    for p in parts.iter().filter(|p| p.id != "lidar" && !matches!(p.id, "dome" | "shell" | "skirt" | "bumper")) {
        let outside: Vec<f64> = band_azimuths(d, p)
            .into_iter()
            .filter(|a| {
                let off = (a - centre + 540.0).rem_euclid(360.0) - 180.0;
                off.abs() > half + 1e-6
            })
            .collect();
        if !outside.is_empty() {
            let (mn, mx) = outside.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &x| (a.min(x), b.max(x)));
            f.push(Finding { id: format!("lidar-band-{}", p.id), text: format!("{} crosses the LiDAR's optical band at {:.0}° to {:.0}° (outside the {:.1}° blind sector behind the neck).", p.label, mn, mx, width), parts: vec![p.id.into(), "lidar".into()] });
        }
    }
    // The window must open the whole band: the dome cut-out spans it.
    let band = lidar_band(d);
    if let Some(dome) = parts.iter().find(|p| p.id == "dome") {
        let open = dome.cutouts.iter().any(|c| {
            let (lo, hi) = c.aabb();
            lo[2] <= band[0] && hi[2] >= band[1]
        });
        if !open {
            f.push(Finding { id: "lidar-window".into(), text: format!("The dome has no window across the LiDAR band {:.0}-{:.0} mm.", band[0] * 1000.0, band[1] * 1000.0), parts: vec!["dome".into(), "lidar".into()] });
        }
    }
    if width > d.lidar_blind_max_deg {
        f.push(Finding { id: "lidar-blind".into(), text: format!("The LiDAR's blind sector is {:.1}°, more than the {:.0}° allowed [D].", width, d.lidar_blind_max_deg), parts: vec!["lidar".into(), "neck_1".into()] });
    }
    f
}

/// Every clearance problem of the design, at the three check extensions.
pub fn findings(d: &RobotDesign) -> Vec<Finding> {
    let mut f: Vec<Finding> = Vec::new();
    for e in check_extensions(d) {
        for x in findings_for(d, &parts(d, e), e) {
            if !f.iter().any(|y| y.id == x.id) {
                f.push(x);
            }
        }
    }
    // The drive at its stops: the wells, the decks and the neighbours must leave the arms their travel.
    for (bump, at) in [(d.wheel_bump_max, "bump"), (-d.wheel_droop_max, "droop")] {
        for mut x in findings_for(d, &parts_at_travel(d, 0.0, bump), 0.0) {
            if !f.iter().any(|y| y.id == x.id) {
                x.id = format!("{}-at-{at}", x.id);
                x.text = format!("{} (drive at full {at}, {:.0} mm)", x.text, bump.abs() * 1e3);
                f.push(x);
            }
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(id: &'static str, solid: Solid, role: Role) -> LayoutPart {
        LayoutPart { id, label: id, body: "base".into(), solid, cutouts: vec![], role, nests: &[], source: String::new() }
    }

    /// The cells and the BMS fit the bought enclosure (bopla-m226-v0), and a pack too wide is caught.
    #[test]
    fn the_cells_and_bms_fit_the_bought_enclosure() {
        assert!(pack_fit([0.060, 0.040, 0.008]).is_empty(), "{:?}", pack_fit([0.060, 0.040, 0.008]));
        assert!(!pack_fit([0.060, 0.072, 0.040]).is_empty());
        let d = RobotDesign::DEFAULT;
        let ps = parts(&d, 0.0);
        let (pack, bms) = (ps.iter().find(|p| p.id == "battery_a").unwrap(), ps.iter().find(|p| p.id == "bms_a").unwrap());
        let (plo, phi) = pack.solid.aabb();
        let (blo, bhi) = bms.solid.aabb();
        assert!((0..3).all(|i| blo[i] >= plo[i] && bhi[i] <= phi[i]), "the BMS is not inside its pack's enclosure");
        let ball = ps.iter().find(|p| p.id == "ballast").unwrap();
        assert!(overlap(ball, pack).is_none(), "ballast {:?} pack {:?}", ball.solid.aabb(), pack.solid.aabb());
    }

    /// The packs' glands fit: each insert's holes inside its 16 mm seat with a web between them and
    /// to its rim; the thread takes the 3.0 mm wall and the locknut; the two locknuts (across
    /// corners) sit inside the end wall's 36 mm flat between the corner pillars, inside the box's
    /// floor and lid, apart from each other, and clear of the cells and the BMS.
    #[test]
    fn the_pack_glands_fit_their_wall_and_box() {
        assert!(gland_takes_wall(PACK_WALL_M) && !gland_takes_wall(0.0035), "the 9 mm thread takes 3.0 mm + 6 mm, not 3.5 mm + 6 mm");
        for g in &PACK_GLANDS {
            let o = gland_hole_offsets(g.holes_m);
            for (i, (&h, a)) in g.holes_m.iter().zip(&o).enumerate() {
                assert!(a[0].hypot(a[1]) + h / 2.0 + PACK_GLAND_WEB_M <= PACK_GLAND_INSERT_M / 2.0 + 1e-9, "{}: hole {i} reaches the rim", g.insert);
                for (&h2, b) in g.holes_m.iter().zip(&o).skip(i + 1) {
                    assert!((a[0] - b[0]).hypot(a[1] - b[1]) >= (h + h2) / 2.0 + PACK_GLAND_WEB_M - 1e-9, "{}: holes too close", g.insert);
                }
            }
        }
        assert!(gland_hole_takes(0.0045, 0.0042) && gland_hole_takes(0.004, 0.0036) && !gland_hole_takes(0.004, 0.0042) && !gland_hole_takes(0.0045, 0.0034));
        let d = RobotDesign::DEFAULT;
        let ps = parts(&d, 0.0);
        let corners = PACK_GLAND_AF_M / (std::f64::consts::PI / 6.0).cos();
        for (pack, bms) in [("battery_a", "bms_a"), ("battery_b", "bms_b")] {
            let p = ps.iter().find(|x| x.id == pack).unwrap();
            let (lo, hi) = p.solid.aabb();
            let places = pack_gland_places(&p.solid);
            for (k, (_, c, n)) in places.iter().enumerate() {
                assert!((c[1] - p.solid.pos[1]).abs() + corners / 2.0 <= 0.036 / 2.0, "{pack}: a locknut wider than the wall's flat");
                assert!(c[2] - corners / 2.0 >= lo[2] + PACK_WALL_M && c[2] + corners / 2.0 <= hi[2] - 0.0025, "{pack}: a locknut past the floor or the lid");
                for (_, c2, _) in places.iter().skip(k + 1) {
                    assert!((c[2] - c2[2]).abs() >= corners, "{pack}: the locknuts overlap");
                }
                // The locknut's slab inside the wall stays clear of the cells and the BMS.
                let inner = c[0] - n[0] * PACK_WALL_M;
                let nut = Solid::at(Prim::Box([PACK_GLAND_NUT_M, corners, corners]), [inner - n[0] * PACK_GLAND_NUT_M / 2.0, c[1], c[2]]);
                let (nlo, nhi) = nut.aabb();
                for s in [pack_cells(&p.solid), ps.iter().find(|x| x.id == bms).unwrap().solid] {
                    let (slo, shi) = s.aabb();
                    assert!((0..3).any(|i| nhi[i] <= slo[i] || nlo[i] >= shi[i]), "{pack}: a locknut runs into the cells or the BMS");
                }
                // The gland hole is in the pack's record, through the wall at the gland.
                assert!(!p.contains(*c) && !p.contains(sub3(*c, mul3(*n, PACK_WALL_M / 2.0))), "{pack}: no hole through the wall at the gland");
            }
        }
    }

    fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }

    fn mul3(a: [f64; 3], s: f64) -> [f64; 3] {
        [a[0] * s, a[1] * s, a[2] * s]
    }

    /// The suspension's travel is checked: the spring's upper seat fits under the deck, the arm
    /// turns the wheel about its pivot, and a bump stop set past the deck is caught.
    #[test]
    fn the_drive_travel_is_checked_at_its_stops() {
        let d = RobotDesign::DEFAULT;
        let s = spring_solid(&d, 1.0, 0.0);
        let Prim::CylZ { h, .. } = s.prim else { unreachable!() };
        assert!(UPPER_DECK_Z_M - (s.pos[2] + h / 2.0) >= CLEARANCE_M, "upper seat {:.1} mm", (UPPER_DECK_Z_M - s.pos[2] - h / 2.0) * 1e3);
        let up = parts_at_travel(&d, 0.0, d.wheel_bump_max);
        let w = up.iter().find(|p| p.id == "wheel_l").unwrap().solid.pos;
        assert!((w[2] - d.wheel_radius - d.wheel_bump_max).abs() < 0.0005, "the axle rises by the bump: {w:?}");
        let big = RobotDesign { wheel_bump_max: 0.025, ..d };
        assert!(findings(&big).iter().any(|f| f.id.ends_with("-at-bump") && f.parts.contains(&"chassis".to_string())), "{:#?}", findings(&big));
    }

    #[test]
    fn the_design_has_no_clearance_problems() {
        let d = RobotDesign::DEFAULT;
        let f = findings(&d);
        assert!(f.is_empty(), "{:#?}", f);
    }

    /// Fault 1 (HW-VISUAL): the old 0.40 m square chassis plate reached
    /// 283 mm from the centre, past the 226 mm inner wall.
    #[test]
    fn old_square_chassis_plate_is_caught() {
        let d = RobotDesign::DEFAULT;
        let old = part("chassis", Solid::at(Prim::Box([0.40, 0.40, 0.008]), [0.0, 0.0, 0.15]), Role::Inside);
        let w = outside_shell(&d, &old).expect("caught");
        assert!(w > 0.05, "{w}");
    }

    /// Fault 2: the old drive motor (Ø60 × 100 at y 0.13) and battery pack
    /// A (150 × 70 × 60 at y 0.09) overlapped by 45 mm.
    #[test]
    fn old_motor_battery_overlap_is_caught() {
        let m = part("motor", Solid::at(Prim::CylY { d: 0.06, len: 0.10 }, [0.0, 0.13, 0.08]), Role::Inside);
        let b = part("battery", Solid::at(Prim::Box([0.15, 0.07, 0.06]), [0.0, 0.09, 0.09]), Role::Inside);
        let depth = overlap(&m, &b).expect("caught");
        assert!(depth > 0.02, "{depth}");
    }

    /// The bay is checked board by board: a board placed on another is caught.
    #[test]
    fn a_bay_board_on_another_is_caught() {
        let d = RobotDesign::DEFAULT;
        let mut ps = parts(&d, 0.0);
        let at = ps.iter().find(|p| p.id == "epos4_r").unwrap().solid.pos;
        ps.iter_mut().find(|p| p.id == "relay").unwrap().solid.pos = at;
        let f = findings_for(&d, &ps, 0.0);
        assert!(f.iter().any(|x| x.parts.contains(&"relay".to_string()) && x.parts.contains(&"epos4_r".to_string())), "{f:#?}");
    }

    /// The bay plate stands above the tallest level-A board: 30 mm would cut the EPOS4s (35 mm).
    #[test]
    fn a_bay_plate_on_short_standoffs_is_caught() {
        let d = RobotDesign { bay_standoff: 0.030, ..RobotDesign::DEFAULT };
        let f = findings_for(&d, &parts(&d, 0.0), 0.0);
        assert!(f.iter().any(|x| x.parts.contains(&"bay_plate".to_string()) && x.parts.iter().any(|p| p.starts_with("epos4_"))), "{f:#?}");
    }

    /// Fault 3: with the LiDAR at the base centre the neck stands in it.
    #[test]
    fn neck_over_a_centred_lidar_is_caught() {
        let d = RobotDesign { lidar_x: 0.0, ..RobotDesign::DEFAULT };
        let f = findings_for(&d, &parts(&d, d.neck_max / 2.0), d.neck_max / 2.0);
        assert!(f.iter().any(|x| x.id.starts_with("clash-") && x.parts.contains(&"lidar".to_string())), "{f:#?}");
    }

    /// Fault 4: the old head-cable riser (Ø10 mm bundle at 50 mm behind the
    /// LiDAR) blocked 11.4° outside any declared sector; a part in the band
    /// outside the blind sector is reported.
    #[test]
    fn a_riser_in_the_lidar_band_is_caught() {
        let d = RobotDesign::DEFAULT;
        let riser = part("riser", Solid::at(Prim::CylZ { d: 0.010, h: 0.2 }, [d.lidar_x + 0.05, 0.0, 0.25]), Role::Inside);
        let f = findings_for(&d, &[riser], 0.0);
        assert!(f.iter().any(|x| x.id == "lidar-band-riser"), "{f:#?}");
        // And the blind sector the neck itself causes is stated, and bounded.
        let (c, w) = lidar_blind_sector_deg(&d);
        assert_eq!(c, 180.0);
        assert!(w > 0.0 && w <= d.lidar_blind_max_deg, "{w}");
    }

    #[test]
    fn old_casters_and_wheels_outside_the_shell_are_caught() {
        let d = RobotDesign::DEFAULT;
        // Ø125 balls on the 0.20 m circle reached 262.5 mm.
        let ball = part("caster", Solid::at(Prim::Sphere { d: 0.125 }, [0.1732, 0.1, 0.0625]), Role::Inside);
        assert!(outside_shell(&d, &ball).is_some());
        // Ø160 × 35 wheels at ±0.20 m reached 231.7 mm.
        let wheel = part("wheel", Solid::at(Prim::CylY { d: 0.16, len: 0.035 }, [0.0, 0.20, 0.08]), Role::Inside);
        assert!(outside_shell(&d, &wheel).is_some());
    }

    #[test]
    fn shell_profile_is_continuous_and_inside_the_base() {
        let d = RobotDesign::DEFAULT;
        assert!((dome_surface_z(&d, d.base_radius) - wall_top(&d)).abs() < 1e-9);
        assert!((dome_surface_z(&d, 0.0) - d.base_height).abs() < 1e-9);
        assert!(shell_inner_radius(&d, 0.05) < shell_inner_radius(&d, 0.2));
        assert!(shell_inner_radius(&d, d.base_height + 0.01) == 0.0);
    }

    #[test]
    fn neck_telescope_covers_the_stroke_above_the_drivetrain() {
        let d = RobotDesign::DEFAULT;
        let (n, len, foot) = neck_tubes(&d);
        assert!(foot >= neck_foot_min(&d));
        assert!((n - 1) as f64 * (len - d.neck_overlap) >= d.neck_max - 1e-9);
        let out = neck_sections(&d, d.neck_max);
        assert!((out.last().unwrap().2 - (d.base_height + d.neck_max)).abs() < 1e-9);
        // Retracted, every section is inside the base.
        assert!(neck_sections(&d, 0.0).iter().all(|s| s.2 <= d.base_height + 1e-9));
    }

    #[test]
    fn rotated_box_contains_its_tilted_corner() {
        let s = Solid { prim: Prim::Box([0.02, 0.02, 0.02]), pos: [0.0; 3], rpy: [0.0, 0.3, 0.2] };
        let c = rotate(s.rpy, [0.0099, 0.0099, 0.0099]);
        assert!(s.contains(c));
        assert!(!s.contains(rotate(s.rpy, [0.0101, 0.0, 0.0])));
    }
}

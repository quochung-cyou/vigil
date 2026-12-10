//! Charging contacts (SIM-PHYS, CHARGE): the robot's two spring contacts, the
//! dock face they meet, the docking pose that follows from both, and the
//! approach that brings them together.
//!
//! **The robot backs onto its dock [D].** Docked, it faces the room: the head
//! camera, the head radar, the mics and the D435 watch the bed and the room on
//! night watch, and it leaves the dock driving forward, the way its D435 and
//! its front cliff spots face. Nose-in would point all of them at the
//! wall. Neither way lets a sensor see the dock in the last stretch: the dock
//! (0.135 m) is under the LiDAR plane (0.30 m), and the D435, nose-in, would
//! see the dock's top only from 0.66 m away (`RobotDesign::depth_visible_from`,
//! test `nose_in_the_d435_loses_the_dock`), so the last
//! approach is on the map pose (LiDAR on the wall behind the dock, outside the
//! neck's rear blind sector) and the contacts' own closure.
//!
//! **Contacts.** Two spring-loaded contacts, one per pole, stacked on the
//! robot's rear centre line in a printed boss on the shell wall above the
//! bumper band. The contact is specified by what the charging needs of it [D]
//! (current, travel, force, life; below); the part chosen is the Preci-Dip
//! 90738-AS (index id `precidip-90738-as`, its public product page: rated
//! 12 A), to be checked against the rest on a public datasheet. Above the band,
//! because nothing rigid may sit in the band's 15 mm crumple zone (layout.rs
//! recesses the skirt by it) and a 3.1 mm piston cannot reach from behind it to
//! past the band; stacked on the centre line, because two contacts side by side
//! on a flat face move apart in depth by 2·y·sin(yaw) when the robot is turned
//! (at ±60 mm and 8°, 16.7 mm: far more than the travel the contacts need),
//! while stacked ones move together.
//!
//! **Dock.** The dock this needs [D]: two horizontal contact strips on a lip
//! that overhangs the bumper band, so the band passes under it and never meets
//! the dock. Its numbers are here because everything that draws or places the
//! dock is built from them (`dock_blocks`): the dock scene (`mjcf::write_dock`),
//! the docking pose, the scene asset (tools/scene/parametric.py `robot_dock`
//! reads hardware/robot/dock.json, `dock_json`) and the apartment's dock item
//! (vigil-world apartment.rs).
//!
//! Dock frame: u outward from the wall face the dock stands against, v to the
//! left looking out, z up; origin on the floor at the wall face, on the dock's
//! centre line.
//!
//! Every number is a design decision [D] unless its comment names a datasheet
//! or a computation [P].

use crate::battery::BATTERY;
use crate::design::RobotDesign;
use crate::layout::{LayoutPart, Prim, Role, Solid};
use crate::power;

// ----- The contact: what the charging needs of it [D], and the part chosen -----
//
// The part is the Preci-Dip 90738-AS (index id `precidip-90738-as`: its public product page),
// which states its rating, 12 A, and none of its travel, forces, life or size. The contact the
// design places, models and checks is the one the charging needs [D]: each number below follows
// from the charging spec (the dock's current, the approach's stop, the commissioned docking pose,
// the holding brakes, the dockings a day); the part is to be checked against them on a public
// datasheet (docs `OPEN`, "Charging contacts").

/// The part's rating: "Rated Current 12 Amps" (precidip-90738-as, product page). The need is
/// the dock's rating at its voltage (`contact_current_max_a`).
pub const PIN_RATED_A: f64 = 12.0;
/// The piston's protrusion beyond the boss face, free [D]: the compression the contacts must work
/// to (`required_compression_m`) and the rigid parts' margin (`RIGID_CLEAR_MIN_M`), up to the next
/// 0.1 mm (test `the_contact_requirements_follow_from_the_charging_spec`).
pub const PIN_PROTRUSION_M: f64 = 0.0031;
/// The boss face's standoff from the strips, docked square [D]: the commissioned docking pose's
/// (0.3281 m from the wall face: the plans' dock places, vigil-wing and vigil-nodes), so the
/// docking compression is the protrusion less it.
pub const BOSS_STANDOFF_M: f64 = 0.0021;
/// Spring model [D]: a preloaded piston, `PIN_PRELOAD_N` at free and `PIN_RATE_N_M`, inside the
/// force band the contact needs over its whole working compression.
pub const PIN_PRELOAD_N: f64 = 1.5;
pub const PIN_RATE_N_M: f64 = 1000.0;
/// The force band the contact needs [D]: at least 1 N from the touch on, so the piston presses its
/// strip when the contact sense reads it closed (a bench item); at most 5 N each, so the two
/// together stay under a quarter of what the holding brakes hold at the wheels (`brake_hold_n`).
pub const PIN_FORCE_MIN_N: f64 = 1.0;
pub const PIN_FORCE_MAX_N: f64 = 5.0;
/// The life the contact needs [D]: ten dockings a day for five years.
pub const PIN_CYCLES_REQUIRED: f64 = 10.0 * 365.0 * 5.0;
/// Its envelope, an allocation until the part's drawing is public [D]: a Ø3.5 mm body pressed into
/// a Ø3.5 mm hole through the boss, flush with the boss's inner end; the piston's tip Ø2 mm.
pub const PIN_HOLE_D_M: f64 = 0.0035;
pub const PIN_PISTON_D_M: f64 = 0.002;

/// The compression the contacts must work to, m [P]: the approach's deepest stop
/// (`stop_compression_m`) and one more control tick of creep, for the drive's lag under the springs.
pub fn required_compression_m(d: &RobotDesign) -> f64 {
    stop_compression_m(d)[1] + CREEP_M_S * CONTROL_PERIOD_S
}

/// The working compression, from the touch to where the boss face comes within the rigid
/// margin of the strip, m [P].
pub fn working_compression_m() -> [f64; 2] {
    [0.0, PIN_PROTRUSION_M - RIGID_CLEAR_MIN_M]
}

/// The docking compression, square on the commissioned docking pose, m [P].
pub fn docking_compression_m() -> f64 {
    PIN_PROTRUSION_M - BOSS_STANDOFF_M
}

/// The spring's rate, N/m (the model's).
pub fn pin_rate_n_m() -> f64 {
    PIN_RATE_N_M
}

/// Spring force at a compression from free, N (the model's): the preload plus the rate.
pub fn pin_force_n(c_m: f64) -> f64 {
    PIN_PRELOAD_N + PIN_RATE_N_M * c_m
}

/// How far the piston stands beyond the boss face when free, m.
pub fn piston_free_m() -> f64 {
    PIN_PROTRUSION_M
}

/// What the two holding brakes hold at the wheels, N [P]: each brake's torque at its wheel's radius.
pub fn brake_hold_n(d: &RobotDesign) -> f64 {
    2.0 * d.brake_torque_nm / d.wheel_radius
}

// ----- On the robot -------------------------------------------------------------

/// Layout ids of the two contacts, (−) then (+), and of their boss.
pub const PIN_IDS: [&str; 2] = ["charge_pin_minus", "charge_pin_plus"];
pub const BOSS_ID: &str = "charge_boss";

/// Contact axis heights above the floor [D]: (−) lower, (+) upper; both on the
/// rear centre line (y = 0), the axis along −x. 10 mm above the band's top
/// (`RobotDesign::bumper_z1`), 15 mm apart.
pub const PIN_Z_M: [f64; 2] = [0.110, 0.125];
/// The boss the contacts are pressed into [D]: printed ASA, its face 2 mm
/// proud of the shell so the pistons reach the dock at the yaw tolerance
/// before the shell does; 6 mm wide (the Ø3.5 mm contact allocation and two
/// 1.25 mm walls), from 0.104 to 0.131 m up; reaching in to `BOSS_INNER_R_M`
/// (the contacts' ends and their wires inside the shell).
pub const BOSS_FACE_R_M: f64 = 0.232;
pub const BOSS_W_M: f64 = 0.006;
pub const BOSS_Z_M: [f64; 2] = [0.104, 0.131];
pub const BOSS_INNER_R_M: f64 = 0.2205;
/// Allocation for each contact's mass [D: Preci-Dip states none], kg.
pub const PIN_MASS_KG: f64 = 0.0005;

/// The free piston tip's distance from the robot's axis, m [P].
pub fn tip_free_r_m() -> f64 {
    BOSS_FACE_R_M + piston_free_m()
}

/// The printed boss's wall for the CAD builder: what is left beside each contact's hole in its 6 mm.
pub fn printed_wall_m(id: &str) -> Option<f64> {
    (id == BOSS_ID).then_some((BOSS_W_M - PIN_HOLE_D_M) / 2.0)
}

/// The boss and the two contacts as layout parts (robot frame, base body).
/// They stand out of the shell, so they are `Outside` parts; `findings`
/// checks the boss's inner end against the parts inside.
pub fn contact_parts(_d: &RobotDesign) -> Vec<LayoutPart> {
    let cyl_x = |d: f64, len: f64, pos: [f64; 3]| Solid { prim: Prim::CylZ { d, h: len }, pos, rpy: [0.0, std::f64::consts::FRAC_PI_2, 0.0] };
    let depth = BOSS_FACE_R_M - BOSS_INNER_R_M;
    let holes: Vec<Solid> = PIN_Z_M.iter().map(|&z| cyl_x(PIN_HOLE_D_M, depth + 0.002, [-(BOSS_FACE_R_M + BOSS_INNER_R_M) / 2.0, 0.0, z])).collect();
    let mut v = vec![LayoutPart {
        id: BOSS_ID,
        label: "Charging contact boss (printed ASA)",
        body: "base".into(),
        solid: Solid::at(Prim::Box([depth, BOSS_W_M, BOSS_Z_M[1] - BOSS_Z_M[0]]), [-(BOSS_FACE_R_M + BOSS_INNER_R_M) / 2.0, 0.0, (BOSS_Z_M[0] + BOSS_Z_M[1]) / 2.0]),
        cutouts: holes,
        role: Role::Outside,
        nests: &["charge_pin_minus", "charge_pin_plus", "shell"],
        source: "printed ASA [D]: 6 mm wide, face 2 mm proud of the shell; Ø3.5 mm holes, the contacts' allocation [D] until the part's drawing is public".into(),
    }];
    // From the free tip through the boss to its inner end (the allocation: the body fills the boss's depth).
    let overall = PIN_PROTRUSION_M + depth;
    for (k, (&id, &z)) in PIN_IDS.iter().zip(PIN_Z_M.iter()).enumerate() {
        v.push(LayoutPart {
            id,
            label: if k == 0 { "Charging contact (−), Preci-Dip 90738-AS" } else { "Charging contact (+), Preci-Dip 90738-AS" },
            body: "base".into(),
            solid: cyl_x(PIN_HOLE_D_M, overall, [-(tip_free_r_m() - overall / 2.0), 0.0, z]),
            cutouts: vec![],
            role: Role::Outside,
            nests: &["charge_boss"],
            source: format!("allocation [D]: Ø{:.1} mm × {:.1} mm, {:.1} mm proud of the boss face (charge.rs contact requirements); precidip-90738-as: rated 12 A", PIN_HOLE_D_M * 1e3, overall * 1e3, PIN_PROTRUSION_M * 1e3),
        });
    }
    v
}

// ----- The dock -------------------------------------------------------------------

/// Width along the wall [D] (the earlier scene asset's 0.5 m).
pub const DOCK_WIDTH_M: f64 = 0.50;
/// The housing's lower face (below the lip) from the wall: the earlier asset's
/// 0.08 m housing [D]; and the housing's height [D].
pub const DOCK_HOUSING_U_M: f64 = 0.080;
pub const DOCK_HEIGHT_M: f64 = 0.135;
/// The lip that carries the strips [D]: its face 13 mm out over the lower
/// face, from 3 mm above the band's top (0.10 m) to the top of the housing.
pub const DOCK_LIP_U_M: f64 = 0.093;
pub const DOCK_LIP_Z0_M: f64 = 0.103;
/// The two contact strips on the lip face [D]: gold over nickel on brass (to
/// mate the contacts' own plating), 1 mm proud, ±0.10 m along the dock;
/// (−) lower, (+) upper, each 9 mm tall around its contact's axis.
pub const STRIP_T_M: f64 = 0.001;
pub const STRIP_HALF_LEN_M: f64 = 0.10;
pub const STRIP_Z_M: [[f64; 2]; 2] = [[0.1055, 0.1145], [0.1205, 0.1295]];
/// The floor plate under the housing's front [D]: 12 mm (the earlier asset's), ending
/// 0.13 m from the wall, short of the rear caster balls at the yaw tolerance.
pub const DOCK_PLATE_U_M: f64 = 0.130;
pub const DOCK_PLATE_H_M: f64 = 0.012;
/// The dock's footprint depth (wall to the plate's front edge).
pub const DOCK_DEPTH_M: f64 = DOCK_PLATE_U_M;

/// The strips' contact surface from the wall, m.
pub fn strip_u_m() -> f64 {
    DOCK_LIP_U_M + STRIP_T_M
}

/// One block of the dock in the dock frame: its extent out from the wall face
/// (u), along the dock (v) and up (z), m; `strip` for a contact strip.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct DockBlock {
    pub id: &'static str,
    pub u: [f64; 2],
    pub v: [f64; 2],
    pub z: [f64; 2],
    pub strip: bool,
}

/// The dock as blocks, the one definition every drawing of it uses: the
/// housing below the lip (to `DOCK_HOUSING_U_M`), the lip that carries the
/// strips (to `DOCK_LIP_U_M`, from `DOCK_LIP_Z0_M` to the top), the floor
/// plate in front of the housing (to `DOCK_PLATE_U_M`, `DOCK_PLATE_H_M`
/// high), all the dock's width; and the two strips on the lip's face, (−)
/// then (+).
pub fn dock_blocks() -> [DockBlock; 5] {
    let half = DOCK_WIDTH_M / 2.0;
    let strip = |id, z| DockBlock { id, u: [DOCK_LIP_U_M, strip_u_m()], v: [-STRIP_HALF_LEN_M, STRIP_HALF_LEN_M], z, strip: true };
    [
        DockBlock { id: "housing", u: [0.0, DOCK_HOUSING_U_M], v: [-half, half], z: [0.0, DOCK_LIP_Z0_M], strip: false },
        DockBlock { id: "lip", u: [0.0, DOCK_LIP_U_M], v: [-half, half], z: [DOCK_LIP_Z0_M, DOCK_HEIGHT_M], strip: false },
        DockBlock { id: "plate", u: [DOCK_HOUSING_U_M, DOCK_PLATE_U_M], v: [-half, half], z: [0.0, DOCK_PLATE_H_M], strip: false },
        strip("strip_minus", STRIP_Z_M[0]),
        strip("strip_plus", STRIP_Z_M[1]),
    ]
}

/// The dock's blocks as hardware/robot/dock.json (`vigil_robot_files --out`;
/// `--check` and the gate compare it byte for byte), the input of the scene
/// asset (tools/scene/sources.json `robot_dock`). `sizeM` is [across, out
/// from the wall, up]: a layout item's and a scene asset's size order.
pub fn dock_json() -> String {
    let doc = serde_json::json!({
        "about": "The robot's charging dock (vigil-hw charge::dock_blocks): what tools/scene/parametric.py robot_dock builds the scene asset from.",
        "generator": "vigil_robot_files --out (code/crates/vigil-hw, charge::dock_json); --check compares byte for byte",
        "frame": "dock frame: u out from the wall face the dock stands against, v to the left looking out, z up; origin on the floor at the wall face, on the dock's centre line; metres",
        "sizeM": [DOCK_WIDTH_M, DOCK_DEPTH_M, DOCK_HEIGHT_M],
        "blocks": dock_blocks(),
    });
    serde_json::to_string_pretty(&doc).expect("the dock serialises") + "\n"
}

// ----- The docking pose ---------------------------------------------------------

/// Distance from the wall face to the robot's centre when its contacts are
/// compressed by `c_m` and its heading is `yaw` off the dock's outward axis
/// [P]: u = u_strip + (r_tip − c)·cos(yaw).
pub fn docked_u_m(c_m: f64, yaw: f64) -> f64 {
    strip_u_m() + (tip_free_r_m() - c_m) * yaw.cos()
}

/// The docking pose: the robot's centre and heading in the dock frame, square
/// to the dock with both contacts at the docking compression (1.0 mm) [P]:
/// u = (lip 0.093 + strip 0.001) + (boss face 0.232 + standoff 0.0021).
pub fn docking_pose_dock_frame() -> [f64; 3] {
    [docked_u_m(docking_compression_m(), 0.0), 0.0, 0.0]
}

/// The docking pose in a room for a dock standing against a wall at
/// `wall_face` (its centre line's foot on the wall face, m) and facing
/// `outward_yaw` (rad): the robot's (x, y, yaw), its heading the dock's outward
/// axis (it backs on).
pub fn docking_pose(wall_face: [f64; 2], outward_yaw: f64) -> [f64; 3] {
    let u = docking_pose_dock_frame()[0];
    [wall_face[0] + u * outward_yaw.cos(), wall_face[1] + u * outward_yaw.sin(), outward_yaw]
}

/// The docking pose at a floor plan's dock item (a `RobotDock`, in the plan's
/// frame), x, y and heading (not wrapped): the dock's back is its wall face,
/// its front (local -y, `seat_facing_rad`) the outward axis the robot backs on
/// along. The one item-to-pose rule: the simulator's apartment (vigil-world
/// `apartment::docking_pose`) and the commissioning's dock rule (vigil-nodes
/// commissioned.rs) both call it. The wall face is found in f32 from the
/// item's own fields, then `docking_pose` in f64.
pub fn docking_pose_of(dock: &vigil_contract::Furniture) -> [f32; 3] {
    let out = dock.seat_facing_rad();
    let back = [dock.position[0] - dock.size_m[1] / 2.0 * out.cos(), dock.position[1] - dock.size_m[1] / 2.0 * out.sin()];
    let [x, y, yaw] = docking_pose(back.map(f64::from), f64::from(out));
    [x as f32, y as f32, yaw as f32]
}

/// The apartment's dock (vigil-world apartment.rs "dock"): back against the
/// west wall's inner face, x = 0.06 m (the wall on x = 0, 0.12 m thick), its
/// centre line at y = 1.70 m, facing +x.
pub const APARTMENT_DOCK_WALL_FACE: [f64; 2] = [0.06, 1.70];
pub const APARTMENT_DOCK_OUTWARD_YAW: f64 = 0.0;

// ----- The approach (the mission's last stretch; vigil-robot must add it) ----------

/// Reverse creep speed for the last stretch onto the contacts [D], m/s.
pub const CREEP_M_S: f64 = 0.010;
/// The creep starts this far before the expected first touch [D]: more than
/// the dock tolerance, so a localisation error of up to `dock_tolerance_m`
/// still meets the dock at the creep.
pub const CREEP_FROM_M: f64 = 0.04;
/// The mission's control period, s: vigil-wing `WingConfig::control_dt` (0.05 s),
/// the tick the mission reads the robot's inputs at (a vigil-wing test holds the two equal).
pub const CONTROL_PERIOD_S: f64 = 0.05;
/// The navigator's arrival tolerance at a goal, m: vigil-nav
/// `PursuitConfig::default().goal_tolerance_m`, where the mission's `go_home`
/// stops. vigil-hw does not depend on vigil-nav, so a vigil-wing test holds the
/// two equal.
pub const NAV_GOAL_TOLERANCE_M: f64 = 0.06;
/// The mission stops at the fourth control tick that reads the contacts closed
/// [D]: 1.58-2.08 mm computed, inside the 2.6 mm working compression, because
/// the drive's lag under the springs and the robot's spring-back at the stop
/// took about 0.9 mm in MuJoCo (docs/results/dock_contacts.md: runs 1-3
/// stopped at the second, third and fourth tick).
pub const STOP_TICKS: u32 = 4;

/// Contact compression when the robot comes to rest [P]: the creep from the
/// touch to the stop command, (STOP_TICKS − 1)·T to STOP_TICKS·T after it, plus
/// the stop at the drive's acceleration limit (`RobotDesign::max_accel`).
pub fn stop_compression_m(d: &RobotDesign) -> [f64; 2] {
    let brake = CREEP_M_S * CREEP_M_S / (2.0 * d.max_accel);
    let t = CONTROL_PERIOD_S;
    [CREEP_M_S * t * (STOP_TICKS - 1) as f64 + brake, CREEP_M_S * t * STOP_TICKS as f64 + brake]
}

/// The nearest the robot's centre may stand to the wall face and still turn in
/// place clear of the dock, m [P]. At each height the robot's swept radius meets
/// the dock's front there:
/// - the free piston tips (0.2351 m) and the shell (0.23 m) meet the strips;
/// - the bumper band (0.24 m) meets the housing's lower face;
/// - a rear caster ball meets the plate's edge at the plate's height.
/// The tips set the bound, 0.094 + 0.2351 = 0.3291 m. To that it adds the
/// dock tolerance along the axis and `BAND_CLEAR_MIN_M`: 0.3621 m.
pub fn turn_clear_u_m(d: &RobotDesign) -> f64 {
    let r = d.caster_radius;
    let ball_reach = (r * r - (r - DOCK_PLATE_H_M).powi(2)).max(0.0).sqrt();
    let caster_r = d.caster_positions().iter().map(|p| p[0].hypot(p[1])).fold(0.0, f64::max) + ball_reach;
    let boss_corner = BOSS_FACE_R_M.hypot(BOSS_W_M / 2.0);
    let reach = [
        strip_u_m() + tip_free_r_m().max(boss_corner),
        strip_u_m() + d.base_radius,
        DOCK_HOUSING_U_M + d.bumper_radius,
        DOCK_PLATE_U_M + caster_r,
    ]
    .into_iter()
    .fold(0.0, f64::max);
    reach + d.dock_tolerance_m + BAND_CLEAR_MIN_M
}

/// The approach's length, m [P]: from the pre-dock point the mission's `go_home`
/// drives to, straight back along the dock's axis to the docking pose.
/// - The navigator stops within `NAV_GOAL_TOLERANCE_M` of the pre-dock point,
///   so up to that much of the length may already be gone along the axis.
/// - Up to that much lateral offset must come down to the dock's lateral
///   tolerance on the way. At the steepest heading the dock's yaw tolerance
///   allows, that takes (goal − dock_tolerance_m) / tan(dock_tolerance_deg).
/// - L = 0.06 + (0.06 − 0.03) / tan 8° = 0.273 m.
///
/// `CREEP_FROM_M` is its last stretch. Two checks (`findings`): the closest
/// arrival still turns in place clear of the dock (`turn_clear_u_m`), and the
/// creep fits.
///
/// No sensor bounds it. Backing on, the D435 faces away. The LiDAR sees the
/// wall behind the dock from at least u + 0.135 m, far over the C1's 0.05 m
/// minimum (slamtec-c1), and it never sees the dock, which is under its plane.
/// The steering that takes the offset out is the mission's, not yet written
/// (docs `OPEN`, "Docking approach").
pub fn approach_m(d: &RobotDesign) -> f64 {
    let (lat, yaw) = tolerance(d);
    NAV_GOAL_TOLERANCE_M + (NAV_GOAL_TOLERANCE_M - lat) / yaw.tan()
}

/// The pre-dock point in a room: the docking pose moved `approach_m` out along
/// the dock's axis, heading the same way (out of the dock) [P].
pub fn predock_pose(d: &RobotDesign, wall_face: [f64; 2], outward_yaw: f64) -> [f64; 3] {
    let [x, y, yaw] = docking_pose(wall_face, outward_yaw);
    let l = approach_m(d);
    [x + l * yaw.cos(), y + l * yaw.sin(), yaw]
}

/// The open list's placeholders this module fills (docs `open_items`).
pub fn open_placeholders(d: &RobotDesign) -> Vec<(&'static str, String)> {
    vec![("{DOCK_APPROACH_M}", format!("{:.3}", approach_m(d))), ("{DOCK_CREEP_FROM_M}", format!("{CREEP_FROM_M:.2}"))]
}

// ----- Sizing ---------------------------------------------------------------------

/// The dock supply's output voltage [D]: above the pack's 25.2 V top, so the
/// BQ25756 always bucks (its input range is 4.2-70 V, ti-bq25756); the supply
/// itself is not chosen yet (docs `OPEN`, "Dock supply").
pub const DOCK_SUPPLY_V: f64 = 36.0;

/// Current through each contact while charging at CC with the robot's docked
/// loads, A [P]: (docked loads + 2 strings × 4.2 A × 25.2 V / charger
/// efficiency) / dock voltage, the power budget's own dock figure.
pub fn contact_current_a(d: &RobotDesign) -> f64 {
    (power::totals(d).docked_w + BATTERY.dock_supply_w(0.5)) / DOCK_SUPPLY_V
}

/// The most the dock supply can put through them, A [P]: its rating at its voltage.
pub fn contact_current_max_a() -> f64 {
    BATTERY.dock_supply_rating_w / DOCK_SUPPLY_V
}

/// Each charger's input current limit, the BQ25756's IAC_DPM (REG0x06 bits 10:2: 400-20000 mA in
/// 50 mA steps with a 5 mΩ RAC_SNS; the lower of it and the ILIM_HIZ pin rules; ti-bq25756 p.40
/// Table 6-11) [D]. Set to the dock's rating shared by the two chargers at the dock's voltage, less
/// the widest input-current accuracy the datasheet states (±7 %, at 5 A, p.9; it states none for a
/// 5 mΩ sense, so that is the allowance [D], a bench item), down to the register's step. Docked and
/// awake, the robot's loads then come out of the charge current (the input regulation lowers it),
/// and the two chargers never draw more than the dock's rating.
pub const CHARGER_IAC_STEP_A: f64 = 0.05;
pub const CHARGER_IAC_ACCURACY: f64 = 0.07;

/// The input limit each charger is set to, A [P].
pub fn charger_input_limit_a() -> f64 {
    let most = BATTERY.dock_supply_rating_w / (2.0 * DOCK_SUPPLY_V * (1.0 + CHARGER_IAC_ACCURACY));
    (most / CHARGER_IAC_STEP_A + 1e-9).floor() * CHARGER_IAC_STEP_A
}

/// Its IAC_DPM code (REG0x06 bits 10:2, 50 mA a step).
pub fn charger_iac_dpm_code() -> u16 {
    (charger_input_limit_a() / CHARGER_IAC_STEP_A).round() as u16
}

/// What the two chargers can draw at most and at least through their limits, W [P].
pub fn charger_input_w() -> [f64; 2] {
    let i = charger_input_limit_a();
    [2.0 * i * (1.0 - CHARGER_IAC_ACCURACY) * DOCK_SUPPLY_V, 2.0 * i * (1.0 + CHARGER_IAC_ACCURACY) * DOCK_SUPPLY_V]
}

// ----- Checks ---------------------------------------------------------------------

/// Margins the geometry keeps [D]: the band from the dock, the boss and the
/// shell from the strips, each contact inside its strip (vertically and along
/// the dock), the caster balls short of the plate.
pub const BAND_CLEAR_MIN_M: f64 = 0.003;
pub const RIGID_CLEAR_MIN_M: f64 = 0.0005;
pub const STRIP_EDGE_MIN_M: f64 = 0.003;

/// The yaw and lateral offsets the contacts must take: the design's dock tolerance.
fn tolerance(d: &RobotDesign) -> (f64, f64) {
    (d.dock_tolerance_m, d.dock_tolerance_deg.to_radians())
}

/// Normal distance toward the dock of a robot-frame point (−a, y) on the robot's
/// rear when the robot is turned `yaw` (the worst side of ±y).
fn toward_dock(a: f64, y: f64, yaw: f64) -> f64 {
    a * yaw.cos() + y.abs() * yaw.sin().abs()
}

/// The band's clearance from the dock's lower face at a compression and yaw [P].
pub fn band_clearance_m(d: &RobotDesign, c_m: f64, yaw: f64) -> f64 {
    docked_u_m(c_m, yaw) - d.bumper_radius - DOCK_HOUSING_U_M
}

/// Clearance of the boss's face corners and of the shell from the strips at a
/// compression and yaw [P].
pub fn rigid_clearance_m(d: &RobotDesign, c_m: f64, yaw: f64) -> f64 {
    let tip = (tip_free_r_m() - c_m) * yaw.cos();
    let boss = toward_dock(BOSS_FACE_R_M, BOSS_W_M / 2.0, yaw);
    tip - boss.max(d.base_radius)
}

/// Each contact's tip along the dock (v) at the tolerance corner, m [P]: the
/// lateral offset plus the tip's swing r·sin(yaw), plus the tip's radius.
pub fn tip_reach_v_m(d: &RobotDesign) -> f64 {
    let (lat, yaw) = tolerance(d);
    lat + tip_free_r_m() * yaw.sin() + PIN_PISTON_D_M / 2.0
}

/// The nearest a rear caster ball comes to the plate's front edge, m [P]:
/// over the yaw tolerance, at the docked compressions, the ball's reach at the
/// plate's height (√(r² − (r − h)²)) short of its centre.
pub fn caster_plate_clearance_m(d: &RobotDesign) -> f64 {
    let (_, yaw) = tolerance(d);
    let r = d.caster_radius;
    let reach = (r * r - (r - DOCK_PLATE_H_M).powi(2)).max(0.0).sqrt();
    let mut worst = f64::INFINITY;
    for &th in &[-yaw, 0.0, yaw] {
        for c in working_compression_m() {
            let u = docked_u_m(c, th);
            for p in d.caster_positions() {
                // Rotate the caster's robot-frame position by the yaw; u grows along +x.
                let x = p[0] * th.cos() - p[1] * th.sin();
                worst = worst.min(u + x - reach - DOCK_PLATE_U_M);
            }
        }
    }
    worst
}

/// The checks the contact geometry and its sizing must pass: (id, text) for each failure.
pub fn findings(d: &RobotDesign) -> Vec<(String, String)> {
    let mut f = Vec::new();
    let mut need = |ok: bool, id: &str, text: String| {
        if !ok {
            f.push((id.to_string(), text));
        }
    };
    let (_, yaw) = tolerance(d);
    let [c_lo, c_hi] = working_compression_m();
    let [s_lo, s_hi] = stop_compression_m(d);
    need(s_lo >= c_lo && s_hi <= c_hi, "stop", format!("the stop leaves the contacts {:.2}-{:.2} mm compressed, outside the working compression {:.2}-{:.2} mm", s_lo * 1e3, s_hi * 1e3, c_lo * 1e3, c_hi * 1e3));
    // The contact the charging needs: its travel, its force band, the brakes' hold, the docking compression in its travel.
    let req = required_compression_m(d);
    need(c_hi >= req - 1e-12, "travel", format!("the contacts work to {:.2} mm, short of the {:.2} mm the approach's stop needs", c_hi * 1e3, req * 1e3));
    let (f_lo, f_hi) = (pin_force_n(c_lo), pin_force_n(c_hi));
    need(f_lo >= PIN_FORCE_MIN_N && f_hi <= PIN_FORCE_MAX_N, "force", format!("the contact presses {f_lo:.2}-{f_hi:.2} N over its travel, outside {PIN_FORCE_MIN_N:.1}-{PIN_FORCE_MAX_N:.1} N"));
    need(2.0 * PIN_FORCE_MAX_N <= brake_hold_n(d) / 4.0, "hold", format!("two contacts at {PIN_FORCE_MAX_N:.1} N are over a quarter of the brakes' {:.0} N hold", brake_hold_n(d)));
    let dc = docking_compression_m();
    need(dc > c_lo && dc < c_hi, "docking", format!("the docking compression {:.2} mm is outside the working compression", dc * 1e3));
    let i = contact_current_max_a();
    need(i <= PIN_RATED_A, "current", format!("the dock's {:.0} W at {DOCK_SUPPLY_V:.0} V is {i:.2} A, over the contact's {PIN_RATED_A:.0} A", BATTERY.dock_supply_rating_w));
    need(contact_current_a(d) <= i, "budget", format!("charging at CC draws {:.2} A, more than the dock's {i:.2} A", contact_current_a(d)));
    // The chargers' input limits keep an awake robot on the dock within the dock's rating.
    let [_, most] = charger_input_w();
    need(most <= BATTERY.dock_supply_rating_w + 1e-9, "dock-limit", format!("the chargers' input limits let them draw {most:.0} W, over the dock's {:.0} W", BATTERY.dock_supply_rating_w));
    let code = charger_iac_dpm_code();
    need((0x8..=0x190).contains(&code), "iac-dpm", format!("IAC_DPM code {code:#x} is outside the register's 0x8-0x190"));
    // The band never meets the dock, even at full working compression and the yaw tolerance.
    let band = band_clearance_m(d, c_hi, yaw);
    need(band >= BAND_CLEAR_MIN_M, "band", format!("at full working compression and {:.0}° the bumper band is {:.1} mm from the dock's lower face (≥ {:.0} mm)", d.dock_tolerance_deg, band * 1e3, BAND_CLEAR_MIN_M * 1e3));
    need(DOCK_LIP_Z0_M - d.bumper_z1 >= BAND_CLEAR_MIN_M - 1e-9, "lip", format!("the dock's lip starts {:.1} mm above the band (≥ {:.0} mm)", (DOCK_LIP_Z0_M - d.bumper_z1) * 1e3, BAND_CLEAR_MIN_M * 1e3));
    need(BOSS_Z_M[0] >= d.bumper_z1, "boss-band", "the boss reaches into the bumper band's height".into());
    // Only the pistons touch the dock: the boss and the shell stay off the strips at the stop.
    for &th in &[0.0, yaw] {
        let r = rigid_clearance_m(d, s_hi, th);
        need(r >= RIGID_CLEAR_MIN_M, "rigid", format!("at {:.0}° and the stop's {:.2} mm the boss or the shell is {:.2} mm from the strips", th.to_degrees(), s_hi * 1e3, r * 1e3));
    }
    // Each contact on its own strip: vertically, and along the dock at the tolerance corner.
    for (k, (&z, s)) in PIN_Z_M.iter().zip(STRIP_Z_M.iter()).enumerate() {
        let edge = (z - PIN_PISTON_D_M / 2.0 - s[0]).min(s[1] - z - PIN_PISTON_D_M / 2.0);
        need(edge >= STRIP_EDGE_MIN_M, "strip-z", format!("contact {k} sits {:.1} mm from its strip's edge (≥ {:.0} mm)", edge * 1e3, STRIP_EDGE_MIN_M * 1e3));
    }
    need(STRIP_Z_M[0][1] < STRIP_Z_M[1][0] && STRIP_Z_M[1][1] <= DOCK_HEIGHT_M && STRIP_Z_M[0][0] >= DOCK_LIP_Z0_M, "strips", "the strips overlap or leave the lip".into());
    let v = tip_reach_v_m(d);
    need(v <= STRIP_HALF_LEN_M - STRIP_EDGE_MIN_M, "strip-v", format!("at the tolerance corner a contact lands {:.1} mm along the dock, beyond its strip's ±{:.0} mm less {:.0} mm", v * 1e3, STRIP_HALF_LEN_M * 1e3, STRIP_EDGE_MIN_M * 1e3));
    // The approach: the closest arrival still turns clear of the dock, and the creep fits in it.
    let l = approach_m(d);
    let closest = docking_pose_dock_frame()[0] + l - NAV_GOAL_TOLERANCE_M;
    need(closest >= turn_clear_u_m(d), "turn", format!("arriving {:.0} mm short of the pre-dock point the robot turns {:.0} mm from the wall, inside the {:.0} mm it needs", NAV_GOAL_TOLERANCE_M * 1e3, closest * 1e3, turn_clear_u_m(d) * 1e3));
    need(l - NAV_GOAL_TOLERANCE_M >= CREEP_FROM_M, "creep", format!("the {:.0} mm approach leaves no room for the {:.0} mm creep", l * 1e3, CREEP_FROM_M * 1e3));
    let cp = caster_plate_clearance_m(d);
    need(cp > 0.0, "plate", format!("a rear caster ball meets the dock plate's front edge ({:.1} mm)", cp * 1e3));
    // Nothing but the boss and the contacts may stand in the boss's place inside the shell.
    for e in crate::layout::check_extensions(d) {
        let parts = crate::layout::parts(d, e);
        for c in parts.iter().filter(|p| p.id == BOSS_ID || PIN_IDS.contains(&p.id)) {
            for p in parts.iter().filter(|p| !matches!(p.role, Role::Outside) && !c.nests.contains(&p.id)) {
                if let Some(depth) = crate::layout::overlap(c, p) {
                    need(false, "clash", format!("{} and {} overlap by {:.1} mm (neck {e:.2} m)", c.label, p.label, depth * 1e3));
                }
            }
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datasheets;

    /// The contact the charging needs: its protrusion is the travel the approach's stop needs and
    /// the rigid margin, up to the next 0.1 mm; its docking compression keeps the commissioned
    /// docking pose; its force band holds over the whole travel and two contacts stay under a
    /// quarter of the brakes' hold; its life covers ten dockings a day for five years; the dock's
    /// current is under the part's public rating, the only number taken from the part.
    #[test]
    fn the_contact_requirements_follow_from_the_charging_spec() {
        let d = RobotDesign::default();
        let req = required_compression_m(&d);
        assert!((req - 0.002583).abs() < 1e-6, "{req}");
        let want = ((req + RIGID_CLEAR_MIN_M) / 1e-4 - 1e-9).ceil() * 1e-4;
        assert!((PIN_PROTRUSION_M - want).abs() < 1e-12, "{want}");
        assert!((docking_compression_m() - 0.001).abs() < 1e-12);
        let [lo, hi] = working_compression_m();
        assert!(lo == 0.0 && (hi - 0.0026).abs() < 1e-12 && hi >= req);
        assert!(pin_force_n(lo) >= PIN_FORCE_MIN_N && pin_force_n(hi) <= PIN_FORCE_MAX_N);
        assert!(2.0 * PIN_FORCE_MAX_N <= brake_hold_n(&d) / 4.0, "{}", brake_hold_n(&d));
        assert_eq!(PIN_CYCLES_REQUIRED, 18250.0);
        assert!(contact_current_max_a() < PIN_RATED_A);
        // The part's index entry is its public product page, which gives the rating and no drawing.
        let ds = datasheets::find("precidip-90738-as").expect("indexed");
        assert!(ds.file.is_some_and(|f| f.ends_with(".html")), "{:?}", ds.file);
        assert!(ds.numbers.iter().any(|n| n.value.contains("Rated Current 12 Amps")));
        assert!(ds.numbers.len() <= 2, "only the page's rating and description");
    }

    #[test]
    fn the_design_passes_its_contact_checks() {
        let d = RobotDesign::default();
        assert!(findings(&d).is_empty(), "{:?}", findings(&d));
    }

    #[test]
    fn the_docking_pose_follows_from_the_contacts_and_the_dock() {
        // u = 0.094 + (0.2351 − 0.0010) = 0.3281 m from the wall face, square on.
        let p = docking_pose_dock_frame();
        assert!((p[0] - 0.3281).abs() < 1e-9, "{p:?}");
        let a = docking_pose(APARTMENT_DOCK_WALL_FACE, APARTMENT_DOCK_OUTWARD_YAW);
        assert!((a[0] - 0.3881).abs() < 1e-9 && (a[1] - 1.70).abs() < 1e-9 && a[2] == 0.0, "{a:?}");
        // A dock facing the other way puts the robot as far out the other way, heading back.
        let b = docking_pose([1.0, 0.5], std::f64::consts::PI);
        assert!((b[0] - (1.0 - 0.3281)).abs() < 1e-9 && (b[1] - 0.5).abs() < 1e-9, "{b:?}");
    }

    /// A dock item's docking pose is the docking pose at its back face: its
    /// centre half its depth in from the wall, facing out along its front
    /// (local -y). The apartment's dock (centre 0.125, 1.70, yaw π/2) docks
    /// the robot at the apartment's pose; the same dock turned to face -x
    /// from a wall at x = 1.0 docks it as far out the other way, heading back.
    #[test]
    fn a_dock_items_docking_pose_is_the_docking_pose_at_its_back() {
        use std::f32::consts::{FRAC_PI_2, PI};
        let item = |position: [f32; 2], yaw_rad: f32| vigil_contract::Furniture {
            id: "dock".into(),
            kind: vigil_contract::FurnitureKind::RobotDock,
            position,
            yaw_rad,
            size_m: [DOCK_WIDTH_M as f32, DOCK_DEPTH_M as f32, DOCK_HEIGHT_M as f32],
            movable: false,
        };
        let half = DOCK_DEPTH_M as f32 / 2.0;
        let a = docking_pose_of(&item([APARTMENT_DOCK_WALL_FACE[0] as f32 + half, 1.70], FRAC_PI_2));
        let want = docking_pose(APARTMENT_DOCK_WALL_FACE, APARTMENT_DOCK_OUTWARD_YAW);
        assert!((a[0] as f64 - want[0]).abs() < 1e-6 && (a[1] as f64 - want[1]).abs() < 1e-6 && a[2] == 0.0, "{a:?} vs {want:?}");
        let b = docking_pose_of(&item([1.0 - half, 0.5], -FRAC_PI_2));
        let want = docking_pose([1.0, 0.5], std::f64::consts::PI);
        assert!((b[0] as f64 - want[0]).abs() < 1e-6 && (b[1] as f64 - want[1]).abs() < 1e-6, "{b:?} vs {want:?}");
        assert!(((b[2] + PI).abs()).min((b[2] - PI).abs()) < 1e-6, "heading back: {}", b[2]);
    }

    /// The blocks are the dock's constants: they fill its footprint and height
    /// and no more, share no volume, the strips stand on the lip's face and
    /// the plate on the floor from the housing's lower face; the export
    /// carries them unchanged.
    #[test]
    fn the_dock_blocks_are_its_constants_and_the_export_carries_them() {
        let b = dock_blocks();
        let axes = |x: &DockBlock| [x.u, x.v, x.z];
        let bounds = |k: usize| (b.iter().map(|x| axes(x)[k][0]).fold(f64::INFINITY, f64::min), b.iter().map(|x| axes(x)[k][1]).fold(f64::NEG_INFINITY, f64::max));
        assert_eq!(bounds(0), (0.0, DOCK_DEPTH_M));
        assert_eq!(bounds(1), (-DOCK_WIDTH_M / 2.0, DOCK_WIDTH_M / 2.0));
        assert_eq!(bounds(2), (0.0, DOCK_HEIGHT_M));
        for (i, a) in b.iter().enumerate() {
            for c in &b[i + 1..] {
                let apart = axes(a).iter().zip(axes(c)).any(|(p, q)| p[1] <= q[0] || q[1] <= p[0]);
                assert!(apart, "{} and {} overlap", a.id, c.id);
            }
        }
        let by = |id: &str| *b.iter().find(|x| x.id == id).unwrap_or_else(|| panic!("no block {id}"));
        let lip = by("lip");
        for s in b.iter().filter(|x| x.strip) {
            assert!(s.u == [lip.u[1], strip_u_m()] && s.z[0] >= lip.z[0] && s.z[1] <= lip.z[1], "{s:?}");
        }
        assert!(by("plate").u[0] == by("housing").u[1] && by("plate").z == [0.0, DOCK_PLATE_H_M]);
        let j: serde_json::Value = serde_json::from_str(&dock_json()).expect("JSON");
        let num = |v: &serde_json::Value| v.as_f64().expect("a number");
        assert_eq!(j["sizeM"].as_array().unwrap().iter().map(num).collect::<Vec<_>>(), vec![DOCK_WIDTH_M, DOCK_DEPTH_M, DOCK_HEIGHT_M]);
        let blocks = j["blocks"].as_array().expect("blocks");
        assert_eq!(blocks.len(), b.len());
        for (x, y) in b.iter().zip(blocks) {
            let pair = |k: &str| [num(&y[k][0]), num(&y[k][1])];
            assert!(y["id"] == x.id && y["strip"] == x.strip && pair("u") == x.u && pair("v") == x.v && pair("z") == x.z, "{y} is not {x:?}");
        }
    }

    #[test]
    fn the_approach_follows_from_the_navigator_and_the_dock_tolerance() {
        let d = RobotDesign::default();
        // L = 0.06 + (0.06 − 0.03) / tan 8° = 0.2735 m; the turn needs the centre ≥ 0.3291 + 0.03 + 0.003 m out.
        let l = approach_m(&d);
        assert!((l - (0.06 + 0.03 / 8f64.to_radians().tan())).abs() < 1e-12 && (l - 0.27346).abs() < 1e-5, "{l}");
        assert!((turn_clear_u_m(&d) - 0.3621).abs() < 1e-9, "{}", turn_clear_u_m(&d));
        let p = predock_pose(&d, APARTMENT_DOCK_WALL_FACE, APARTMENT_DOCK_OUTWARD_YAW);
        let a = docking_pose(APARTMENT_DOCK_WALL_FACE, APARTMENT_DOCK_OUTWARD_YAW);
        assert!((p[0] - a[0] - l).abs() < 1e-12 && p[1] == a[1] && p[2] == a[2], "{p:?}");
        // The open item reads the one number.
        let items = crate::docs::open_items(&d);
        let item = items.iter().find(|(i, _)| i == "Docking approach").expect("the item");
        assert!(item.1.contains(&format!("{:.3} m out on the dock's axis", l)) && !item.1.contains('{'), "{}", item.1);
    }

    #[test]
    fn the_stop_lands_inside_the_working_compression() {
        let d = RobotDesign::default();
        let [lo, hi] = stop_compression_m(&d);
        // (1.5, 2.0] mm of creep after the touch plus 0.083 mm to stop at 0.6 m/s², inside the 2.6 mm.
        assert!((lo - 0.001583).abs() < 1e-6 && (hi - 0.002083).abs() < 1e-6, "{lo} {hi}");
        assert!(hi < working_compression_m()[1]);
    }

    #[test]
    fn the_contacts_carry_the_charge_with_margin() {
        let d = RobotDesign::default();
        let i = contact_current_a(&d);
        // CC at 2 × 4.2 A into 25.2 V through 92 %, with the docked loads, at 36 V.
        assert!(i > 6.3 && i < 6.7, "{i}");
        assert!((contact_current_max_a() - 250.0 / 36.0).abs() < 1e-12);
        assert!(contact_current_max_a() / PIN_RATED_A < 0.6);
    }

    /// Docked and awake, the chargers' input limits keep the dock within its rating: 3.20 A each
    /// (IAC_DPM 0x40 with a 5 mΩ sense), 246.5 W at the limits' widest; at their narrowest the two
    /// still draw 214 W, the CC charge's 4.2 A a string near enough (about 3.9 A at the pack's top).
    #[test]
    fn the_chargers_input_limits_keep_the_dock_within_its_rating() {
        assert!((charger_input_limit_a() - 3.20).abs() < 1e-9, "{}", charger_input_limit_a());
        assert_eq!(charger_iac_dpm_code(), 0x40);
        let [least, most] = charger_input_w();
        assert!(most <= BATTERY.dock_supply_rating_w && (most - 246.528).abs() < 1e-3, "{most}");
        assert!(least > 214.0, "{least}");
        assert!(!crate::docs::open_items(&RobotDesign::default()).iter().any(|(i, _)| i == "Charging while awake"));
        let line = crate::docs::BOM.iter().find(|b| b.subsystem == "Battery").expect("the battery line");
        assert!(line.key_spec.contains(&format!("input limit {:.2} A each (IAC_DPM {:#04x}, 5 mΩ sense)", charger_input_limit_a(), charger_iac_dpm_code())), "{}", line.key_spec);
    }

    #[test]
    fn the_bom_line_quotes_the_computed_numbers() {
        let d = RobotDesign::default();
        let line = crate::docs::BOM.iter().find(|b| b.subsystem == "Charging contacts").expect("a BOM line");
        let [lo, hi] = stop_compression_m(&d);
        for want in [
            format!("carrying at most {:.2} A (the dock's {:.0} W at {DOCK_SUPPLY_V:.0} V)", contact_current_max_a(), BATTERY.dock_supply_rating_w),
            format!("stopped at {:.2}-{:.2} mm", lo * 1e3, hi * 1e3),
            format!("{PIN_RATED_A:.0} A per contact"),
            format!("travel 0-{:.1} mm from the touch at {:.1}-{:.1} N", working_compression_m()[1] * 1e3, PIN_FORCE_MIN_N, PIN_FORCE_MAX_N),
            format!("{:.1} mm proud of the boss face", PIN_PROTRUSION_M * 1e3),
            format!("≥ {:.0} dockings", PIN_CYCLES_REQUIRED),
            format!("(−) {:.0} mm and (+) {:.0} mm up", PIN_Z_M[0] * 1e3, PIN_Z_M[1] * 1e3),
        ] {
            assert!(line.key_spec.contains(&want) || line.prototype.contains(&want), "'{want}' not in the BOM line");
        }
        assert!(line.datasheets.contains(&"precidip-90738-as"));
    }

    #[test]
    fn nose_in_the_d435_loses_the_dock() {
        // Nose-in, the D435 sees the dock's top only from 0.66 m out; docked, the dock is 0.23-0.25 m away.
        let d = RobotDesign::default();
        let from = d.depth_visible_from(DOCK_HEIGHT_M);
        assert!((from - 0.658).abs() < 0.001, "{from}");
        assert!(from > docking_pose_dock_frame()[0] - DOCK_LIP_U_M);
        // And the dock is under the LiDAR plane.
        assert!(DOCK_HEIGHT_M < d.lidar_height);
    }

    #[test]
    fn side_by_side_contacts_could_not_take_the_yaw() {
        // The earlier asset's two pads at ±0.06 m: at 8° their contacts part in depth
        // by 2·0.06·sin 8° = 16.7 mm, past the 2.6 mm working compression.
        let d = RobotDesign::default();
        let part = 2.0 * 0.06 * d.dock_tolerance_deg.to_radians().sin();
        assert!(part > 0.016 && part > working_compression_m()[1]);
    }
}

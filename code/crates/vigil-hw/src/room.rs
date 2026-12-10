//! The room node as laid-out parts, with the checks its constraints need.
//!
//! The room node is a corner unit in the bedroom's south-east corner: a box
//! flush to both walls whose outer vertical edge is cut by a 45° chamfer,
//! the front face. The camera, its four IR LEDs and the amber mic-live LED
//! sit behind an IR-pass bezel on that face; the E-Call receiver stands
//! upright behind it with its antenna end down; the Pi 5 hangs on the east
//! wall under the ceiling; the mic array and the speaker look down through
//! the bottom face.
//!
//! Frame (as the website places the device): origin on the ceiling above the
//! ceiling camera's mount, world axes (x east, y north, z up). Installation
//! facts (DEVICES and the vitals commissioning) are in [`INSTALL`]; every
//! dimension names its source, and the ones the drawings do not give are [D].

use crate::layout::{overlap, LayoutPart, Prim, Role, Solid};
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI};

/// Where the room node is installed, world frame, metres.
#[derive(Clone, Copy, Debug)]
pub struct Install {
    /// The bedroom corner the unit sits in (east wall x, south wall y).
    pub corner_xy: [f64; 2],
    pub ceiling_z: f64,
    /// The ceiling camera's lens and its optical axis (the camera's sensor spec).
    pub camera_mount: [f64; 3],
    pub camera_axis: [f64; 3],
    /// The E-Call receiver's antenna feed (DEVICES' FDTD reach map used it).
    pub antenna: [f64; 3],
    /// Where the mic-live LED must be seen from (DEVICES' consent rule): the
    /// resident in bed (the commissioned chest point) and someone just inside
    /// the bedroom door (half a metre in from the door's centre, eye height) [D].
    pub bed_view: [f64; 3],
    pub door_view: [f64; 3],
}

pub const INSTALL: Install = Install {
    corner_xy: [4.5, 0.0],
    ceiling_z: 2.40,
    camera_mount: [4.38, 0.12, 2.36],
    camera_axis: [-0.62, 0.55, -0.56],
    antenna: [4.38, 0.12, 2.20],
    bed_view: [0.70, 2.75, 0.73],
    door_view: [4.00, 0.95, 1.60],
};

/// Half the LO T67F's viewing angle (2φ = 120° at 50 % intensity, osram-lo-t67f).
pub const LED_HALF_ANGLE_DEG: f64 = 60.0;
/// The IR LEDs' half angle (osram-sfh4715as: ±40° at half intensity), and
/// how far an LED's axis may stray from the camera axis [D].
pub const IR_HALF_ANGLE_DEG: f64 = 40.0;
pub const IR_AIM_MAX_DEG: f64 = 5.0;

// ----- the window pod: the camera and its IR ring look through windows
// square to the camera axis, not through the tilted bezel ----------------------

/// The camera's diagonal field (rpi-cm3-brief: Wide, 120° diagonal); its
/// edge reaches the camera window at half that.
pub const CAMERA_DIAG_FOV_DEG: f64 = 120.0;
/// Radius of the Wide lens's front aperture [D]: the drawing gives the
/// lens axis, not the barrel.
pub const LENS_R_M: f64 = 0.004;
/// Lens front to the windows' inner face [D].
pub const WINDOW_GAP_M: f64 = 0.002;
/// Black ASA baffle ring between the camera window and the IR window, and
/// the pod's wall [D].
pub const BAFFLE_WALL_M: f64 = 0.0015;
pub const POD_WALL_M: f64 = 0.0025;
/// How far a window's normal may stray from the axis it serves [D].
pub const WINDOW_AIM_MAX_DEG: f64 = 3.0;
/// The IR ring's radius about the camera axis [D]: 20 mm keeps the pod's
/// rim clear of the enclosure's top wall (a 30 mm ring reaches it).
pub const IR_RING_M: f64 = 0.020;
/// PMMA's refractive index at 850 nm: Sultanova, Kasarova and Nikolov
/// 2009 (sultanova2009), measured 1.484 at 833 nm and 1.483 at 879 nm,
/// linear between. ACRYPET's catalogue gives nD 1.49 only (at 589 nm).
pub const BEZEL_N_850: f64 = 1.484 - (850.0 - 833.0) / (879.0 - 833.0) * 0.001;
/// The SFH 4715AS package (osram-sfh4715as: 3.75 × 3.75 × 2.29 mm).
const IR_LED_M: [f64; 3] = [0.00229, 0.00375, 0.00375];

/// Camera window diameter: the lens aperture plus the field's spread to the
/// window's outer face, and a 0.5 mm edge.
pub fn cam_window_d() -> f64 {
    2.0 * (LENS_R_M + (WINDOW_GAP_M + BEZEL_M) * (CAMERA_DIAG_FOV_DEG / 2.0).to_radians().tan() + 0.0005)
}

/// IR window outer diameter: the ring, the package's half diagonal, the
/// LEDs' half-angle spread through the plate, and a 1 mm edge.
pub fn ir_window_d() -> f64 {
    let half_diag = (IR_LED_M[1] * IR_LED_M[1] + IR_LED_M[2] * IR_LED_M[2]).sqrt() / 2.0;
    2.0 * (IR_RING_M + half_diag + BEZEL_M * IR_HALF_ANGLE_DEG.to_radians().tan() + 0.001)
}

/// The device frame's origin in the world: the ceiling above the camera mount.
pub fn origin(i: &Install) -> [f64; 3] {
    [i.camera_mount[0], i.camera_mount[1], i.ceiling_z]
}

fn local(i: &Install, w: [f64; 3]) -> [f64; 3] {
    let o = origin(i);
    [w[0] - o[0], w[1] - o[1], w[2] - o[2]]
}

fn norm(v: [f64; 3]) -> [f64; 3] {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / n, v[1] / n, v[2] / n]
}

fn add(a: [f64; 3], b: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] + s * b[0], a[1] + s * b[1], a[2] + s * b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Outward normal of the chamfer face (into the room, along the corner's bisector).
pub const FACE_N: [f64; 3] = [-FRAC_1_SQRT_2, FRAC_1_SQRT_2, 0.0];
/// Horizontal direction along the chamfer face.
pub const FACE_T: [f64; 3] = [FRAC_1_SQRT_2, FRAC_1_SQRT_2, 0.0];
/// Yaw that turns a part's local +x onto [`FACE_N`].
pub const FACE_YAW: f64 = 3.0 * PI / 4.0;

/// Enclosure outer reach from the frame origin toward the room (west and north), [D]:
/// wide enough that the chamfer face clears the camera's 102° horizontal field.
pub const REACH_M: f64 = 0.060;
/// Enclosure height below the ceiling [D]: the receiver stands upright with its feed at z 2.20.
pub const HEIGHT_M: f64 = 0.230;
/// Wall thickness of the printed enclosure [D] (wipe-down ASA, printed on the QIDI Max4 like the robot shell).
pub const WALL_M: f64 = 0.0025;
/// Bezel: IR-pass PMMA, Mitsubishi Chemical ACRYPET VH colour PF076A, at the
/// 2 mm its datasheet curve is drawn for (mcc-acrypet p.9: near-infrared
/// filter colours, t = 2 mm, grade VH; trans limit 760 nm).
pub const BEZEL_M: f64 = 0.002;
pub const BEZEL_MATERIAL: &str = "ACRYPET VH PF076A (IR-pass PMMA)";
/// Its transmission at 850 nm (the SFH 4715AS's peak), 2 mm, read from the
/// mcc-acrypet p.9 curve (±0.01; flat 0.91 from 820 to 880 nm; < 0.01 at
/// 720 nm and below, so it looks dark). One pass: the LEDs' light crosses it
/// once going out, the scene's return once coming in.
pub const BEZEL_T_850: f64 = 0.915;
/// The chamfer face's distance from the camera mount along [`FACE_N`] [D]:
/// close, so the camera's tilted field leaves through the bezel before it
/// reaches the side walls, and far enough that the module's corners and the
/// LEDs fit behind the bezel.
pub const FACE_OFFSET_M: f64 = 0.012;
/// Free air in front of the Pi's Active Cooler (DEVICES: at least 10 mm) [D].
pub const COOLER_GAP_MIN_M: f64 = 0.010;
/// No metal within this distance of the antenna feed (DEVICES).
pub const ANTENNA_KEEPOUT_M: f64 = 0.035;
/// Speaker centre to nearest microphone (DEVICES: at least 60 mm) [D].
pub const SPEAKER_MIC_MIN_M: f64 = 0.060;

/// LAUNCHXL-CC1312R1 board (TI SWRR160 rev D design files, ODB++ profile), m.
pub const LAUNCHPAD_SIZE_M: [f64; 2] = [0.0585, 0.1198];
/// Antenna feed (A1 pad 1) from the board centre toward the antenna end (SWRR160 IPC-356), m.
pub const LAUNCHPAD_FEED_M: f64 = 0.0341;
/// Component envelope behind the board (BoosterPack headers) [D], m.
pub const LAUNCHPAD_DEPTH_M: f64 = 0.012;

fn part(id: &'static str, label: &'static str, solid: Solid, cutouts: Vec<Solid>, role: Role, source: &str) -> LayoutPart {
    LayoutPart { id, label, body: "device".into(), solid, cutouts, role, nests: &[], source: source.into() }
}

/// Whether a part is metal for the antenna keep-out.
pub fn is_metal(id: &str) -> bool {
    matches!(id, "pi5" | "cooler" | "speaker" | "mics")
}

/// The room node's parts in its device frame.
pub fn parts(i: &Install) -> Vec<LayoutPart> {
    parts_at(i, FACE_OFFSET_M)
}

/// The parts with the front face at `face` from the camera mount along [`FACE_N`].
pub fn parts_at(i: &Install, face: f64) -> Vec<LayoutPart> {
    let r = REACH_M;
    let wall_e = i.corner_xy[0] - origin(i)[0];
    let wall_s = i.corner_xy[1] - origin(i)[1];
    let (x0, x1, y0, y1) = (-r, wall_e, wall_s, r);
    let c = [(x0 + x1) / 2.0, (y0 + y1) / 2.0, -HEIGHT_M / 2.0];
    let size = [x1 - x0, y1 - y0, HEIGHT_M];
    // The chamfer: everything beyond the face plane (n·p > offset) is cut away.
    let big = 0.6;
    let chamfer = Solid { prim: Prim::Box([big, big, HEIGHT_M + 0.02]), pos: add([0.0, 0.0, c[2]], FACE_N, face + big / 2.0), rpy: [0.0, 0.0, FACE_YAW] };
    let cavity = Solid::at(Prim::Box([size[0] - 2.0 * WALL_M, size[1] - 2.0 * WALL_M, HEIGHT_M - 2.0 * WALL_M]), c);
    let mut v = vec![part("enclosure", "Room node enclosure (corner unit, chamfered front)", Solid::at(Prim::Box(size), c), vec![chamfer, cavity], Role::Outside, "corner box flush to both walls [D]; wall 2.5 mm ASA [D]")];
    // Bezel: an IR-pass plate across the whole chamfer face.
    let face_w = 2.0 * std::f64::consts::SQRT_2 * r - 2.0 * face;
    v.push(part("bezel", "IR-pass bezel (front face)", Solid { prim: Prim::Box([BEZEL_M, face_w, HEIGHT_M]), pos: add([0.0, 0.0, c[2]], FACE_N, face - BEZEL_M / 2.0), rpy: [0.0, 0.0, FACE_YAW] }, vec![], Role::Outside, "mcc-acrypet: ACRYPET VH PF076A IR-pass PMMA, 2 mm, across the chamfer face"));
    // Camera: lens at the mount, aimed along the sensor spec's axis.
    let a = norm(i.camera_axis);
    let mount = local(i, i.camera_mount);
    let pitch = a[2].acos();
    let yaw = a[1].atan2(a[0]);
    let cam = [0.025, 0.023862, 0.0124];
    v.push(part("camera", "Ceiling camera: Camera Module 3 Wide NoIR", Solid { prim: Prim::Box(cam), pos: add(mount, a, -cam[2] / 2.0), rpy: [0.0, pitch, yaw] }, vec![], Role::Inside, "rpi-cm3-mech: 25 × 23.862 mm board; 12.4 mm with the Wide lens"));
    // Where the axis meets the bezel's inner face: the IR ring and the mic LED sit there.
    let s = (face - BEZEL_M - dot(mount, FACE_N)) / dot(a, FACE_N);
    let window = add(mount, a, s);
    // The window pod. Through the tilted bezel the field's edge would meet
    // the PMMA at up to 81°, where Fresnel loss darkens the image's edges
    // and the plate becomes a flare source. So the camera and its IR ring
    // look through windows square to the camera axis: a camera window in
    // front of the lens, an IR window around it on the same plane, and a
    // black baffle ring between the two plates, so light trapped in one
    // never reaches the other. A short opaque tube (the pod) carries them
    // through a hole in the bezel; it ends at the windows' outer face and
    // reaches back until its whole rim is behind the bezel.
    let cam_rpy = [0.0, pitch, yaw];
    let cb = camera_basis(i);
    let s_out = WINDOW_GAP_M + BEZEL_M;
    let cam_d = cam_window_d();
    let baffle_d = cam_d + 2.0 * BAFFLE_WALL_M;
    let ir_d = ir_window_d();
    let pod_d = ir_d + 2.0 * POD_WALL_M;
    v.push(part("cam_window", "Camera window: ACRYPET VH PF076A, square to the camera axis", Solid { prim: Prim::CylZ { d: cam_d, h: BEZEL_M }, pos: add(mount, a, WINDOW_GAP_M + BEZEL_M / 2.0), rpy: cam_rpy }, vec![], Role::Outside, "mcc-acrypet: IR-pass PMMA disc, 2 mm; sized for the 120° diagonal field (rpi-cm3-brief) [D]"));
    v.push(part("baffle", "Baffle ring between the camera window and the IR window (black ASA)", Solid { prim: Prim::Band { d_out: baffle_d, d_in: cam_d, h: s_out }, pos: add(mount, a, s_out / 2.0), rpy: cam_rpy }, vec![], Role::Outside, "black ASA ring, lens front to the windows' outer face [D]"));
    v.push(part("ir_window", "IR window: ACRYPET VH PF076A ring around the camera window", Solid { prim: Prim::Band { d_out: ir_d, d_in: baffle_d, h: BEZEL_M }, pos: add(mount, a, WINDOW_GAP_M + BEZEL_M / 2.0), rpy: cam_rpy }, vec![], Role::Outside, "mcc-acrypet: IR-pass PMMA ring, 2 mm, square to the LEDs' axes [D]"));
    let sin_t = (1.0 - dot(a, FACE_N).powi(2)).sqrt();
    let s_back = (face - BEZEL_M - 0.001 - dot(mount, FACE_N) - pod_d / 2.0 * sin_t) / dot(a, FACE_N);
    let pod_len = s_out - s_back;
    v.push(part("pod", "Window pod: the camera and IR windows' tube through the bezel", Solid { prim: Prim::Band { d_out: pod_d, d_in: ir_d, h: pod_len }, pos: add(mount, a, (s_out + s_back) / 2.0), rpy: cam_rpy }, vec![], Role::Outside, "printed ASA tube [D]: ends at the windows, reaches back until its rim is behind the bezel"));
    // The bezel's hole for the pod (added after its other openings, so their names keep their order).
    let pod_hole = Solid { prim: Prim::CylZ { d: pod_d + 0.0005, h: 0.10 }, pos: add(mount, a, (s_out + s_back) / 2.0), rpy: cam_rpy };
    // The IR ring: four LEDs behind the IR window, each on a wedge seat so it
    // emits along the camera axis (the floor the camera sees is in its ±40°
    // cone), its front face on the window's inner face.
    let led = IR_LED_M;
    let led_rpy = [0.0, -a[2].asin(), a[1].atan2(a[0])];
    for k in 0..4 {
        let id: &'static str = ["irled_1", "irled_2", "irled_3", "irled_4"][k];
        let th = std::f64::consts::FRAC_PI_4 + std::f64::consts::FRAC_PI_2 * k as f64;
        let ring =[IR_RING_M * (th.cos() * cb.right[0] + th.sin() * cb.down[0]), IR_RING_M * (th.cos() * cb.right[1] + th.sin() * cb.down[1]), IR_RING_M * (th.cos() * cb.right[2] + th.sin() * cb.down[2])];
        let p = add(add(mount, a, WINDOW_GAP_M - led[0] / 2.0), ring, 1.0);
        v.push(part(id, "IR LED: SFH 4715AS on a wedge seat behind the IR window, aimed along the camera axis", Solid { prim: Prim::Box(led), pos: p, rpy: led_rpy }, vec![], Role::Inside, "osram-sfh4715as: 3.75 × 3.75 × 2.29 mm; aimed along the camera axis [D]"));
    }
    let mic_led = [0.0019, 0.0035, 0.0028];
    v.push(part("mic_led", "Mic-live LED: LO T67F amber, behind the bezel", Solid { prim: Prim::Box(mic_led), pos: add(add(window, [0.0, 0.0, 1.0], -0.050), FACE_N, -mic_led[0] / 2.0), rpy: [0.0, 0.0, FACE_YAW] }, vec![], Role::Inside, "PLCC-2 3.5 × 2.8 × 1.9 mm [D] (osram-lo-t67f for the optics)"));
    // E-Call receiver: upright behind the face, antenna end down, feed at the installed point.
    let feed = local(i, i.antenna);
    let centre = add(add(feed, [0.0, 0.0, 1.0], LAUNCHPAD_FEED_M), FACE_N, -LAUNCHPAD_DEPTH_M / 2.0 + 0.0008);
    v.push(part("receiver", "E-Call receiver: LAUNCHXL-CC1312R1 rev D with its TCXO (Y7) selected, antenna end down", Solid { prim: Prim::Box([LAUNCHPAD_DEPTH_M, LAUNCHPAD_SIZE_M[0], LAUNCHPAD_SIZE_M[1]]), pos: centre, rpy: [0.0, 0.0, FACE_YAW] }, vec![], Role::Inside, "ti-launchxl-cc1312r1: 58.50 × 119.80 mm board, feed 34.1 mm from the centre"));
    // Pi 5 on the east wall under the ceiling, component side into the box; Active Cooler on it.
    let pi = crate::boards::pi5().size_m;
    let pi_x = wall_e - WALL_M - 0.004 - pi[2] / 2.0;
    let pi_c = [pi_x, wall_s + WALL_M + 0.004 + pi[0] / 2.0, -WALL_M - 0.004 - pi[1] / 2.0];
    v.push(part("pi5", "Room node computer: Raspberry Pi 5 (on the east wall)", Solid { prim: Prim::Box(pi), pos: pi_c, rpy: [FRAC_PI_2, 0.0, -FRAC_PI_2] }, vec![], Role::Inside, "rpi5-mech: 85 × 56 mm; 17 mm with the USB and Ethernet stacks [D]"));
    let cooler = [0.012, 0.070, 0.050];
    v.push(part("cooler", "Raspberry Pi Active Cooler", Solid::at(Prim::Box(cooler), [pi_x - pi[2] / 2.0 - cooler[0] / 2.0, pi_c[1], pi_c[2]]), vec![], Role::Inside, "allocation: 70 × 50 × 12 mm over the SoC [D], drawing not indexed"));
    // Mic array flat at the bottom by the room corner, ports down; speaker beside it, facing down.
    let mics = [0.070, 0.070, 0.0133];
    let bottom = -HEIGHT_M + WALL_M;
    v.push(part("mics", "Mic array: ReSpeaker Mic Array v3.0, ports down", Solid::at(Prim::Box(mics), [wall_e - WALL_M - 0.006 - mics[0] / 2.0, wall_s + WALL_M + 0.006 + mics[1] / 2.0, bottom + mics[2] / 2.0]), vec![], Role::Inside, "seeed-respeaker-v3: 70 × 70 × 13.3 mm"));
    let spk = [0.040, 0.019];
    let spk_c = [-0.030, wall_s + WALL_M + 0.006 + spk[0] / 2.0, bottom + spk[1] / 2.0];
    v.push(part("speaker", "Speaker: PUI AS04008PR, facing down", Solid::at(Prim::CylZ { d: spk[0], h: spk[1] }, spk_c), vec![], Role::Inside, "pui-as04008pr: Ø40 × 19 mm"));
    // Openings [D sizes]: a clear window for the mic LED (the bezel passes IR only, so amber needs
    // its own), an exhaust strip in the face at the cooler's height, meshed ports under the mic
    // array and the speaker, an intake beside the array, and the cable entry from the wall.
    let led_at = add(add(window, [0.0, 0.0, 1.0], -0.050), FACE_N, BEZEL_M / 2.0);
    let through = 2.0 * WALL_M + 0.002;
    v[1].cutouts.push(Solid { prim: Prim::Box([BEZEL_M + 0.002, 0.008, 0.008]), pos: led_at, rpy: [0.0, 0.0, FACE_YAW] });
    v[1].cutouts.push(Solid { prim: Prim::Box([BEZEL_M + 0.002, 0.060, 0.008]), pos: add([0.0, 0.0, -0.010], FACE_N, face - BEZEL_M / 2.0), rpy: [0.0, 0.0, FACE_YAW] });
    v[1].cutouts.push(pod_hole);
    v.push(part("led_window", "Clear window for the mic-live LED", Solid { prim: Prim::Box([BEZEL_M, 0.008, 0.008]), pos: led_at, rpy: [0.0, 0.0, FACE_YAW] }, vec![], Role::Outside, "clear PC light window in the bezel [D]"));
    let zb = -HEIGHT_M + WALL_M / 2.0;
    let mics_c = v.iter().find(|p| p.id == "mics").unwrap().solid.pos;
    v[0].cutouts.push(Solid::at(Prim::CylZ { d: 0.050, h: through }, [mics_c[0], mics_c[1], zb]));
    v[0].cutouts.push(Solid::at(Prim::CylZ { d: 0.032, h: through }, [spk_c[0], spk_c[1], zb]));
    v[0].cutouts.push(Solid::at(Prim::Box([0.030, 0.010, through]), [0.0765, -0.030, zb]));
    v[0].cutouts.push(Solid::at(Prim::Box([through, 0.012, 0.012]), [wall_e - WALL_M / 2.0, -0.015, -0.030]));
    v
}

/// Points just in front of each opening's wall, where wall material would be
/// if the opening were missing: (name, point, owner part id).
fn openings(i: &Install, ps: &[LayoutPart]) -> Vec<(&'static str, [f64; 3], &'static str)> {
    let at = |id: &str| ps.iter().find(|p| p.id == id).map(|p| p.solid.pos);
    let zb = -HEIGHT_M + WALL_M / 2.0;
    let wall_e = i.corner_xy[0] - origin(i)[0];
    let face = ps.iter().find(|p| p.id == "bezel").map(|b| dot(b.solid.pos, FACE_N)).unwrap_or(FACE_OFFSET_M);
    let mut v = Vec::new();
    if let Some(m) = at("mics") {
        v.push(("mic port", [m[0], m[1], zb], "enclosure"));
    }
    if let Some(s) = at("speaker") {
        v.push(("speaker port", [s[0], s[1], zb], "enclosure"));
    }
    v.push(("intake vent", [0.0765, -0.030, zb], "enclosure"));
    v.push(("cable entry", [wall_e - WALL_M / 2.0, -0.015, -0.030], "enclosure"));
    v.push(("exhaust vent", add([0.0, 0.0, -0.010], FACE_N, face), "bezel"));
    if let Some(w) = at("led_window") {
        v.push(("mic LED window", w, "bezel"));
    }
    v
}

/// The speaker's centre (world) and facing, for DEVICES' room acoustics.
pub fn speaker_pose(i: &Install) -> ([f64; 3], [f64; 3]) {
    let p = parts(i).into_iter().find(|p| p.id == "speaker").unwrap().solid.pos;
    let o = origin(i);
    ([o[0] + p[0], o[1] + p[1], o[2] + p[2] - 0.0095], [0.0, 0.0, -1.0])
}

/// A problem the room node's checks found.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub id: String,
    pub text: String,
}

/// The corners of a part: a box's own (rotated) corners, otherwise its bounds' corners.
fn corners(s: &Solid) -> Vec<[f64; 3]> {
    let (h, rot) = match s.prim {
        Prim::Box(b) => ([b[0] / 2.0, b[1] / 2.0, b[2] / 2.0], true),
        _ => {
            let (lo, hi) = s.aabb();
            return [0, 1, 2, 3, 4, 5, 6, 7].iter().map(|k| [if k & 1 == 0 { lo[0] } else { hi[0] }, if k & 2 == 0 { lo[1] } else { hi[1] }, if k & 4 == 0 { lo[2] } else { hi[2] }]).collect();
        }
    };
    let mut v = Vec::new();
    for k in 0..8 {
        let l = [if k & 1 == 0 { -h[0] } else { h[0] }, if k & 2 == 0 { -h[1] } else { h[1] }, if k & 4 == 0 { -h[2] } else { h[2] }];
        let w = if rot { crate::layout::rotate(s.rpy, l) } else { l };
        v.push([s.pos[0] + w[0], s.pos[1] + w[1], s.pos[2] + w[2]]);
    }
    v
}

fn inside_enclosure(enc: &LayoutPart, p: &LayoutPart, face: f64, pod: Option<&Solid>) -> bool {
    // Every corner of the part lies in the enclosure's outer box and behind
    // the bezel, or inside the window pod's tube (which passes the bezel).
    let (elo, ehi) = enc.solid.aabb();
    corners(&p.solid).iter().all(|q| {
        (0..3).all(|k| q[k] >= elo[k] + WALL_M - 1e-9 && q[k] <= ehi[k] - WALL_M + 1e-9) && (dot(*q, FACE_N) <= face - BEZEL_M + 1e-9 || pod.is_some_and(|s| s.contains(*q)))
    })
}

/// The window pod's hollow: the tube's inside, where the LEDs and the
/// camera's front sit.
fn pod_hollow(ps: &[LayoutPart]) -> Option<Solid> {
    ps.iter().find(|p| p.id == "pod").and_then(|p| match p.solid.prim {
        Prim::Band { d_in, h, .. } => Some(Solid { prim: Prim::CylZ { d: d_in, h }, pos: p.solid.pos, rpy: p.solid.rpy }),
        _ => None,
    })
}

/// An optical window of the room node, for the renderer's Fresnel model
/// (GPU-RENDER's vigil-optics `bezel`): where it is (world), its normal out
/// of the device, its plate, the largest incidence the light it carries
/// meets, and its material at 850 nm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpticalWindow {
    pub id: &'static str,
    pub centre: [f64; 3],
    pub normal: [f64; 3],
    pub thickness_m: f64,
    /// Largest angle of incidence: the camera's half diagonal field for its
    /// window, the LEDs' half angle (plus any aim error) for the IR window.
    pub max_incidence_deg: f64,
    pub n_850: f64,
    /// Transmission at normal incidence at 850 nm (mcc-acrypet curve, which
    /// includes both surfaces' reflection).
    pub t_850_normal: f64,
    pub material: &'static str,
    pub source: &'static str,
}

/// The camera window and the IR window (both ACRYPET VH PF076A, 2 mm).
pub fn optical_windows(i: &Install) -> Vec<OpticalWindow> {
    let ps = parts(i);
    let o = origin(i);
    let a = norm(i.camera_axis);
    let world = |p: [f64; 3]| [o[0] + p[0], o[1] + p[1], o[2] + p[2]];
    let mut v = Vec::new();
    if let Some(w) = ps.iter().find(|p| p.id == "cam_window") {
        let n = window_normal(w);
        let aim = dot(n, a).clamp(-1.0, 1.0).acos().to_degrees();
        v.push(OpticalWindow { id: "cam_window", centre: world(w.solid.pos), normal: n, thickness_m: BEZEL_M, max_incidence_deg: CAMERA_DIAG_FOV_DEG / 2.0 + aim, n_850: BEZEL_N_850, t_850_normal: BEZEL_T_850, material: BEZEL_MATERIAL, source: "normal: room::parts; field: rpi-cm3-brief 120° diagonal; n: sultanova2009 (PMMA 1.484 at 833 nm, 1.483 at 879 nm); T: mcc-acrypet p.9" });
    }
    if let Some(w) = ps.iter().find(|p| p.id == "ir_window") {
        let n = window_normal(w);
        let aim = ps.iter().filter(|p| p.id.starts_with("irled")).map(|l| dot(n, ir_axis(l)).clamp(-1.0, 1.0).acos().to_degrees()).fold(0.0, f64::max);
        v.push(OpticalWindow { id: "ir_window", centre: world(w.solid.pos), normal: n, thickness_m: BEZEL_M, max_incidence_deg: IR_HALF_ANGLE_DEG + aim, n_850: BEZEL_N_850, t_850_normal: BEZEL_T_850, material: BEZEL_MATERIAL, source: "normal: room::parts; cone: osram-sfh4715as half angle 40°; n: sultanova2009; T: mcc-acrypet p.9" });
    }
    v
}

/// A disc or ring part's normal (its local z), out of the device.
pub fn window_normal(p: &LayoutPart) -> [f64; 3] {
    crate::layout::rotate(p.solid.rpy, [0.0, 0.0, 1.0])
}

/// The window pod's checks: the windows square to the axes they serve, the
/// camera's full field through its window, every LED behind the IR window,
/// the pod's parts clear of everything inside and of the enclosure's walls.
fn pod_findings(i: &Install, ps: &[LayoutPart]) -> Vec<Finding> {
    let mut f = Vec::new();
    let find = |id: &str| ps.iter().find(|p| p.id == id);
    let a = norm(i.camera_axis);
    let deg = |u: [f64; 3], v: [f64; 3]| dot(norm(u), norm(v)).clamp(-1.0, 1.0).acos().to_degrees();
    if let Some(w) = find("cam_window") {
        let off = deg(window_normal(w), a);
        if off > WINDOW_AIM_MAX_DEG {
            f.push(Finding { id: "window-aim-camera".into(), text: format!("the camera window's normal is {off:.1}° off the camera axis (more than {WINDOW_AIM_MAX_DEG:.0}°): the field's edge meets it at up to {:.0}°", off + CAMERA_DIAG_FOV_DEG / 2.0) });
        }
        // The field's edge leaves the lens aperture and must clear the window's edge.
        if let Prim::CylZ { d, .. } = w.solid.prim {
            let need = LENS_R_M + (WINDOW_GAP_M + BEZEL_M) * (CAMERA_DIAG_FOV_DEG / 2.0).to_radians().tan();
            if d / 2.0 < need {
                f.push(Finding { id: "window-field".into(), text: format!("the camera window is {:.1} mm across; the {CAMERA_DIAG_FOV_DEG:.0}° field needs {:.1} mm", d * 1e3, 2.0 * need * 1e3) });
            }
        }
    }
    if let Some(w) = find("ir_window") {
        let n = window_normal(w);
        for led in ps.iter().filter(|p| p.id.starts_with("irled")) {
            let ax = ir_axis(led);
            let off = deg(n, ax);
            if off > WINDOW_AIM_MAX_DEG {
                f.push(Finding { id: format!("window-aim-{}", led.id), text: format!("the IR window's normal is {off:.1}° off {}'s axis (more than {WINDOW_AIM_MAX_DEG:.0}°)", led.id) });
            }
            // Its light reaches the window where the window is.
            let t = dot(add(w.solid.pos, led.solid.pos, -1.0), n) / dot(ax, n);
            if !w.contains(add(led.solid.pos, ax, t)) {
                f.push(Finding { id: format!("ir-glow-{}", led.id), text: format!("{} does not shine through the IR window", led.id) });
            }
        }
    }
    // Clear of the parts inside and inside the enclosure's walls and top.
    let wall_e = i.corner_xy[0] - origin(i)[0];
    let wall_s = i.corner_xy[1] - origin(i)[1];
    for p in ps.iter().filter(|p| matches!(p.id, "pod" | "baffle" | "cam_window" | "ir_window")) {
        for q in ps.iter().filter(|q| q.role == Role::Inside) {
            if let Some(d) = overlap(p, q) {
                f.push(Finding { id: format!("clash-{}-{}", p.id, q.id), text: format!("{} and {} overlap by {:.1} mm", p.label, q.label, d * 1e3) });
            }
        }
        let (lo, hi) = p.solid.aabb();
        let mut worst_top = f64::NEG_INFINITY;
        let n = 24;
        for a_i in 0..=n {
            for b_i in 0..=n {
                for c_i in 0..=n {
                    let q = [lo[0] + (hi[0] - lo[0]) * a_i as f64 / n as f64, lo[1] + (hi[1] - lo[1]) * b_i as f64 / n as f64, lo[2] + (hi[2] - lo[2]) * c_i as f64 / n as f64];
                    if p.contains(q) {
                        worst_top = worst_top.max(q[2]);
                        if q[0] > wall_e - WALL_M || q[1] < wall_s + WALL_M {
                            f.push(Finding { id: format!("wall-{}", p.id), text: format!("{} reaches into the walls", p.label) });
                        }
                    }
                }
            }
        }
        if worst_top > -WALL_M - 0.001 {
            f.push(Finding { id: format!("top-{}", p.id), text: format!("{} reaches {:.1} mm from the ceiling, into the enclosure's top wall", p.label, -worst_top * 1e3) });
        }
    }
    f.sort_by(|x, y| x.id.cmp(&y.id));
    f.dedup_by(|x, y| x.id == y.id);
    f
}

/// Every check of the room node for an installation and a part list.
pub fn findings_for(i: &Install, ps: &[LayoutPart]) -> Vec<Finding> {
    let mut f = Vec::new();
    let enc = ps.iter().find(|p| p.id == "enclosure").expect("enclosure");
    // The front face where the bezel sits (the layout may move it).
    let face = ps.iter().find(|p| p.id == "bezel").map(|b| dot(b.solid.pos, FACE_N) + BEZEL_M / 2.0).unwrap_or(FACE_OFFSET_M);
    let inner: Vec<&LayoutPart> = ps.iter().filter(|p| p.role == Role::Inside).collect();
    let hollow = pod_hollow(ps);
    for p in &inner {
        if !inside_enclosure(enc, p, face, hollow.as_ref()) {
            f.push(Finding { id: format!("outside-{}", p.id), text: format!("{} reaches outside the enclosure or through the front face", p.label) });
        }
    }
    for (k, a) in inner.iter().enumerate() {
        for b in &inner[k + 1..] {
            if let Some(d) = overlap(a, b) {
                f.push(Finding { id: format!("clash-{}-{}", a.id, b.id), text: format!("{} and {} overlap by {:.1} mm", a.label, b.label, d * 1000.0) });
            }
        }
    }
    // The antenna keep-out: no metal part within 35 mm of the feed.
    let feed = local(i, i.antenna);
    for p in inner.iter().filter(|p| is_metal(p.id)) {
        let (lo, hi) = p.solid.aabb();
        let q = [feed[0].clamp(lo[0], hi[0]), feed[1].clamp(lo[1], hi[1]), feed[2].clamp(lo[2], hi[2])];
        let d = ((q[0] - feed[0]).powi(2) + (q[1] - feed[1]).powi(2) + (q[2] - feed[2]).powi(2)).sqrt();
        if d < ANTENNA_KEEPOUT_M {
            f.push(Finding { id: format!("keepout-{}", p.id), text: format!("{} is {:.0} mm from the receiver antenna (keep-out {:.0} mm)", p.label, d * 1000.0, ANTENNA_KEEPOUT_M * 1000.0) });
        }
    }
    // The camera's field leaves through the bezel only: sample rays over the field.
    let a = norm(i.camera_axis);
    let mount = local(i, i.camera_mount);
    let up = norm([-a[0] * a[2], -a[1] * a[2], 1.0 - a[2] * a[2]]);
    let side = [a[1] * up[2] - a[2] * up[1], a[2] * up[0] - a[0] * up[2], a[0] * up[1] - a[1] * up[0]];
    let (hh, hv) = (51.0_f64.to_radians(), 33.5_f64.to_radians());
    // The windows pass the light; the baffle and the pod must not cut the field.
    let blockers: Vec<&LayoutPart> = ps.iter().filter(|p| !matches!(p.id, "camera" | "bezel" | "enclosure" | "mic_led" | "cam_window" | "ir_window") && !p.id.starts_with("irled")).collect();
    'rays: for u in -4..=4 {
        for w in -4..=4 {
            let (th, tv) = (hh * u as f64 / 4.0, hv * w as f64 / 4.0);
            let d = norm(add(add(a, side, th.tan()), up, tv.tan()));
            let mut s = 0.002;
            while s < 0.25 {
                let q = add(mount, d, s);
                if dot(q, FACE_N) > face {
                    break; // out through the bezel
                }
                if enc.contains(q) || blockers.iter().any(|b| b.contains(q)) {
                    f.push(Finding { id: "camera-field".into(), text: format!("the camera's field is blocked at {:.0}°, {:.0}° from its axis", th.to_degrees(), tv.to_degrees()) });
                    break 'rays;
                }
                s += 0.002;
            }
        }
    }
    // Free air in front of the Active Cooler (toward −x, into the box).
    if let (Some(cool), true) = (ps.iter().find(|p| p.id == "cooler"), true) {
        let (lo, hi) = cool.solid.aabb();
        let gap = LayoutPart { id: "cooler_gap", label: "air in front of the cooler", body: "device".into(), solid: Solid::at(Prim::Box([COOLER_GAP_MIN_M, hi[1] - lo[1], hi[2] - lo[2]]), [lo[0] - COOLER_GAP_MIN_M / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0]), cutouts: vec![], role: Role::Inside, nests: &[], source: String::new() };
        for p in inner.iter().filter(|p| p.id != "cooler" && p.id != "pi5") {
            if overlap(&gap, p).is_some() {
                f.push(Finding { id: format!("cooler-air-{}", p.id), text: format!("{} sits in the 10 mm of free air the Active Cooler needs", p.label) });
            }
        }
    }
    // Speaker against the microphones (the array's ports are on a 32 mm radius about its centre [D]).
    if let (Some(spk), Some(mics)) = (ps.iter().find(|p| p.id == "speaker"), ps.iter().find(|p| p.id == "mics")) {
        let d = ((spk.solid.pos[0] - mics.solid.pos[0]).powi(2) + (spk.solid.pos[1] - mics.solid.pos[1]).powi(2)).sqrt() - 0.032;
        if d < SPEAKER_MIC_MIN_M {
            f.push(Finding { id: "speaker-mics".into(), text: format!("the speaker is {:.0} mm from the nearest microphone (at least {:.0} mm)", d * 1000.0, SPEAKER_MIC_MIN_M * 1000.0) });
        }
    }
    // Every opening is open where it should be.
    for (name, q, owner) in openings(i, ps) {
        if let Some(o) = ps.iter().find(|p| p.id == owner) {
            if o.contains(q) {
                f.push(Finding { id: format!("closed-{}", name.replace(' ', "-")), text: format!("the {name} is not open in the {}", o.label) });
            }
        }
    }
    // Light through the face: the amber LED through clear material, the IR LEDs behind IR-pass only.
    let bezel = ps.iter().find(|p| p.id == "bezel");
    let in_front = |p: [f64; 3]| add(p, FACE_N, face - BEZEL_M / 2.0 - dot(p, FACE_N));
    if let (Some(led), Some(bz)) = (ps.iter().find(|p| p.id == "mic_led"), bezel) {
        let q = in_front(led.solid.pos);
        let clear = ps.iter().any(|p| p.id == "led_window" && p.contains(q)) && !bz.contains(q);
        if !clear {
            f.push(Finding { id: "mic-led-hidden".into(), text: "the mic-live LED sits behind IR-pass material, which blocks its amber light".into() });
        }
        for (who, view) in [("the bed", i.bed_view), ("the door", i.door_view)] {
            let d = norm(add(local(i, view), led.solid.pos, -1.0));
            let off = dot(d, FACE_N).clamp(-1.0, 1.0).acos().to_degrees();
            if off > LED_HALF_ANGLE_DEG {
                f.push(Finding { id: format!("mic-led-unseen-{}", who.trim_start_matches("the ")), text: format!("the mic-live LED is {off:.0}° off its axis from {who} (half intensity at {LED_HALF_ANGLE_DEG:.0}°)") });
            }
        }
    }
    // The IR LEDs shine through the IR window (IR-pass), checked with the pod.
    f.extend(pod_findings(i, ps));
    // The IR ring lights what the camera sees: each LED's axis within
    // IR_AIM_MAX_DEG of the camera axis.
    let cam_axis = norm(i.camera_axis);
    for led in ps.iter().filter(|p| p.id.starts_with("irled")) {
        let off = dot(ir_axis(led), cam_axis).clamp(-1.0, 1.0).acos().to_degrees();
        if off > IR_AIM_MAX_DEG {
            f.push(Finding {
                id: format!("ir-aim-{}", led.id),
                text: format!("{} points {off:.1}° off the camera axis (more than {IR_AIM_MAX_DEG:.0}°; its intensity halves at {IR_HALF_ANGLE_DEG:.0}°): the floor the camera sees is lit mostly by reflection", led.id),
            });
        }
    }
    f
}

/// The ceiling camera's image frame in the world (x east, y north, z up):
/// optical axis, image right and image down, unit and right-handed
/// (right × down = axis). Image rows are level: right = axis × z
/// normalised (east for a camera looking straight down), down = axis ×
/// right, the rule vigil-optics' Fisheye renders with (test in vigil-world).
/// `heading_rad` is the axis's compass direction on the floor,
/// atan2(axis.y, axis.x) from east.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraBasis {
    pub axis: [f64; 3],
    pub right: [f64; 3],
    pub down: [f64; 3],
    pub heading_rad: f64,
}

pub fn camera_basis(i: &Install) -> CameraBasis {
    let axis = norm(i.camera_axis);
    let r = [axis[1], -axis[0], 0.0]; // axis × z
    let right = if (r[0] * r[0] + r[1] * r[1]).sqrt() < 1e-9 { [1.0, 0.0, 0.0] } else { norm(r) };
    let down = [axis[1] * right[2] - axis[2] * right[1], axis[2] * right[0] - axis[0] * right[2], axis[0] * right[1] - axis[1] * right[0]];
    CameraBasis { axis, right, down, heading_rad: axis[1].atan2(axis[0]) }
}

/// An IR LED's emission axis (the package's local x, out of its lens).
pub fn ir_axis(led: &LayoutPart) -> [f64; 3] {
    crate::layout::rotate(led.solid.rpy, [1.0, 0.0, 0.0])
}

pub fn findings(i: &Install) -> Vec<Finding> {
    findings_for(i, &parts(i))
}

// ----- the ceiling radar unit ------------------------------------------------

/// Ceiling radar housing [D]: a low cylinder on the ceiling, lens in its bottom face.
pub const RADAR_HOUSING_M: [f64; 2] = [0.070, 0.030];
/// XM125 module (Acconeer XM125 datasheet: 18.6 × 15 mm; thickness [D]).
pub const XM125_M: [f64; 3] = [0.0186, 0.015, 0.003];
/// Lens thickness [D] (its diameter is the vitals record's).
pub const LENS_THICKNESS_M: f64 = 0.006;

/// The ceiling radar unit's parts. Frame: origin on the ceiling above the
/// commissioned mount, world axes; `sensor_drop_m` is how far below the
/// ceiling the A121 sits (the published radar config's mount).
pub fn radar_parts(sensor_drop_m: f64) -> Vec<LayoutPart> {
    let [d, h] = RADAR_HOUSING_M;
    let lens_d = crate::devices::CEILING_RADAR.lens.diameter_m;
    let through = 2.0 * WALL_M + 0.002;
    let housing = part(
        "housing",
        "Ceiling radar housing",
        Solid::at(Prim::CylZ { d, h }, [0.0, 0.0, -h / 2.0]),
        vec![
            Solid::at(Prim::CylZ { d: d - 2.0 * WALL_M, h: h - 2.0 * WALL_M }, [0.0, 0.0, -h / 2.0]),
            Solid::at(Prim::CylZ { d: lens_d, h: through }, [0.0, 0.0, -h + WALL_M / 2.0]),
            Solid::at(Prim::CylZ { d: 0.008, h: through }, [0.015, 0.0, -WALL_M / 2.0]),
        ],
        Role::Outside,
        "ASA cylinder on the ceiling [D]; lens in the bottom face; cable through the ceiling",
    );
    let lens = part("lens", "Radar lens (20 mm)", Solid::at(Prim::CylZ { d: lens_d, h: LENS_THICKNESS_M }, [0.0, 0.0, -h + LENS_THICKNESS_M / 2.0]), vec![], Role::Outside, "diameter from vigil_hw::devices::CEILING_RADAR.lens (vitals coverage study); thickness [D]");
    // The XM125 with the A121 on the lens axis at the commissioned height (module face down).
    let xm = part("xm125", "Radar module: Acconeer XM125 (A121 + STM32L431)", Solid::at(Prim::Box(XM125_M), [0.0, 0.0, -sensor_drop_m + XM125_M[2] / 2.0]), vec![], Role::Inside, "acconeer-xm125: 18.6 × 15 mm; A121 on the lens axis [D]");
    // Carrier above it: two RS-485 transceivers (full duplex link) and the 3.3 V / 1.8 V regulators.
    let top = -sensor_drop_m + XM125_M[2] + 0.004;
    let carrier = part("carrier", "Radar carrier: THVD1451 × 2, TLV757P × 2", Solid::at(Prim::Box([0.040, 0.030, 0.0016]), [0.0, 0.0, top + 0.0008]), vec![], Role::Inside, "allocation: carrier 40 × 30 mm [D]");
    let chip = |id: &'static str, label: &'static str, s: [f64; 3], x: f64, y: f64, src: &str| part(id, label, Solid::at(Prim::Box(s), [x, y, top + 0.0016 + s[2] / 2.0]), vec![], Role::Inside, src);
    vec![
        housing,
        lens,
        xm,
        carrier,
        chip("rs485_tx", "RS-485 transceiver (data, flow control): THVD1451", [0.0049, 0.00391, 0.00175], -0.010, 0.006, "ti-thvd1451: SOIC-8 4.90 × 3.91 mm"),
        chip("rs485_rx", "RS-485 transceiver (data, flow control): THVD1451", [0.0049, 0.00391, 0.00175], -0.010, -0.006, "ti-thvd1451: SOIC-8 4.90 × 3.91 mm"),
        chip("ldo_33", "3.3 V regulator: TLV757P", [0.0029, 0.0028, 0.00145], 0.010, 0.006, "ti-tlv757p: SOT-23-5 2.9 × 2.8 mm"),
        chip("ldo_18", "1.8 V regulator: TLV757P", [0.0029, 0.0028, 0.00145], 0.010, -0.006, "ti-tlv757p: SOT-23-5 2.9 × 2.8 mm"),
    ]
}

/// The ceiling radar unit's checks: parts inside the housing and apart, the
/// lens the vitals record's size on the axis, the A121 on that axis at the
/// commissioned height.
pub fn radar_findings(ps: &[LayoutPart], sensor_drop_m: f64) -> Vec<Finding> {
    let mut f = Vec::new();
    let housing = ps.iter().find(|p| p.id == "housing").expect("housing");
    let cavity = housing.cutouts[0];
    let inner: Vec<&LayoutPart> = ps.iter().filter(|p| p.role == Role::Inside).collect();
    for p in &inner {
        if !corners(&p.solid).iter().all(|q| cavity.contains(*q)) {
            f.push(Finding { id: format!("radar-outside-{}", p.id), text: format!("{} reaches outside the radar housing", p.label) });
        }
    }
    for (k, a) in inner.iter().enumerate() {
        for b in &inner[k + 1..] {
            if let Some(d) = overlap(a, b) {
                f.push(Finding { id: format!("radar-clash-{}-{}", a.id, b.id), text: format!("{} and {} overlap by {:.1} mm", a.label, b.label, d * 1000.0) });
            }
        }
    }
    if let Some(l) = ps.iter().find(|p| p.id == "lens") {
        let want = crate::devices::CEILING_RADAR.lens.diameter_m;
        let ok = matches!(l.solid.prim, Prim::CylZ { d, .. } if (d - want).abs() < 1e-9) && l.solid.pos[0].hypot(l.solid.pos[1]) < 1e-6;
        if !ok {
            f.push(Finding { id: "radar-lens".into(), text: format!("the lens is not the {:.0} mm lens on the unit's axis", want * 1000.0) });
        }
    }
    if let Some(m) = ps.iter().find(|p| p.id == "xm125") {
        let face = m.solid.pos[2] - XM125_M[2] / 2.0;
        if m.solid.pos[0].hypot(m.solid.pos[1]) > 1e-6 || (face + sensor_drop_m).abs() > 1e-6 {
            f.push(Finding { id: "radar-sensor".into(), text: "the A121 is not on the lens axis at the commissioned height".into() });
        }
    }
    f
}

// ----- the room node's wiring ------------------------------------------------

use crate::docs::{Limit, Rate, Wire, WireNode};

pub const ROOM_NODES: &[WireNode] = &[
    WireNode { id: "power", label: "USB-C supply", part: "5 V / 5 A", kind: "power" },
    WireNode { id: "main", label: "Room node computer", part: "Raspberry Pi 5 8 GB on QNX 8.0", kind: "compute" },
    WireNode { id: "camera", label: "Ceiling camera", part: "Camera Module 3 Wide NoIR (IMX708)", kind: "sensor" },
    WireNode { id: "radar", label: "Ceiling radar unit", part: "Acconeer XM125 (Exploration Server firmware) + THVD1451 × 2", kind: "sensor" },
    WireNode { id: "receiver", label: "E-Call receiver", part: "TI LAUNCHXL-CC1312R1 rev D, TCXO selected", kind: "sensor" },
    WireNode { id: "mics", label: "Mic array", part: "Seeed ReSpeaker Mic Array v3.0", kind: "sensor" },
    WireNode { id: "speaker", label: "Speaker", part: "PUI AS04008PR (amplifier open)", kind: "actuator" },
    WireNode { id: "irled", label: "IR LEDs × 4", part: "ams OSRAM SFH 4715AS + strobe driver (open)", kind: "actuator" },
    WireNode { id: "mic_led", label: "Mic-live LED", part: "ams OSRAM LO T67F amber", kind: "actuator" },
];

const PL011: Limit = Limit { node: "main", max: 921_600.0, source: "arm-pl011: maximum 921600 bps in UART mode, §2.1 p.2-2" };

pub const ROOM_WIRES: &[Wire] = &[
    Wire { from: "power", to: "main", bus: "USB-C 5 V / 5 A", kind: "power", note: "the Pi 5 needs 5 V / 5 A; no PoE (DEVICES)", datasheets: &["rpi5-brief", "rpi-docs-power"], rate: None },
    Wire { from: "main", to: "radar", bus: "RP1 UART0 (GPIO14/15, RTS/CTS on GPIO16/17) 921600 baud, RS-485 full duplex", kind: "data", note: "devc-serpl011-rpi5 -E -b115200 -c48000000 -I16384 -f -u2 0x1f00030000,185 → /dev/ser2: opens at the Exploration Server's boot rate, the client raises it to 921600 (set_uart_baudrate); 16 KiB raw input buffer for two ceiling frames (RADAR_UART_IBUF_B); Acconeer Exploration Server protocol; frames checked by length and tick (vigil-radar)", datasheets: &["arm-pl011", "rpi-rp1", "ti-thvd1451", "acconeer-xm125", "qnx-rpi5-quickstart"], rate: Some(Rate { value: 921_600.0, unit: "bit/s", source: "[D] the PL011 ceiling; the module reports its own max_baudrate at run time", limits: &[PL011, Limit { node: "radar", max: 50e6, source: "ti-thvd1451: 50 Mbps signalling, p.1" }] }) },
    Wire { from: "main", to: "radar", bus: "5 V over the radar cable", kind: "power", note: "TLV757P 3.3 V and 1.8 V at the radar end", datasheets: &["ti-tlv757p", "acconeer-xm125"], rate: None },
    Wire { from: "receiver", to: "main", bus: "RP1 UART2 (GPIO4/5) 115200 8N1", kind: "data", note: "devc-serpl011-rpi5 → /dev/ser3; the LaunchPad's backchannel jumpers removed", datasheets: &["ti-cc1312r", "ti-launchxl-cc1312r1", "arm-pl011", "qnx-rpi5-quickstart"], rate: Some(Rate { value: 115_200.0, unit: "bit/s", source: "[D] DEVICES: 25-byte frames, a few per second", limits: &[Limit { node: "receiver", max: 3e6, source: "ti-cc1312r: UART rate 3 MBaud, §8.20.5.1" }, PL011] }) },
    Wire { from: "camera", to: "main", bus: "CSI-2, 2 lanes, 200 mm FPC", kind: "data", note: "QNX Sensor Framework camera driver (libimx708_external_camera.so)", datasheets: &["rpi-cm3-brief", "rpi-imx708-driver", "rpi5-brief", "rpi-camera-cable", "qnx-rpi5-quickstart"], rate: Some(Rate { value: 900e6, unit: "bit/s per lane", source: "rpi-imx708-driver: link frequency 450 MHz, DDR", limits: &[Limit { node: "main", max: 1.5e9, source: "rpi5-brief: four-lane 1.5 Gbps MIPI transceivers, p.1" }] }) },
    Wire { from: "mics", to: "main", bus: "USB 2.0", kind: "data", note: "USB Audio Class 1.0, 16 kHz", datasheets: &["seeed-respeaker-v3", "rpi-rp1"], rate: Some(Rate { value: 480e6, unit: "bit/s", source: "USB 2.0 high speed", limits: &[Limit { node: "main", max: 480e6, source: "rpi-rp1: Ch.5 p.62 two USB 2.0 HS/FS/LS bus instances" }] }) },
    Wire { from: "mics", to: "speaker", bus: "audio out to the speaker amplifier (open)", kind: "power", note: "the amplifier is an open item", datasheets: &["pui-as04008pr", "seeed-respeaker-v3"], rate: None },
    Wire { from: "main", to: "irled", bus: "GPIO strobe to the LED driver (open)", kind: "data", note: "a current pulse during each exposure", datasheets: &["osram-sfh4715as"], rate: None },
    Wire { from: "main", to: "mic_led", bus: "GPIO23 (MicIndicator) [D]", kind: "data", note: "lit only during an open call (DEVICES)", datasheets: &["osram-lo-t67f"], rate: None },
];

/// Every room wire's ends are room nodes, its documents indexed, its rate backed.
pub fn room_wiring_is_consistent() -> Result<(), String> {
    for w in ROOM_WIRES {
        for end in [w.from, w.to] {
            if !ROOM_NODES.iter().any(|n| n.id == end) {
                return Err(format!("room wire {} -> {}: unknown node {end}", w.from, w.to));
            }
        }
        for id in w.datasheets {
            if crate::datasheets::find(id).is_none() {
                return Err(format!("room wire {} -> {}: datasheet {id} is not indexed", w.from, w.to));
            }
        }
    }
    crate::docs::wire_rates_are_backed(ROOM_WIRES)
}

/// Load on the radar link: raw IQ (complex int16) with 8N1 framing, against the baud rate.
pub fn radar_link_load(points: u32, sweeps: u32, frame_hz: f64, baud: f64) -> f64 {
    (points * sweeps * 4) as f64 * frame_hz * 10.0 / baud
}

/// Raw input buffer of the radar UART's io-char driver, bytes (`-I16384`,
/// QNX-DRIVERS qnxdrv-1: rp1-uart.sh up uart0 --flow --ibuf 16384). io-char's
/// default 2048 B holds less than one ceiling frame, so one late read
/// would stop the link through RTS/CTS.
pub const RADAR_UART_IBUF_B: u32 = 16384;
/// Frames the input buffer must hold while the reader is late [D].
pub const RADAR_IBUF_FRAMES: u32 = 2;

/// IQ bytes of one radar frame (complex int16 per point and sweep).
pub fn radar_frame_bytes(points: u32, sweeps: u32) -> u32 {
    points * sweeps * 4
}

/// Supply current allocated at the radar end [D]: the XM125's datasheet gives
/// power only for its low-rate detector modes, not continuous IQ streaming.
pub const RADAR_SUPPLY_A: f64 = 0.15;
/// Radar cable run along the ceiling [D] (the node's corner to the commissioned mount).
pub const RADAR_CABLE_M: f64 = 6.3;
/// Copper resistance of one 24 AWG conductor [D], Ω/m.
pub const AWG24_OHM_M: f64 = 0.0842;
/// The 3.3 V regulator needs this much input (3.3 V plus the TLV757P's dropout at the load) [D].
pub const RADAR_VIN_MIN_V: f64 = 3.8;

/// Voltage at the radar end of the 5 V feed (out and back on one pair each).
pub fn radar_supply_v() -> f64 {
    5.0 - RADAR_SUPPLY_A * AWG24_OHM_M * 2.0 * RADAR_CABLE_M
}

/// The camera's ribbon from the module to the Pi's csi0 connector, routed with 30 % slack [D].
pub fn csi_ribbon_m(i: &Install) -> f64 {
    let ps = parts(i);
    let cam = ps.iter().find(|p| p.id == "camera").unwrap().solid;
    let pi = ps.iter().find(|p| p.id == "pi5").unwrap().solid;
    let csi = crate::boards::pi5().features.into_iter().find(|f| f.id == "csi0").unwrap().pos_m;
    let at = add(pi.pos, crate::layout::rotate(pi.rpy, csi), 1.0);
    let d = add(at, cam.pos, -1.0);
    1.3 * dot(d, d).sqrt()
}

/// The official Pi 5 camera cable length (rpi-camera-cable).
pub const CSI_CABLE_M: f64 = 0.200;

#[cfg(test)]
mod tests {
    use super::*;

    /// The Pi 5 hangs on the east wall with its PCB's back on the standoffs: its component side
    /// (board +z) faces west, into the box, and the Active Cooler is on that side.
    #[test]
    fn the_pi_faces_into_the_box_from_its_wall() {
        let ps = parts(&INSTALL);
        let pi = ps.iter().find(|p| p.id == "pi5").unwrap().solid;
        let up = crate::layout::rotate(pi.rpy, [0.0, 0.0, 1.0]);
        assert!(up[0] < -0.999, "component side {up:?}, not west (away from the east wall)");
        let cool = ps.iter().find(|p| p.id == "cooler").unwrap().solid;
        assert!(cool.pos[0] < pi.pos[0], "the cooler is not on the component side");
    }

    #[test]
    fn the_room_wiring_is_consistent() {
        room_wiring_is_consistent().unwrap();
    }

    /// The published radar config fits the link; 32 sweeps per frame would not.
    #[test]
    fn the_radar_link_carries_the_published_config() {
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let j: serde_json::Value = serde_json::from_slice(&std::fs::read(repo.join(crate::assembly::RADAR_CONFIG)).unwrap()).unwrap();
        let c = &j["config"];
        let load = radar_link_load(c["numPoints"].as_u64().unwrap() as u32, c["sweepsPerFrame"].as_u64().unwrap() as u32, c["frameRateHz"].as_f64().unwrap(), 921_600.0);
        assert!(load < 1.0, "radar link at {:.0} %", load * 100.0);
        assert!(radar_link_load(39, 32, 20.0, 921_600.0) > 1.0);
        // The UART's input buffer holds two frames (one late read); io-char's default 2048 B would not hold one.
        let frame = radar_frame_bytes(c["numPoints"].as_u64().unwrap() as u32, c["sweepsPerFrame"].as_u64().unwrap() as u32);
        assert!(RADAR_UART_IBUF_B >= RADAR_IBUF_FRAMES * frame, "{frame} B per frame");
        assert!(2048 < frame, "the default buffer would already hold a frame ({frame} B): the -I note is stale");
    }

    #[test]
    fn the_radar_end_has_supply_headroom_and_the_ribbon_fits() {
        assert!(radar_supply_v() >= RADAR_VIN_MIN_V, "{:.2} V at the radar", radar_supply_v());
        assert!(csi_ribbon_m(&INSTALL) <= CSI_CABLE_M, "ribbon {:.3} m", csi_ribbon_m(&INSTALL));
    }

    /// The commissioned mount: 20 mm below the 2.40 m ceiling (web/public/radar/ceiling_radar.json).
    const DROP: f64 = 0.020;

    #[test]
    fn the_radar_unit_has_no_findings() {
        assert_eq!(radar_findings(&radar_parts(DROP), DROP), Vec::<Finding>::new());
    }

    /// A 30 mm lens (the stale figure) or a sensor off the commissioned point is caught.
    #[test]
    fn a_wrong_lens_or_sensor_is_caught() {
        let mut ps = radar_parts(DROP);
        ps.iter_mut().find(|p| p.id == "lens").unwrap().solid.prim = Prim::CylZ { d: 0.030, h: LENS_THICKNESS_M };
        assert!(radar_findings(&ps, DROP).iter().any(|f| f.id == "radar-lens"));
        assert!(radar_findings(&radar_parts(DROP), 0.024).iter().any(|f| f.id == "radar-sensor"));
    }

    #[test]
    fn the_room_node_has_no_findings() {
        assert_eq!(findings(&INSTALL), Vec::<Finding>::new());
    }

    /// The receiver's feed sits exactly where the FDTD reach map put it.
    #[test]
    fn the_antenna_feed_is_the_installed_point() {
        let ps = parts(&INSTALL);
        let rx = ps.iter().find(|p| p.id == "receiver").unwrap();
        let feed = local(&INSTALL, INSTALL.antenna);
        let down = add(rx.solid.pos, [0.0, 0.0, 1.0], -LAUNCHPAD_FEED_M);
        assert!((dot(add(down, feed, -1.0), FACE_T)).abs() < 1e-9 && (down[2] - feed[2]).abs() < 1e-9);
    }

    /// The old stand-in (a flat 120 × 120 × 45 mm ceiling box) cannot hold the upright receiver.
    #[test]
    fn a_flat_ceiling_box_is_caught() {
        let mut ps = parts(&INSTALL);
        let enc = ps.iter_mut().find(|p| p.id == "enclosure").unwrap();
        enc.solid = Solid::at(Prim::Box([0.120, 0.120, 0.045]), [0.0, 0.0, -0.0225]);
        assert!(findings_for(&INSTALL, &ps).iter().any(|f| f.id == "outside-receiver"));
    }

    /// Metal by the antenna is caught: the speaker moved next to the feed.
    #[test]
    fn metal_in_the_antenna_keepout_is_caught() {
        let mut ps = parts(&INSTALL);
        let feed = local(&INSTALL, INSTALL.antenna);
        ps.iter_mut().find(|p| p.id == "speaker").unwrap().solid.pos = add(feed, FACE_N, -0.040);
        assert!(findings_for(&INSTALL, &ps).iter().any(|f| f.id == "keepout-speaker"));
    }

    /// A face 30 mm out (the first sketch) clips the camera's tilted field on the side wall.
    #[test]
    fn a_face_too_far_from_the_camera_is_caught() {
        let f = findings_for(&INSTALL, &parts_at(&INSTALL, 0.030));
        assert!(f.iter().any(|f| f.id == "camera-field"), "{f:?}");
    }

    /// The first layout's mistake: the amber LED behind the IR-pass bezel is invisible.
    #[test]
    fn an_led_behind_ir_pass_material_is_caught() {
        let mut ps: Vec<LayoutPart> = parts(&INSTALL).into_iter().filter(|p| p.id != "led_window").collect();
        ps.iter_mut().find(|p| p.id == "bezel").unwrap().cutouts.clear();
        let f = findings_for(&INSTALL, &ps);
        assert!(f.iter().any(|f| f.id == "mic-led-hidden"), "{f:?}");
    }

    /// 9b's mistake (GPU-RENDER's render): the IR LEDs faced along the bezel
    /// normal, horizontal, 34° above the camera axis, so the floor the camera
    /// sees got little direct light. Aimed along the camera axis now.
    #[test]
    fn ir_leds_aimed_off_the_camera_axis_are_caught() {
        let a = norm(INSTALL.camera_axis);
        for led in parts(&INSTALL).iter().filter(|p| p.id.starts_with("irled")) {
            assert!(dot(ir_axis(led), a) > 0.9999, "{} aims along the camera axis", led.id);
        }
        let mut ps = parts(&INSTALL);
        for led in ps.iter_mut().filter(|p| p.id.starts_with("irled")) {
            led.solid.rpy = [0.0, 0.0, FACE_YAW];
        }
        let f = findings_for(&INSTALL, &ps);
        assert_eq!(f.iter().filter(|f| f.id.starts_with("ir-aim-")).count(), 4, "{f:?}");
        let off = dot(FACE_N, a).acos().to_degrees();
        assert!((off - 34.2).abs() < 0.1, "the old aim was {off:.1}° off");
    }

    #[test]
    fn the_camera_basis_is_orthonormal_right_handed_and_level() {
        let b = camera_basis(&INSTALL);
        let n = |v: [f64; 3]| dot(v, v).sqrt();
        for v in [b.axis, b.right, b.down] {
            assert!((n(v) - 1.0).abs() < 1e-12);
        }
        assert!(dot(b.axis, b.right).abs() < 1e-12 && dot(b.axis, b.down).abs() < 1e-12 && dot(b.right, b.down).abs() < 1e-12);
        let x = [b.right[1] * b.down[2] - b.right[2] * b.down[1], b.right[2] * b.down[0] - b.right[0] * b.down[2], b.right[0] * b.down[1] - b.right[1] * b.down[0]];
        assert!((dot(x, b.axis) - 1.0).abs() < 1e-12, "right × down = axis");
        // Level rows: right horizontal, down pointing below the horizon.
        assert!(b.right[2].abs() < 1e-12 && b.down[2] < 0.0);
        assert!((b.heading_rad - INSTALL.camera_axis[1].atan2(INSTALL.camera_axis[0])).abs() < 1e-12);
        // Straight down: right is east.
        let down_cam = Install { camera_axis: [0.0, 0.0, -1.0], ..INSTALL };
        assert_eq!(camera_basis(&down_cam).right, [1.0, 0.0, 0.0]);
    }

    /// GPU-RENDER's finding: through the flat bezel, 34° off its normal, the
    /// field's edge met the PMMA at 81°. The windows now face the camera axis.
    #[test]
    fn the_windows_face_the_camera_axis_and_a_flat_bezel_window_is_caught() {
        let a = norm(INSTALL.camera_axis);
        let w = optical_windows(&INSTALL);
        assert_eq!(w.len(), 2);
        for o in &w {
            assert!(dot(o.normal, a) > 0.99999, "{} normal on the axis", o.id);
        }
        assert!((w[0].max_incidence_deg - 60.0).abs() < 1e-6 && (w[1].max_incidence_deg - IR_HALF_ANGLE_DEG).abs() < 1e-3);
        // The same windows lying in the bezel's plane (normal FACE_N): 34° off.
        let mut ps = parts(&INSTALL);
        for p in ps.iter_mut().filter(|p| matches!(p.id, "cam_window" | "ir_window")) {
            p.solid.rpy = [0.0, std::f64::consts::FRAC_PI_2, FACE_YAW];
        }
        let f = findings_for(&INSTALL, &ps);
        assert!(f.iter().any(|f| f.id == "window-aim-camera"), "{f:?}");
        assert_eq!(f.iter().filter(|f| f.id.starts_with("window-aim-irled")).count(), 4, "{f:?}");
        let off = dot(FACE_N, a).acos().to_degrees();
        assert!((off - 34.2).abs() < 0.1 && off + CAMERA_DIAG_FOV_DEG / 2.0 > 90.0, "the flat bezel puts the field's edge past grazing");
    }

    #[test]
    fn a_camera_window_too_small_for_the_field_is_caught() {
        let mut ps = parts(&INSTALL);
        let w = ps.iter_mut().find(|p| p.id == "cam_window").unwrap();
        w.solid.prim = Prim::CylZ { d: 0.010, h: BEZEL_M };
        assert!(findings_for(&INSTALL, &ps).iter().any(|f| f.id == "window-field"));
    }

    #[test]
    fn a_pod_into_the_top_wall_is_caught() {
        let mut ps = parts(&INSTALL);
        ps.iter_mut().find(|p| p.id == "pod").unwrap().solid.pos[2] += 0.015;
        assert!(findings_for(&INSTALL, &ps).iter().any(|f| f.id == "top-pod"));
    }

    #[test]
    fn pmma_at_850_nm_is_between_the_measured_points() {
        assert!(BEZEL_N_850 < 1.484 && BEZEL_N_850 > 1.483);
        assert!((BEZEL_N_850 - 1.48363).abs() < 1e-5);
    }

    /// A viewer behind the unit's face cannot see the LED.
    #[test]
    fn an_led_out_of_view_is_caught() {
        let i = Install { door_view: [4.45, -0.50, 1.60], ..INSTALL };
        assert!(findings(&i).iter().any(|f| f.id == "mic-led-unseen-door"));
    }

    /// Ports, vents and the cable entry missing are caught.
    #[test]
    fn closed_openings_are_caught() {
        let mut ps = parts(&INSTALL);
        ps.iter_mut().find(|p| p.id == "enclosure").unwrap().cutouts.truncate(2);
        let f = findings_for(&INSTALL, &ps);
        for id in ["closed-mic-port", "closed-speaker-port", "closed-intake-vent", "closed-cable-entry"] {
            assert!(f.iter().any(|x| x.id == id), "{id}: {f:?}");
        }
    }

    /// The speaker next to the microphones is caught.
    #[test]
    fn a_speaker_by_the_mics_is_caught() {
        let mut ps = parts(&INSTALL);
        let m = ps.iter().find(|p| p.id == "mics").unwrap().solid.pos;
        ps.iter_mut().find(|p| p.id == "speaker").unwrap().solid.pos = [m[0] - 0.060, m[1], m[2]];
        assert!(findings_for(&INSTALL, &ps).iter().any(|f| f.id == "speaker-mics"));
    }
}
